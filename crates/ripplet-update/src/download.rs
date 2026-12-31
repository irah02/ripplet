use std::path::{Path, PathBuf};

use crate::release;

/// A file to fetch from the internet: a language pack, a model, sample data.
/// You know it beforehand, so nothing else is ever accepted in its place.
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
/// let fetching = cancellable_task(move |ctx| {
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
    /// with `.part` added, and that is removed when it fails.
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

    fn keep(&self, to: &Path, fetch: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| format!("Couldn't make {}: {e}", folder.display()))?;
        }
        let mut part = to.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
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
    fn only_https_is_fetched() {
        let dir = folder("download-http");
        let file = Download::new("http://127.0.0.1:9/voice.bin", 5, HELLO);
        assert!(file.fetch("Test/1", &dir.join("voice.bin"), |_| true).is_err());
        remove(&dir);
    }
}
