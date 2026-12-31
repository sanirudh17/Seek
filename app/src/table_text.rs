//! The first rows of a CSV or TSV file as a table: quoted fields, quoted
//! line breaks, and the delimiter the file really uses.
use crate::document_preview::Sheet;

/// Enough for the rows shown, whatever the size of the file.
pub const READ: u64 = 4 * 1024 * 1024;
const ROWS: usize = 100;
const COLUMNS: usize = 12;
const CELL: usize = 256;

/// The delimiter splitting the opening lines most evenly. Semicolons are
/// what Excel writes where the comma is the decimal mark.
fn delimiter(text: &str) -> char {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(10).collect();
    let count = |line: &str, mark: char| {
        let mut quoted = false;
        line.chars()
            .filter(|c| {
                if *c == '"' {
                    quoted = !quoted;
                }
                *c == mark && !quoted
            })
            .count()
    };
    [',', ';', '\t', '|']
        .into_iter()
        .max_by_key(|mark| {
            let counts: Vec<usize> = lines.iter().map(|l| count(l, *mark)).collect();
            let first = counts.first().copied().unwrap_or(0);
            let even = counts.iter().filter(|n| **n == first && first > 0).count();
            // `max_by_key` keeps the last of equals; the comma leads on ties.
            (even, first, *mark == ',')
        })
        .unwrap_or(',')
}

pub fn read(text: &str, tabs: bool, whole: bool) -> Sheet {
    let text = text.trim_start_matches('\u{feff}');
    let mark = if tabs { '\t' } else { delimiter(text) };
    let mut rows: Vec<Vec<String>> = vec![];
    let (mut total_rows, mut total_cols) = (0, 0);
    let (mut cells, mut cell, mut width) = (Vec::<String>::new(), String::new(), 0usize);
    let (mut quoted, mut any, mut held) = (false, false, 0usize);
    let mut chars = text.chars().peekable();
    loop {
        let next = chars.next();
        let end_row = match next {
            None => true,
            Some('\n') => !quoted,
            _ => false,
        };
        if end_row || (next == Some(mark) && !quoted) {
            width += 1;
            if cells.len() < COLUMNS {
                cells.push(std::mem::take(&mut cell).trim().to_string());
            }
            cell.clear();
            held = 0;
        }
        if end_row {
            // A blank line is not a row.
            if any {
                total_rows += 1;
                total_cols = total_cols.max(width);
                if rows.len() < ROWS {
                    rows.push(std::mem::take(&mut cells));
                }
            }
            cells.clear();
            (width, any, quoted) = (0, false, false);
            if next.is_none() {
                break;
            }
            continue;
        }
        let Some(c) = next else { break };
        if c == mark && !quoted {
            any = true;
            continue;
        }
        if c == '"' {
            any = true;
            if quoted && chars.peek() == Some(&'"') {
                chars.next();
            } else if quoted || held == 0 {
                quoted = !quoted;
                continue;
            }
        }
        if c == '\r' {
            continue;
        }
        any |= !c.is_whitespace();
        if held < CELL {
            cell.push(if c.is_control() { ' ' } else { c });
        }
        held += 1;
    }
    Sheet {
        name: match (whole, total_rows) {
            (true, n) if n <= rows.len() => format!("{n} {}", if n == 1 { "row" } else { "rows" }),
            (true, n) => format!("First {} of {n} rows", rows.len()),
            (false, _) => format!("First {} rows", rows.len()),
        },
        total_rows,
        total_cols,
        rows,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::read;
    #[test]
    fn quotes_delimiters_and_blank_lines() {
        let sheet = read("\u{feff}name,note\r\nAda,\"a, \"\"b\"\"\nc\"\r\n\r\nBo,\r\n", false, true);
        assert_eq!(sheet.rows, vec![vec!["name", "note"], vec!["Ada", "a, \"b\" c"], vec!["Bo", ""]]);
        assert_eq!((sheet.total_rows, sheet.total_cols), (3, 2));
        assert_eq!(sheet.name, "3 rows");
        let sheet = read("a;b;c\n1,5;2,5;3\n", false, true);
        assert_eq!(sheet.rows[1], ["1,5", "2,5", "3"]);
        assert_eq!(read("a\tb\n1\t2", true, true).rows[1], ["1", "2"]);
        assert_eq!(read("one\ntwo\n", false, true).rows, vec![vec!["one"], vec!["two"]]);
        assert!(read("", false, true).rows.is_empty());
    }
    #[test]
    fn only_the_first_rows_and_columns_are_kept() {
        let line = vec!["x"; 40].join(",") + "\n";
        let sheet = read(&line.repeat(250), false, true);
        assert_eq!((sheet.rows.len(), sheet.rows[0].len()), (100, 12));
        assert_eq!((sheet.total_rows, sheet.total_cols), (250, 40));
        assert_eq!(sheet.name, "First 100 of 250 rows");
        assert_eq!(read(&line.repeat(250), false, false).name, "First 100 rows");
    }
}
