//! Files and folders that only this user can read: what an app saves about its
//! user, such as recent files or typed text, is nobody else's to see.

use std::fs::File;
use std::io;
use std::path::Path;

/// Makes a folder that only this user can look into. One that is there
/// already keeps its rights.
pub(crate) fn folder(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// Creates a file that only this user can read, in place of any there is.
pub(crate) fn create(path: &Path) -> io::Result<File> {
    // A file that is there would keep its rights.
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_the_user_can_read_what_is_saved() {
        let dir = std::env::temp_dir().join(format!("ripplet-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rights = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        folder(&dir.join("app")).unwrap();
        assert_eq!(rights(&dir.join("app")), 0o700);
        let file = dir.join("app/state");
        std::fs::write(&file, "old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        create(&file).unwrap();
        assert_eq!(rights(&file), 0o600, "also when there was one that others could read");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
