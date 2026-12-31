//! Visible list order, independent of rendering. Children are supplied by the index.
use crate::backend::Row;
use gpui_component::table::ColumnSort;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

/// Whether any path may appear twice. A large list is checked on every core by
/// sorting path hashes, which is several times faster than inserting 100,000
/// paths into a set; equal hashes are confirmed by the caller's exact check.
fn maybe_repeated(rows: &[Row]) -> bool {
    use rayon::prelude::*;
    use std::hash::BuildHasher as _;
    if rows.len() < 20_000 {
        return true;
    }
    let state = foldhash::fast::FixedState::default();
    let mut hashes: Vec<u64> = rows
        .par_iter()
        .map(|row| state.hash_one(row.file.path.as_os_str()))
        .collect();
    hashes.par_sort_unstable();
    hashes.windows(2).any(|pair| pair[0] == pair[1])
}
pub fn flatten(
    base: &[Row],
    children: &mut HashMap<PathBuf, Vec<Row>>,
    expanded: &HashSet<PathBuf>,
    sort: Option<(usize, ColumnSort)>,
) -> (Vec<Row>, Vec<usize>) {
    let compare = |a: &Row, b: &Row| {
        let (column, direction) = sort.unwrap_or((0, ColumnSort::Ascending));
        let primary = match column {
            0 => seek_engine::paths::cmp_ci(&a.sort_name, &b.sort_name),
            1 => a.file.mtime.cmp(&b.file.mtime),
            2 => a.file.size.cmp(&b.file.size),
            3 => a.kind.cmp(&b.kind),
            _ => seek_engine::paths::cmp_ci(
                &seek_engine::paths::internal(
                    a.file
                        .path
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new("")),
                ),
                &seek_engine::paths::internal(
                    b.file
                        .path
                        .parent()
                        .unwrap_or_else(|| std::path::Path::new("")),
                ),
            ),
        };
        let primary = if direction == ColumnSort::Descending {
            primary.reverse()
        } else {
            primary
        };
        if column == 0 {
            primary
        } else {
            // Keep equal dates/sizes/types in stable A-Z name order instead of
            // flipping ties to Z-A when descending.
            primary.then_with(|| seek_engine::paths::cmp_ci(&a.sort_name, &b.sort_name))
        }
    };
    // Nothing expanded (the usual case): the rows themselves, sorted. Rows
    // share their data, so this copies references, not names.
    if expanded.is_empty() {
        let mut rows: Vec<Row> = if maybe_repeated(base) {
            let mut seen =
                HashSet::with_capacity_and_hasher(base.len(), foldhash::fast::FixedState::default());
            base.iter()
                .filter(|row| seen.insert(row.file.path.as_os_str()))
                .cloned()
                .collect()
        } else {
            base.to_vec()
        };
        if sort.is_some() {
            if rows.len() > 20_000 {
                use rayon::slice::ParallelSliceMut as _;
                rows.par_sort_by(compare);
            } else {
                rows.sort_by(compare);
            }
        }
        let depths = vec![0; rows.len()];
        return (rows, depths);
    }
    let mut roots: Vec<_> = base.iter().collect();
    if sort.is_some() {
        roots.sort_by(|a, b| compare(a, b));
    }
    for items in children.values_mut() {
        items.sort_by(compare);
    }
    let expanded_roots: Vec<_> = expanded
        .iter()
        .filter(|p| base.iter().any(|r| r.file.path == **p))
        .collect();
    let mut pending: Vec<_> = roots
        .into_iter()
        .rev()
        .filter(|row| {
            !expanded_roots
                .iter()
                .any(|p| row.file.path != ***p && row.file.path.starts_with(p))
        })
        .map(|row| (row, 0))
        .collect();
    let mut seen = HashSet::new();
    let (mut rows, mut depths) = (Vec::new(), Vec::new());
    while let Some((row, depth)) = pending.pop() {
        if !seen.insert(row.file.path.as_os_str()) {
            continue;
        }
        rows.push(row.clone());
        depths.push(depth);
        if expanded.contains(&row.file.path)
            && let Some(items) = children.get(&row.file.path)
        {
            pending.extend(items.iter().rev().map(|child| (child, depth + 1)));
        }
    }
    (rows, depths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "timing probe"]
    fn flatten_100k_timing() {
        let base: Vec<Row> = Row::many((0..100_000).map(|i| seek_engine::Found {
            path: format!(r"C:\bench\files-100000\file-{i:06}.txt").into(),
            kind: seek_engine::walk::KIND_FILE,
            size: 12,
            mtime: 1_800_000_000 + i / 3000,
            score: 0,
        }).collect());
        for sort in [None, Some((1, ColumnSort::Descending)), Some((0, ColumnSort::Ascending))] {
            let began = std::time::Instant::now();
            let _ = flatten(&base, &mut HashMap::new(), &HashSet::new(), sort);
            println!("{sort:?}: {:.1} ms", began.elapsed().as_secs_f64() * 1000.);
        }
        let mut twice = base.clone();
        twice.push(base[500].clone());
        assert_eq!(flatten(&twice, &mut HashMap::new(), &HashSet::new(), None).0.len(), 100_000);
    }
    fn row(path: &str, kind: u8, size: u64) -> Row {
        Row::new(seek_engine::Found {
            path: path.into(),
            kind,
            size,
            mtime: 1,
            score: 0,
        })
    }
    #[test]
    fn nested_expansion_sorts_each_level_and_deduplicates_search_hits() {
        let folder = row(r"C:\Test\folder", seek_engine::walk::KIND_DIR, 0);
        let nested = row(r"C:\Test\folder\Nested", seek_engine::walk::KIND_DIR, 0);
        let a = row(r"C:\Test\folder\a.txt", 0, 20);
        let z = row(r"C:\Test\folder\z.txt", 0, 10);
        let deep = row(r"C:\Test\folder\Nested\deep.txt", 0, 1);
        let mut children = HashMap::from([
            (
                folder.file.path.clone(),
                vec![z.clone(), nested.clone(), a.clone()],
            ),
            (nested.file.path.clone(), vec![deep.clone()]),
        ]);
        let mut expanded = HashSet::from([folder.file.path.clone(), nested.file.path.clone()]);
        let base = vec![z.clone(), folder.clone(), nested.clone(), deep.clone()];
        let (rows, depths) = flatten(
            &base,
            &mut children,
            &expanded,
            Some((0, ColumnSort::Ascending)),
        );
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["folder", "a.txt", "Nested", "deep.txt", "z.txt"]
        );
        assert_eq!(depths, [0, 1, 1, 2, 1]);
        let (rows, _) = flatten(
            &base,
            &mut children,
            &expanded,
            Some((0, ColumnSort::Descending)),
        );
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["folder", "z.txt", "Nested", "deep.txt", "a.txt"]
        );
        expanded.clear();
        let (rows, depths) = flatten(&[folder], &mut children, &expanded, None);
        assert_eq!(rows.len(), 1);
        assert_eq!(depths, [0]);
    }

    #[test]
    fn descending_date_and_size_keep_ties_in_ascending_name_order() {
        let mk = |name: &str, mtime: u32, size: u64| {
            Row::new(seek_engine::Found {
                path: format!(r"C:\Test\{name}").into(),
                kind: seek_engine::walk::KIND_FILE,
                size,
                mtime,
                score: 0,
            })
        };
        let base = vec![
            mk("charlie.png", 100, 50),
            mk("alpha.png", 100, 50),
            mk("bravo.png", 200, 10),
        ];
        let (by_date, _) = flatten(
            &base,
            &mut HashMap::new(),
            &HashSet::new(),
            Some((1, ColumnSort::Descending)),
        );
        assert_eq!(
            by_date.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["bravo.png", "alpha.png", "charlie.png"]
        );
        let (by_size, _) = flatten(
            &base,
            &mut HashMap::new(),
            &HashSet::new(),
            Some((2, ColumnSort::Descending)),
        );
        assert_eq!(
            by_size.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["alpha.png", "charlie.png", "bravo.png"]
        );
    }
}
