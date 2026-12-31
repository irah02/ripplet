use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::install::clear_old;
use crate::release;

/// A file to fetch from the internet: a language pack, a model, sample data.
/// You know it beforehand, so nothing else is ever accepted in its place.
/// [`on_demand`](crate::on_demand) asks the user, shows the progress and goes on
/// afterwards.
///
/// ```no_run
/// use ripplet::prelude::*;
/// use ripplet_update::Download;
///
/// # fn f(folder: std::path::PathBuf) {
/// let voice = Download::new(
///     "https://example.com/voice-1.bin",
///     522_240,
///     "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b",
/// );
/// // Blocks, so run it as a task: it reports progress and can be cancelled.
/// let fetching = task(move |ctx| {
///     Some(voice.fetch("Notes/1.4", &folder.join("voice-1.bin"), |done| {
///         ctx.progress(done);
///         !ctx.cancelled()
///     }))
/// });
/// # }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Download {
    /// Where it is; `https` only.
    pub address: String,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-256, in hexadecimal.
    pub sha256: String,
}

impl Download {
    /// The file at `address`, which has this size and SHA-256.
    pub fn new(address: impl Into<String>, size: u64, sha256: impl Into<String>) -> Self {
        Download { address: address.into(), size, sha256: sha256.into() }
    }

    /// Fetches the file to `to`, making its folder. `to` appears only when
    /// everything has arrived and is right; until then the file is next to it
    /// with `.part` and a number added, and that is removed when it fails. What
    /// a crash left there goes with the next download, a day later.
    ///
    /// `agent` is what the server is told about who asks: the app's name and
    /// version. `progress` gets how much is there, 0 to 1, and stops the
    /// download by returning `false`.
    pub fn fetch(&self, agent: &str, to: &Path, progress: impl FnMut(f32) -> bool) -> Result<(), String> {
        self.keep(to, |part| {
            let body = release::get(&self.address, agent)?;
            release::copy(body.into_reader(), part, self.size, &self.sha256, progress)
        })
    }

    pub(crate) fn keep(
        &self,
        to: &Path,
        fetch: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
        }
        // A name of its own: a stopped download may still be waiting for the
        // server, and another copy of the app may be fetching the same file.
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let start = format!("{}.part", to.file_name().unwrap_or_default().to_string_lossy());
        clear_old(to.parent().unwrap_or(Path::new(".")), &start);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let part = to.with_file_name(format!("{start}-{}-{count}", std::process::id()));
        let done = fetch(&part).and_then(|()| {
            std::fs::rename(&part, to).map_err(|e| format!("Couldn't write {}: {e}", to.display()))
        });
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{remove, tests::folder};

    /// SHA-256 of "hello".
    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn a_file_appears_only_when_it_is_whole_and_right() {
        let dir = folder("download");
        let to = dir.join("new/voice.bin");
        let file = Download::new("https://example.com/voice.bin", 5, HELLO);
        let from = |text: &'static str, go_on: bool| {
            file.keep(&to, |part| release::copy(text.as_bytes(), part, file.size, &file.sha256, |_| go_on))
        };
        for wrong in ["hell", "hello!", "HELLO"] {
            assert!(from(wrong, true).unwrap_err().contains("damaged"), "{wrong}");
        }
        assert_eq!(from("hello", false).unwrap_err(), "Cancelled");
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 0, "nothing is left behind");
        from("hello", true).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "hello");
        // A later one that fails leaves the good one alone.
        assert!(from("wrong", true).is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "hello");
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
        remove(&dir);
    }

    #[test]
    fn two_downloads_of_one_file_keep_apart() {
        let dir = folder("download-twice");
        let to = dir.join("voice.bin");
        let file = Download::new("https://example.com/voice.bin", 5, HELLO);
        let whole = |part: &Path| release::copy(&b"hello"[..], part, 5, HELLO, |_| true);
        // The second one runs while the first, given up, still holds on.
        let first = file.keep(&to, |part| {
            whole(part)?;
            file.keep(&to, whole).unwrap();
            Err("Cancelled".to_string())
        });
        assert!(first.is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "hello");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        remove(&dir);
    }

    #[test]
    fn only_https_is_fetched() {
        let dir = folder("download-http");
        let file = Download::new("http://127.0.0.1:9/voice.bin", 5, HELLO);
        let error = file.fetch("Test/1", &dir.join("voice.bin"), |_| true).unwrap_err();
        assert!(error.contains("https"), "refused for that, not for want of a server: {error}");
        remove(&dir);
    }
}
