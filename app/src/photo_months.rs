//! The Photos view's months: its rows are newest first, so each month is
//! one run of rows. The heading names the month at the top of the view and
//! the timeline beside the grid jumps to any month.
use chrono::{Datelike, Local, TimeZone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    /// Index of the month's first row.
    pub first: usize,
    pub photos: usize,
    pub videos: usize,
}

impl Month {
    pub fn title(&self) -> String {
        format!("{} {}", NAMES[self.month as usize - 1], self.year)
    }
    pub fn counts(&self) -> String {
        let plural = |n: usize, one: &str, many: &str| {
            format!("{n} {}", if n == 1 { one } else { many })
        };
        match (self.photos, self.videos) {
            (p, 0) => plural(p, "photo", "photos"),
            (0, v) => plural(v, "video", "videos"),
            (p, v) => format!("{}, {}", plural(p, "photo", "photos"), plural(v, "video", "videos")),
        }
    }
}

const NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

fn year_month(mtime: u32) -> (i32, u32) {
    match Local.timestamp_opt(mtime as i64, 0).single() {
        Some(date) => (date.year(), date.month()),
        None => (1970, 1),
    }
}

/// Group rows (newest first) into months. `video` says which rows are videos.
pub fn months<T>(rows: &[T], mtime: impl Fn(&T) -> u32, video: impl Fn(&T) -> bool) -> Vec<Month> {
    let mut out: Vec<Month> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (year, month) = year_month(mtime(row));
        let is_video = video(row);
        match out.last_mut() {
            Some(last) if last.year == year && last.month == month => {
                if is_video {
                    last.videos += 1;
                } else {
                    last.photos += 1;
                }
            }
            _ => out.push(Month {
                year,
                month,
                first: i,
                photos: usize::from(!is_video),
                videos: usize::from(is_video),
            }),
        }
    }
    out
}

/// The Photos grid's lines: each month starts a line of its own, so the line
/// at the top of the view (and the line a month jump brings there) belongs
/// to one month only.
#[derive(Debug, PartialEq, Eq)]
pub struct Lines {
    /// Each line's first row.
    starts: Vec<usize>,
    total: usize,
}

impl Lines {
    pub fn new(months: &[Month], total: usize, columns: usize) -> Self {
        let columns = columns.max(1);
        let mut starts = Vec::with_capacity(total / columns + months.len());
        for (i, month) in months.iter().enumerate() {
            let end = months.get(i + 1).map_or(total, |next| next.first);
            starts.extend((month.first..end).step_by(columns));
        }
        Lines { starts, total }
    }
    pub fn len(&self) -> usize {
        self.starts.len()
    }
    /// The rows of `line`; empty past the last line.
    pub fn rows(&self, line: usize) -> std::ops::Range<usize> {
        match self.starts.get(line) {
            Some(&start) => start..self.starts.get(line + 1).copied().unwrap_or(self.total),
            None => self.total..self.total,
        }
    }
    /// The line holding `row`.
    pub fn line_of(&self, row: usize) -> usize {
        self.starts.partition_point(|&start| start <= row).saturating_sub(1)
    }
}

/// Whether a timestamp falls in `period`: a year, or one month of it.
pub fn within(mtime: u32, (year, month): (i32, Option<u32>)) -> bool {
    let (y, m) = year_month(mtime);
    y == year && month.is_none_or(|month| month == m)
}

/// A period's name: "2026" or "December 2026".
pub fn period_title((year, month): (i32, Option<u32>)) -> String {
    match month {
        Some(month) => format!("{} {year}", NAMES[(month.clamp(1, 12) - 1) as usize]),
        None => year.to_string(),
    }
}

/// The month holding row `index`.
pub fn at(months: &[Month], index: usize) -> Option<&Month> {
    let after = months.partition_point(|m| m.first <= index);
    months.get(after.checked_sub(1)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(year: i32, month: u32, day: u32) -> u32 {
        Local
            .with_ymd_and_hms(year, month, day, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp() as u32
    }

    #[test]
    fn rows_group_into_months_newest_first() {
        let rows = [
            (stamp(2026, 12, 14), false),
            (stamp(2026, 12, 2), true),
            (stamp(2026, 11, 30), false),
            (stamp(2025, 11, 30), false),
        ];
        let found = months(&rows, |r| r.0, |r| r.1);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].title(), "December 2026");
        assert_eq!(found[0].counts(), "1 photo, 1 video");
        assert_eq!(found[1].first, 2);
        assert_eq!(found[2].year, 2025);
        assert_eq!(found[2].month, 11);
        assert_eq!(at(&found, 0).unwrap().month, 12);
        assert_eq!(at(&found, 1).unwrap().month, 12);
        assert_eq!(at(&found, 2).unwrap().first, 2);
        assert_eq!(at(&found, 3).unwrap().year, 2025);
        assert!(at(&[], 0).is_none());
        assert!(within(stamp(2026, 12, 14), (2026, None)));
        assert!(within(stamp(2026, 12, 14), (2026, Some(12))));
        assert!(!within(stamp(2026, 11, 14), (2026, Some(12))));
        assert!(!within(stamp(2025, 12, 14), (2026, None)));
        assert_eq!(period_title((2026, Some(12))), "December 2026");
        assert_eq!(period_title((2025, None)), "2025");
    }

    #[test]
    fn every_month_starts_its_own_line() {
        let m = |first, n| Month { year: 2026, month: 1, first, photos: n, videos: 0 };
        // 5 in the first month, 2 in the second, 4 in the third; 4 columns.
        let months = [m(0, 5), m(5, 2), m(7, 4)];
        let lines = Lines::new(&months, 11, 4);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines.rows(0), 0..4);
        assert_eq!(lines.rows(1), 4..5);
        assert_eq!(lines.rows(2), 5..7);
        assert_eq!(lines.rows(3), 7..11);
        assert_eq!(lines.rows(9), 11..11);
        assert_eq!((lines.line_of(4), lines.line_of(5), lines.line_of(6), lines.line_of(10)), (1, 2, 2, 3));
    }
}
