//! Comparing the folders shown in two panes, matched by name.
use crate::backend::Row;
use std::collections::HashMap;
use std::path::PathBuf;

/// How a row stands against the other pane. Rows with an equal twin get no
/// mark, so only differences stand out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// No item of this name in the other pane.
    OnlyHere,
    /// Modified later than the other pane's copy.
    Newer,
    /// Modified earlier than the other pane's copy.
    Older,
    /// Same time, different size.
    Differs,
}

impl Mark {
    pub fn label(self) -> &'static str {
        match self {
            Mark::OnlyHere => "Only here",
            Mark::Newer => "Newer",
            Mark::Older => "Older",
            Mark::Differs => "Differs",
        }
    }
}

pub type Marks = HashMap<PathBuf, Mark>;

/// Two seconds either way still count as the same time: FAT and ZIP keep
/// times to two seconds, and copies across them round.
const SAME_TIME: u32 = 2;

fn key(row: &Row) -> String {
    row.file
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn folder(row: &Row) -> bool {
    row.file.kind & 3 == seek_engine::walk::KIND_DIR
}

fn mark(here: &Row, there: Option<&Row>) -> Option<Mark> {
    let Some(there) = there else {
        return Some(Mark::OnlyHere);
    };
    if folder(here) != folder(there) {
        return Some(Mark::Differs);
    }
    // Folders are matched by name only: their contents are another folder.
    if folder(here) {
        return None;
    }
    if here.file.mtime > there.file.mtime.saturating_add(SAME_TIME) {
        Some(Mark::Newer)
    } else if there.file.mtime > here.file.mtime.saturating_add(SAME_TIME) {
        Some(Mark::Older)
    } else if here.file.size != there.file.size {
        Some(Mark::Differs)
    } else {
        None
    }
}

/// Marks for each side's rows against the other's.
pub fn compare(left: &[Row], right: &[Row]) -> (Marks, Marks) {
    let index = |rows: &[Row]| -> HashMap<String, usize> {
        rows.iter().enumerate().map(|(i, row)| (key(row), i)).collect()
    };
    let (left_names, right_names) = (index(left), index(right));
    let side = |rows: &[Row], others: &[Row], names: &HashMap<String, usize>| -> Marks {
        rows.iter()
            .filter_map(|row| {
                let twin = names.get(&key(row)).map(|i| &others[*i]);
                mark(row, twin).map(|m| (row.file.path.clone(), m))
            })
            .collect()
    };
    (
        side(left, right, &right_names),
        side(right, left, &left_names),
    )
}

/// One line saying how the focused side differs.
pub fn summary(marks: &Marks) -> String {
    if marks.is_empty() {
        return "Comparing panes · no differences on this side".into();
    }
    let count = |m: Mark| marks.values().filter(|v| **v == m).count();
    let parts: Vec<String> = [Mark::OnlyHere, Mark::Newer, Mark::Older, Mark::Differs]
        .into_iter()
        .filter_map(|m| {
            let n = count(m);
            (n > 0).then(|| format!("{n} {}", m.label().to_lowercase()))
        })
        .collect();
    format!("Comparing panes · {}", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use seek_engine::Found;

    fn row(path: &str, kind: u8, size: u64, mtime: u32) -> Row {
        Row::new(Found {
            path: path.into(),
            kind,
            size,
            mtime,
            score: 0,
        })
    }
    const F: u8 = seek_engine::walk::KIND_FILE;
    const D: u8 = seek_engine::walk::KIND_DIR;

    #[test]
    fn differences_are_marked_on_each_side_and_twins_are_not() {
        let left = vec![
            row(r"C:\a\same.txt", F, 5, 100),
            row(r"C:\a\Report.PDF", F, 9, 500),
            row(r"C:\a\old.txt", F, 1, 100),
            row(r"C:\a\size.bin", F, 1, 100),
            row(r"C:\a\only-left", D, 0, 1),
            row(r"C:\a\both", D, 0, 1),
            row(r"C:\a\rounded.zip", F, 3, 101),
        ];
        let right = vec![
            row(r"D:\b\same.txt", F, 5, 100),
            row(r"D:\b\report.pdf", F, 9, 400),
            row(r"D:\b\old.txt", F, 1, 900),
            row(r"D:\b\size.bin", F, 2, 100),
            row(r"D:\b\both", D, 0, 999),
            row(r"D:\b\rounded.zip", F, 3, 102),
            row(r"D:\b\extra.txt", F, 1, 1),
        ];
        let (l, r) = compare(&left, &right);
        assert_eq!(l.get(&PathBuf::from(r"C:\a\same.txt")), None);
        assert_eq!(l[&PathBuf::from(r"C:\a\Report.PDF")], Mark::Newer, "names match case-blind");
        assert_eq!(r[&PathBuf::from(r"D:\b\report.pdf")], Mark::Older);
        assert_eq!(l[&PathBuf::from(r"C:\a\old.txt")], Mark::Older);
        assert_eq!(l[&PathBuf::from(r"C:\a\size.bin")], Mark::Differs);
        assert_eq!(l[&PathBuf::from(r"C:\a\only-left")], Mark::OnlyHere);
        assert_eq!(l.get(&PathBuf::from(r"C:\a\both")), None, "folders match by name");
        assert_eq!(l.get(&PathBuf::from(r"C:\a\rounded.zip")), None, "2 s rounding is the same time");
        assert_eq!(r[&PathBuf::from(r"D:\b\extra.txt")], Mark::OnlyHere);
        assert_eq!(summary(&l), "Comparing panes · 1 only here, 1 newer, 1 older, 1 differs");
    }

    #[test]
    fn a_file_against_a_folder_of_the_same_name_differs() {
        let (l, _) = compare(&[row(r"C:\a\x", F, 1, 1)], &[row(r"D:\b\x", D, 0, 1)]);
        assert_eq!(l[&PathBuf::from(r"C:\a\x")], Mark::Differs);
    }
}
