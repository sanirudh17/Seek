//! Apply Shell-confirmed removals immediately, independently of journal catch-up.
use std::path::{Path, PathBuf};
pub fn under_any(path: &Path, removed: &[PathBuf]) -> bool {
    Removed::new(removed).covers(path)
}
/// Removed paths, normalized once, for checking many rows: each check looks
/// up the path and its parent folders, not every removed path in turn (which
/// made large deletes quadratic and froze the window).
pub struct Removed {
    roots: std::collections::HashSet<Vec<u8>>,
}
impl Removed {
    pub fn new(removed: &[PathBuf]) -> Self {
        Self {
            roots: removed.iter().map(|root| normal(root)).collect(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }
    /// The path is a removed path or inside one.
    pub fn covers(&self, path: &Path) -> bool {
        if self.roots.is_empty() {
            return false;
        }
        let path = normal(path);
        if self.roots.contains(&path) {
            return true;
        }
        path.iter()
            .enumerate()
            .rev()
            .filter(|&(_, &b)| b == b'/')
            .any(|(at, _)| self.roots.contains(&path[..at]))
    }
}
fn normal(path: &Path) -> Vec<u8> {
    let mut path = seek_engine::paths::internal(path);
    path.make_ascii_lowercase();
    while path.last() == Some(&b'/') {
        path.pop();
    }
    path
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removed_set_matches_under_any() {
        let roots = vec![
            PathBuf::from(r"C:\Owned\Folder\"),
            PathBuf::from(r"\\?\C:\Temp\file.tmp"),
        ];
        let set = Removed::new(&roots);
        for (path, expected) in [
            (r"\\?\c:\owned\folder\child.txt", true),
            (r"C:\OWNED\FOLDER", true),
            (r"C:\Owned\Folder-two\child.txt", false),
            (r"C:\Owned", false),
            (r"c:\temp\FILE.tmp", true),
            (r"C:\Temp\file.tmp2", false),
        ] {
            assert_eq!(set.covers(Path::new(path)), expected, "{path}");
            assert_eq!(under_any(Path::new(path), &roots), expected, "{path}");
        }
        assert!(!Removed::new(&[]).covers(Path::new(r"C:\x")));
    }
    /// Deleting a whole large folder's contents must not freeze the window:
    /// checking every row against every deleted path was quadratic.
    #[test]
    fn removed_set_scales_to_large_deletes() {
        let removed: Vec<PathBuf> = (0..20_000)
            .map(|n| PathBuf::from(format!(r"C:\Users\Someone\AppData\Local\Temp\item-{n:05}.tmp")))
            .collect();
        let rows: Vec<PathBuf> = (0..40_000)
            .map(|n| PathBuf::from(format!(r"C:\Users\Someone\AppData\Local\Temp\item-{n:05}.tmp")))
            .collect();
        let began = std::time::Instant::now();
        let set = Removed::new(&removed);
        let kept = rows.iter().filter(|p| !set.covers(p)).count();
        assert_eq!(kept, 20_000);
        assert!(
            began.elapsed() < std::time::Duration::from_secs(2),
            "took {:?}",
            began.elapsed()
        );
    }
    #[test]
    fn removed_subtrees_cover_aliases_but_not_neighbor_names() {
        let roots = vec![PathBuf::from(r"C:\Owned\Folder")];
        assert!(under_any(
            Path::new(r"\\?\c:\owned\folder\child.txt"),
            &roots
        ));
        assert!(!under_any(
            Path::new(r"C:\Owned\Folder-two\child.txt"),
            &roots
        ));
    }
}
