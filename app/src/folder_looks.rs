//! Each folder's own view and sort, as File Explorer and Arke keep them: a
//! folder you switched to Icons or sorted by size opens that way next time.
//! Only folders the user changed are kept, the most recent last.
use crate::settings::View;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderLook {
    /// The folder, lower case, without a trailing separator.
    pub folder: String,
    pub view: View,
    /// Sorted column and whether it runs descending; none is the default order.
    pub sort: Option<(usize, bool)>,
}

/// How many folders are remembered; the least recently changed go first.
pub const LIMIT: usize = 400;

fn key(folder: &Path) -> String {
    let text = folder.to_string_lossy().to_lowercase();
    let trimmed = text.trim_end_matches(['\\', '/']);
    // Keep a drive root's separator: "c:\" not "c:".
    if trimmed.ends_with(':') { format!("{trimmed}\\") } else { trimmed.to_string() }
}

pub fn find<'a>(looks: &'a [FolderLook], folder: &Path) -> Option<&'a FolderLook> {
    let key = key(folder);
    looks.iter().rev().find(|look| look.folder == key)
}

/// Remember `folder`'s look. Returns whether anything changed.
pub fn record(
    looks: &mut Vec<FolderLook>,
    folder: &Path,
    view: View,
    sort: Option<(usize, bool)>,
) -> bool {
    let key = key(folder);
    if let Some(at) = looks.iter().position(|look| look.folder == key) {
        if looks[at].view == view && looks[at].sort == sort {
            return false;
        }
        looks.remove(at);
    }
    looks.push(FolderLook { folder: key, view, sort });
    if looks.len() > LIMIT {
        let extra = looks.len() - LIMIT;
        looks.drain(..extra);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn folders_keep_their_own_view_and_sort() {
        let mut looks = vec![];
        assert!(record(&mut looks, Path::new(r"C:\Users\Me\Pictures\"), View::Photos, None));
        assert!(record(&mut looks, Path::new(r"D:\"), View::Icons, Some((2, true))));
        // Same look again: nothing to save.
        assert!(!record(&mut looks, Path::new(r"c:\users\me\pictures"), View::Photos, None));
        let pictures = find(&looks, Path::new(r"C:\USERS\me\Pictures")).unwrap();
        assert_eq!(pictures.view, View::Photos);
        assert_eq!(find(&looks, Path::new(r"D:\")).unwrap().sort, Some((2, true)));
        assert!(find(&looks, Path::new(r"D:\Other")).is_none());
        // A change moves the folder to the end.
        assert!(record(&mut looks, Path::new(r"C:\Users\Me\Pictures"), View::List, Some((1, false))));
        assert_eq!(looks.len(), 2);
        assert_eq!(looks[1].view, View::List);
    }

    #[test]
    fn only_the_most_recent_folders_are_kept() {
        let mut looks = vec![];
        for i in 0..LIMIT + 5 {
            record(&mut looks, &PathBuf::from(format!(r"C:\f{i}")), View::Icons, None);
        }
        assert_eq!(looks.len(), LIMIT);
        assert!(find(&looks, Path::new(r"C:\f0")).is_none());
        assert!(find(&looks, &PathBuf::from(format!(r"C:\f{}", LIMIT + 4))).is_some());
    }
}
