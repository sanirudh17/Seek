//! Git status in the file list: in a folder inside a Git repository, each
//! changed file says how (Changed, Staged, New, Conflict) and each folder how
//! many changes it holds, with the branch in the status bar. Git stays the
//! authority: `git status` runs off the UI thread when a folder opens or
//! changes, and nothing is written. Outside a repository nothing runs.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Changed in the working tree (maybe staged too).
    Changed,
    /// Staged, with nothing more changed since.
    Staged,
    /// Not tracked by Git.
    New,
    /// Merge conflict.
    Conflict,
}

/// One folder's Git state, for its rows.
#[derive(Clone, Debug, Default)]
pub struct Marks {
    pub folder: PathBuf,
    pub branch: String,
    /// Changes in the whole repository.
    pub total: usize,
    files: HashMap<String, Mark>,
    /// Changes under a folder (any depth), by folder.
    inside: HashMap<String, u32>,
}

fn key(path: &Path) -> String {
    path.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.branch.is_empty() && self.files.is_empty()
    }
    pub fn mark(&self, path: &Path) -> Option<Mark> {
        if self.files.is_empty() {
            return None;
        }
        self.files.get(&key(path)).copied()
    }
    /// Changes inside a folder, when it has any.
    pub fn inside(&self, path: &Path) -> Option<u32> {
        if self.inside.is_empty() {
            return None;
        }
        self.inside.get(&key(path)).copied()
    }
}

/// The repository `folder` is in: the nearest folder above with a `.git`.
/// A folder inside `.git` itself is not in a working tree.
pub fn repository(folder: &Path) -> Option<PathBuf> {
    if folder.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")) {
        return None;
    }
    folder.ancestors().take(64).find(|dir| dir.join(".git").exists()).map(Path::to_path_buf)
}

fn git() -> Option<&'static crate::worktrees::Git> {
    static GIT: OnceLock<Option<crate::worktrees::Git>> = OnceLock::new();
    GIT.get_or_init(crate::worktrees::Git::find).as_ref()
}

/// Reads `git status` for the repository `folder` is in.
pub fn read(folder: &Path) -> Option<Marks> {
    let root = repository(folder)?;
    let out = git()?.run(&root, &["status", "--porcelain=v1", "-z", "-b", "--untracked-files=normal"], None).ok()?;
    Some(parse(&root, folder, &out))
}

pub(crate) fn parse(root: &Path, folder: &Path, out: &[u8]) -> Marks {
    let mut marks = Marks { folder: folder.to_path_buf(), ..Default::default() };
    let mut entries = out.split(|b| *b == 0).filter(|e| !e.is_empty()).peekable();
    while let Some(entry) = entries.next() {
        let text = String::from_utf8_lossy(entry);
        if let Some(head) = text.strip_prefix("## ") {
            // "main...origin/main [ahead 1]", "No commits yet on main", "HEAD (no branch)".
            let head = head.strip_prefix("No commits yet on ").unwrap_or(head);
            marks.branch = head.split("...").next().unwrap_or(head).split(' ').next().unwrap_or("").to_string();
            continue;
        }
        if text.len() < 4 {
            continue;
        }
        let (x, y) = (text.as_bytes()[0], text.as_bytes()[1]);
        let path = &text[3..];
        // A rename or copy names the old path next; it is not shown.
        if matches!(x, b'R' | b'C') {
            entries.next();
        }
        let mark = match (x, y) {
            (b'?', b'?') => Mark::New,
            (b'!', b'!') => continue,
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => Mark::Conflict,
            (_, b' ') => Mark::Staged,
            _ => Mark::Changed,
        };
        marks.total += 1;
        let full = root.join(path.trim_end_matches('/'));
        marks.files.insert(key(&full), mark);
        // Every folder between the repository and the file holds one more change.
        let mut dir = full.parent();
        while let Some(d) = dir {
            if d.as_os_str().len() < root.as_os_str().len() {
                break;
            }
            *marks.inside.entry(key(d)).or_default() += 1;
            if d == root {
                break;
            }
            dir = d.parent();
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_marks_files_and_counts_folders() {
        let root = Path::new(r"C:\Repo");
        let out = b"## main...origin/main [ahead 1]\0 M src/lib.rs\0M  README.md\0?? notes/\0UU src/merge.rs\0R  new.txt\0old.txt\0";
        let marks = parse(root, &root.join("src"), out);
        assert_eq!(marks.branch, "main");
        assert_eq!(marks.total, 5);
        assert_eq!(marks.mark(Path::new(r"C:\Repo\src\lib.rs")), Some(Mark::Changed));
        assert_eq!(marks.mark(Path::new(r"c:\repo\README.md")), Some(Mark::Staged));
        assert_eq!(marks.mark(Path::new(r"C:\Repo\notes")), Some(Mark::New));
        assert_eq!(marks.mark(Path::new(r"C:\Repo\src\merge.rs")), Some(Mark::Conflict));
        assert_eq!(marks.mark(Path::new(r"C:\Repo\new.txt")), Some(Mark::Staged));
        assert_eq!(marks.mark(Path::new(r"C:\Repo\old.txt")), None);
        assert_eq!(marks.inside(Path::new(r"C:\Repo\src")), Some(2));
        assert_eq!(marks.inside(root), Some(5));
    }

    #[test]
    fn a_folder_in_git_metadata_is_no_working_tree() {
        assert_eq!(repository(Path::new(r"C:\Repo\.git\objects")), None);
    }
}
