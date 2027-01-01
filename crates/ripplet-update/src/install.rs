//! Putting a downloaded release in this copy's place.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What is replaced: this copy of the app, if it can be.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Install {
    AppImage(PathBuf),
    /// The program, wherever it was unpacked.
    Exe(PathBuf),
    /// The `.app` folder.
    Bundle(PathBuf),
}

impl Install {
    /// This copy, or why it can't be replaced.
    pub(crate) fn find() -> Result<Install, String> {
        let exe = std::env::current_exe().map_err(|e| format!("Couldn't tell where the app is: {e}"))?;
        let variable = |name| std::env::var_os(name).map(PathBuf::from);
        Install::of(std::env::consts::OS, &exe, variable("APPIMAGE"), variable("APPDIR"))
    }

    pub(crate) fn of(
        system: &str,
        exe: &Path,
        appimage: Option<PathBuf>,
        appdir: Option<PathBuf>,
    ) -> Result<Install, String> {
        let built_here = exe.ancestors().any(|d| d.join(".cargo-lock").exists());
        let elsewhere = || "This copy was built from source or installed another way".to_string();
        if built_here {
            return Err(elsewhere());
        }
        let install = match system {
            // Both are inherited by programs started from another AppImage:
            // only ours holds this program.
            "linux" => match (appimage, appdir) {
                (Some(image), Some(dir)) if exe.starts_with(&dir) && image.is_file() => {
                    Install::AppImage(image)
                }
                _ => return Err(elsewhere()),
            },
            "windows" => Install::Exe(exe.to_path_buf()),
            "macos" => {
                let bundle = exe.ancestors().find(|a| a.extension().is_some_and(|e| e == "app"));
                let bundle = bundle.ok_or_else(elsewhere)?;
                if bundle.to_string_lossy().contains("/AppTranslocation/") {
                    return Err("Move the app to your Applications folder first".to_string());
                }
                Install::Bundle(bundle.to_path_buf())
            }
            _ => return Err(elsewhere()),
        };
        // Whether it may write there, before downloading.
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let probe = install.beside(&format!("probe-{}-{count}", std::process::id()));
        std::fs::create_dir(&probe)
            .and_then(|()| std::fs::remove_dir(&probe))
            .map_err(|_| format!("The app may not change files in {}", install.folder().display()))?;
        Ok(install)
    }

    fn path(&self) -> &Path {
        match self {
            Install::AppImage(p) | Install::Exe(p) | Install::Bundle(p) => p,
        }
    }

    fn folder(&self) -> &Path {
        self.path().parent().unwrap_or(Path::new("."))
    }

    /// A hidden neighbour, on the same disk, so that it can be moved over.
    pub(crate) fn beside(&self, what: &str) -> PathBuf {
        let name = self.path().file_name().unwrap_or_default().to_string_lossy();
        self.folder().join(format!(".{name}.{what}"))
    }

    /// Removes what an earlier update left.
    pub(crate) fn tidy(&self, folder: &Path) {
        // Another copy may be updating right now: they are its files.
        let Ok(_alone) = alone(folder) else { return };
        for what in ["old", "new", "unpacked"] {
            remove(&self.beside(what));
        }
        let ours = |what| self.beside(what).file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Replaced programs. One that still runs stays, as Windows keeps it.
        clear(self.folder(), &ours("old-"), 0);
        // Downloads that a crash left; a young one may be under way.
        clear_old(self.folder(), &ours("download"));
        clear_old(self.folder(), &ours("probe"));
    }

    /// Replaces this copy with the downloaded release file. The AppImage goes
    /// in one step. The others are moved aside for a moment, and back if the
    /// new one can't be put in their place.
    pub(crate) fn replace_with(&self, download: &Path) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("Couldn't install the update: {e}");
        let (new, old) = (self.beside("new"), self.beside(&format!("old-{}", std::process::id())));
        remove(&new);
        match self {
            Install::AppImage(image) => {
                std::fs::rename(download, &new).map_err(failed)?;
                let rights = std::fs::metadata(image).map_err(failed)?.permissions();
                std::fs::set_permissions(&new, rights).map_err(failed)?;
                // Replaced in one step; the running one keeps its file.
                return std::fs::rename(&new, image).map_err(failed);
            }
            Install::Exe(_) => unpack_exe(download, self.path(), &new)?,
            Install::Bundle(_) => unpack_bundle(download, &new)?,
        }
        remove(&old);
        // A running program can't be overwritten on Windows, but moved.
        std::fs::rename(self.path(), &old).map_err(failed)?;
        if let Err(error) = std::fs::rename(&new, self.path()) {
            if std::fs::rename(&old, self.path()).is_err() {
                return Err(format!(
                    "{}. The app is now at {}: rename it back",
                    failed(error),
                    old.display()
                ));
            }
            return Err(failed(error));
        }
        remove(download);
        // On Windows the running program stays until the next start.
        remove(&old);
        Ok(())
    }

    /// Starts it again with these arguments.
    pub(crate) fn start(&self, args: &[OsString]) -> std::io::Result<()> {
        let mut command = match self {
            Install::Bundle(app) => {
                let mut command = std::process::Command::new("/usr/bin/open");
                command.arg("-n").arg(app).arg("--args");
                command
            }
            Install::AppImage(path) | Install::Exe(path) => std::process::Command::new(path),
        };
        // The old AppImage's own.
        for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            command.env_remove(name);
        }
        keep_files_to_ourselves();
        command.args(args).current_dir(self.folder()).spawn().map(|_| ())
    }
}

/// Programs started from here on get none of the files this one has open. An
/// AppImage's are open to them by default, and the new app would keep the old
/// one's image mounted, and its helper running, until it quits itself.
fn keep_files_to_ourselves() {
    #[cfg(target_os = "linux")]
    // SAFETY: this closes nothing. It only marks this process's own files, from
    // the first after the standard three, to be closed in programs it starts.
    // Linux before 5.11 refuses, and then all is as it was.
    #[allow(unsafe_code)]
    unsafe {
        libc::syscall(libc::SYS_close_range, 3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC);
    }
}

/// Held while files are put in place: two copies of the app must not do so at
/// once. Released when dropped, also by a crash. `folder` is the app's own.
pub(crate) fn alone(folder: &Path) -> Result<std::fs::File, String> {
    let failed = |e: std::io::Error| format!("Couldn't prepare the update: {e}");
    std::fs::create_dir_all(folder).map_err(failed)?;
    let file = std::fs::File::create(folder.join("update.lock")).map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err("The app is already being updated".to_string()),
        Err(std::fs::TryLockError::Error(e)) => Err(failed(e)),
    }
}

/// Removes what begins with `start` in `folder` and is more than a day old.
pub(crate) fn clear_old(folder: &Path, start: &str) {
    clear(folder, start, 24 * 60 * 60);
}

fn clear(folder: &Path, start: &str, seconds: u64) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let age = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        let ours = entry.file_name().to_string_lossy().starts_with(start);
        if ours && (seconds == 0 || age.is_some_and(|a| a.as_secs() > seconds)) {
            remove(&entry.path());
        }
    }
}

pub(crate) fn remove(path: &Path) {
    let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
}

/// Takes the program out of the Windows download: the one named like this one,
/// or else the only one there is.
fn unpack_exe(download: &Path, this: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: String| format!("Couldn't unpack the update: {e}");
    let file = std::fs::File::open(download).map_err(|e| failed(e.to_string()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| failed(e.to_string()))?;
    let this = this.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let is_exe = |name: &str| !name.contains(['/', '\\']) && name.to_lowercase().ends_with(".exe");
    let programs: Vec<String> =
        archive.file_names().flatten().map(|n| n.into_owned()).filter(|n| is_exe(n)).collect();
    let name = match (programs.iter().find(|n| n.to_lowercase() == this), programs.as_slice()) {
        (Some(name), _) | (None, [name]) => name,
        _ => return Err(failed("it has no program of that name".to_string())),
    };
    let mut exe = archive.by_name(name).map_err(|e| failed(e.to_string()))?;
    let mut out = std::fs::File::create(to).map_err(|e| failed(e.to_string()))?;
    let most = crate::release::LARGEST_FILE;
    let mut exe = std::io::Read::take(&mut exe, most + 1);
    if std::io::copy(&mut exe, &mut out).map_err(|e| failed(e.to_string()))? > most {
        return Err(failed("it is too large".to_string()));
    }
    out.sync_all().map_err(|e| failed(e.to_string()))
}

/// Takes the `.app` out of the macOS download, with macOS's own tool: it
/// keeps the links and rights the signature covers, which is checked.
fn unpack_bundle(download: &Path, to: &Path) -> Result<(), String> {
    let run = |program: &str, args: &[&std::ffi::OsStr]| {
        let done = std::process::Command::new(program).args(args).output().map_err(|e| e.to_string())?;
        if done.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&done.stderr).into_owned()) }
    };
    let folder = to.with_extension("unpacked");
    remove(&folder);
    let result = run("/usr/bin/ditto", &["-x".as_ref(), "-k".as_ref(), download.as_ref(), folder.as_ref()])
        .and_then(|()| {
            let files = std::fs::read_dir(&folder).map_err(|e| e.to_string())?;
            let mut apps =
                files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "app"));
            apps.next().filter(|_| apps.next().is_none()).ok_or_else(|| "it doesn't hold one app".to_string())
        })
        .and_then(|app| {
            run("/usr/bin/codesign", &["--verify".as_ref(), "--deep".as_ref(), app.as_ref()])?;
            std::fs::rename(&app, to).map_err(|e| e.to_string())
        });
    remove(&folder);
    result.map_err(|e| format!("Couldn't unpack the update: {}", e.trim()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[allow(unsafe_code)]
    fn a_restarted_app_gets_none_of_the_old_ones_files() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = folder("inherited");
        let held = folder.join("held-by-the-old-one");
        let file = std::fs::File::create(&held).unwrap();
        // As the AppImage runtime leaves its own: open to programs started.
        // SAFETY: a copy of a file that is open.
        let copy = unsafe { libc::dup(std::os::fd::AsRawFd::as_raw_fd(&file)) };
        assert!(copy > 2);
        let (app, out) = (folder.join("App.AppImage"), folder.join("out"));
        let script = "#!/bin/sh\nls -l /proc/$$/fd > \"$1.part\"\nmv \"$1.part\" \"$1\"\n";
        std::fs::write(&app, script).unwrap();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
        Install::AppImage(app).start(&[out.clone().into_os_string()]).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !out.exists() && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let open = std::fs::read_to_string(&out).unwrap();
        assert!(open.contains("->") && !open.contains("held-by-the-old-one"), "{open}");
    }

    pub(crate) fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ripplet-update-{name}-{}", std::process::id()));
        remove(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_a_copy_of_our_own_is_replaced() {
        let dir = folder("find");
        let (image, mount) = (dir.join("Quire.AppImage"), dir.join("mount"));
        std::fs::write(&image, "old").unwrap();
        let exe = mount.join("usr/bin/quire");
        let of = |exe: &Path, image: Option<&PathBuf>, dir: Option<&PathBuf>| {
            Install::of("linux", exe, image.cloned(), dir.cloned())
        };
        assert_eq!(of(&exe, Some(&image), Some(&mount)), Ok(Install::AppImage(image.clone())));
        // Started from another program's AppImage, or not from one at all.
        assert!(of(Path::new("/usr/bin/quire"), Some(&image), Some(&mount)).is_err());
        assert!(of(&exe, None, None).is_err());
        // Built with cargo.
        let built = dir.join("target/release");
        std::fs::create_dir_all(&built).unwrap();
        std::fs::write(built.join(".cargo-lock"), "").unwrap();
        assert!(Install::of("windows", &built.join("quire.exe"), None, None).is_err());
        // macOS runs a downloaded app from a copy until it is moved.
        let moved = Path::new("/private/var/AppTranslocation/x/Quire.app/Contents/MacOS/quire");
        assert!(Install::of("macos", moved, None, None).unwrap_err().contains("Applications"));
        remove(&dir);
    }

    #[test]
    fn the_new_version_takes_the_old_ones_place() {
        let dir = folder("replace");
        let download = dir.join("download");
        // An AppImage keeps its name and that it may run.
        let image = dir.join("My Quire.AppImage");
        std::fs::write(&image, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(&download, "new").unwrap();
        Install::AppImage(image.clone()).replace_with(&download).unwrap();
        assert_eq!(std::fs::read(&image).unwrap(), b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&image).unwrap().permissions().mode() & 0o777, 0o755);
        }

        // The Windows program comes out of its archive.
        let exe = dir.join("quire.exe");
        std::fs::write(&exe, "old").unwrap();
        let pack = |name: &str| {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&download).unwrap());
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"new").unwrap();
            zip.finish().unwrap();
        };
        let install = Install::Exe(exe.clone());
        // Without it, the old one stays.
        pack("other.txt");
        assert!(install.replace_with(&download).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        // The user may have renamed theirs.
        for name in ["Quire.exe", "other.exe"] {
            std::fs::write(&exe, "old").unwrap();
            pack(name);
            install.replace_with(&download).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        }
        install.tidy(&dir.join("own"));
        remove(&dir.join("own"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing is left behind");
        remove(&dir);
    }
}
