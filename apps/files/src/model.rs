//! The file system side of the browser, and its navigation history.
//! Blocking I/O lives here and is called from background tasks.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Dir,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
}

impl Entry {
    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }
}

/// A directory's entries: folders first, then files, each by name ignoring
/// case. Entries that vanish or can't be read while listing are skipped.
pub fn list_dir(dir: &Path, show_hidden: bool) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            // Follows symlinks, so a link to a folder opens like a folder.
            let meta = fs::metadata(&path).or_else(|_| e.metadata()).ok()?;
            let kind = if meta.is_dir() { Kind::Dir } else { Kind::File };
            let name = e.file_name().to_string_lossy().into_owned();
            Some(Entry { name, path, kind, size: if kind == Kind::File { meta.len() } else { 0 } })
        })
        .filter(|e| show_hidden || !e.is_hidden())
        .collect();
    entries.sort_by_cached_key(|e| (e.kind, e.name.to_lowercase(), e.name.clone()));
    Ok(entries)
}

/// Entries whose name contains `filter`, ignoring case.
pub fn filter(entries: &[Entry], filter: &str) -> Vec<Entry> {
    let filter = filter.trim().to_lowercase();
    entries.iter().filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter)).cloned().collect()
}

/// `1.5 MB`-style sizes (powers of 1000, like most file managers).
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for u in UNITS {
        if value < 1000. {
            break;
        }
        value /= 1000.;
        unit = u;
    }
    if value < 10. { format!("{value:.1} {unit}") } else { format!("{value:.0} {unit}") }
}

/// Each ancestor of `path` with the name to show for it, root first.
pub fn breadcrumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut crumbs: Vec<(String, PathBuf)> = path
        .ancestors()
        .map(|p| {
            let name = match p.file_name() {
                Some(name) => name.to_string_lossy().into_owned(),
                None => p.to_string_lossy().into_owned(), // "/" or "C:\"
            };
            (name, p.to_path_buf())
        })
        .filter(|(name, _)| !name.is_empty())
        .collect();
    crumbs.reverse();
    crumbs
}

// ---------------------------------------------------------------------------
// History: back / forward / up, as a reducer
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct History {
    pub back: Vec<PathBuf>,
    pub current: PathBuf,
    pub forward: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub enum Nav {
    Open(PathBuf),
    Back,
    Forward,
    Up,
}

impl History {
    pub fn new(start: PathBuf) -> Self {
        History { back: Vec::new(), current: start, forward: Vec::new() }
    }

    pub fn reduce(&mut self, nav: Nav) {
        match nav {
            Nav::Open(path) if path != self.current => {
                self.back.push(std::mem::replace(&mut self.current, path));
                self.forward.clear();
            }
            Nav::Open(_) => {}
            Nav::Back => {
                if let Some(path) = self.back.pop() {
                    self.forward.push(std::mem::replace(&mut self.current, path));
                }
            }
            Nav::Forward => {
                if let Some(path) = self.forward.pop() {
                    self.back.push(std::mem::replace(&mut self.current, path));
                }
            }
            Nav::Up => {
                if let Some(parent) = self.current.parent().map(Path::to_path_buf) {
                    self.reduce(Nav::Open(parent));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Preview
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    Image(PathBuf),
    Text { text: String, truncated: bool },
    Binary,
    Folder { items: usize },
}

/// How many bytes of a text file to show.
pub const TEXT_LIMIT: usize = 64 * 1024;

pub fn preview(path: &Path) -> io::Result<Preview> {
    if fs::metadata(path)?.is_dir() {
        return Ok(Preview::Folder { items: fs::read_dir(path)?.count() });
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return Ok(Preview::Image(path.to_path_buf()));
    }
    let mut bytes = Vec::with_capacity(TEXT_LIMIT + 1);
    fs::File::open(path)?.take(TEXT_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > TEXT_LIMIT;
    bytes.truncate(TEXT_LIMIT);
    if bytes.contains(&0) {
        return Ok(Preview::Binary);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        // Cut mid-character by the limit: drop the partial character.
        Err(e) if truncated && e.utf8_error().error_len().is_none() => {
            let valid = e.utf8_error().valid_up_to();
            let mut bytes = e.into_bytes();
            bytes.truncate(valid);
            String::from_utf8(bytes).expect("valid prefix")
        }
        Err(_) => return Ok(Preview::Binary),
    };
    Ok(Preview::Text { text, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ripplet-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lists_folders_first_sorted_without_hidden() {
        let dir = scratch("list");
        fs::create_dir(dir.join("src")).unwrap();
        fs::create_dir(dir.join("Assets")).unwrap();
        fs::write(dir.join("b.txt"), "bb").unwrap();
        fs::write(dir.join("A.md"), "a").unwrap();
        fs::write(dir.join(".hidden"), "").unwrap();

        let names = |hidden| list_dir(&dir, hidden).unwrap().into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(false), ["Assets", "src", "A.md", "b.txt"]);
        assert_eq!(names(true), ["Assets", "src", ".hidden", "A.md", "b.txt"]);
        let all = list_dir(&dir, false).unwrap();
        assert_eq!(all[3].size, 2);
        assert_eq!(filter(&all, "MD").len(), 1);
        assert!(list_dir(&dir.join("missing"), false).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(1_500), "1.5 KB");
        assert_eq!(human_size(25_000_000), "25 MB");
        assert_eq!(human_size(3_200_000_000), "3.2 GB");
    }

    #[cfg(unix)]
    #[test]
    fn crumbs() {
        let names = breadcrumbs(Path::new("/home/me/src")).into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(names, ["/", "home", "me", "src"]);
    }

    #[test]
    fn history_back_forward_up() {
        let p = PathBuf::from;
        let mut h = History::new(p("/a"));
        h.reduce(Nav::Open(p("/a/b")));
        h.reduce(Nav::Open(p("/a/b/c")));
        h.reduce(Nav::Back);
        assert_eq!(h.current, p("/a/b"));
        h.reduce(Nav::Forward);
        assert_eq!(h.current, p("/a/b/c"));
        h.reduce(Nav::Back);
        h.reduce(Nav::Open(p("/x")));
        assert!(h.forward.is_empty(), "opening drops the forward stack");
        h.reduce(Nav::Open(p("/x")));
        assert_eq!(h.back.len(), 2, "re-opening the current folder is not history");
        h.reduce(Nav::Up);
        assert_eq!(h.current, p("/"));
        h.reduce(Nav::Up);
        assert_eq!(h.current, p("/"), "nothing above the root");
    }

    #[test]
    fn previews() {
        let dir = scratch("preview");
        fs::write(dir.join("a.txt"), "hello").unwrap();
        fs::write(dir.join("b.bin"), [1, 0, 2]).unwrap();
        fs::write(dir.join("c.PNG"), []).unwrap();
        // A multi-byte character straddling the limit is dropped, not an error.
        let mut big = "a".repeat(TEXT_LIMIT - 1);
        big.push('é');
        fs::write(dir.join("big.txt"), &big).unwrap();

        assert_eq!(
            preview(&dir.join("a.txt")).unwrap(),
            Preview::Text { text: "hello".into(), truncated: false }
        );
        assert_eq!(preview(&dir.join("b.bin")).unwrap(), Preview::Binary);
        assert_eq!(preview(&dir.join("c.PNG")).unwrap(), Preview::Image(dir.join("c.PNG")));
        assert_eq!(preview(&dir).unwrap(), Preview::Folder { items: 4 });
        match preview(&dir.join("big.txt")).unwrap() {
            Preview::Text { text, truncated } => assert!(truncated && text.len() == TEXT_LIMIT - 1),
            other => panic!("{other:?}"),
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
