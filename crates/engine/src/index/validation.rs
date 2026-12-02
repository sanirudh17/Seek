//! Validate persisted dimensions before constructing typed mmap views, then
//! reject broken references instead of panicking during the first query.
use super::*;

pub(super) fn checked_sections(
    n: usize,
    d: usize,
    u: usize,
    names_len: usize,
    bytes: usize,
) -> Option<([usize; NSEC], usize)> {
    if n == 0 || d == 0 || u == 0 || d > n || u > n {
        return None;
    }
    for count in [n, d, u, names_len] {
        u32::try_from(count).ok()?;
    }
    // Every index contains several four-byte entry arrays. This bound also
    // keeps the original section arithmetic safe on smaller address spaces.
    if n > bytes.checked_sub(HDR)? / 4 {
        return None;
    }
    u.checked_add(1)?.checked_mul(4)?;
    u.div_ceil(64).checked_mul(NBITMAPS)?.checked_mul(8)?;
    n.div_ceil(ZONE).checked_mul(std::mem::size_of::<Zone>())?;
    let lens = section_lens(n, d, u, names_len);
    let mut offsets = [0; NSEC];
    let mut at = HDR;
    for (offset, len) in offsets.iter_mut().zip(lens) {
        *offset = at;
        at = at.checked_add(len)?.checked_add(63)? & !63;
    }
    (at <= bytes).then_some((offsets, at))
}

impl Index {
    pub(super) fn valid_structure(&self) -> bool {
        use rayon::prelude::*;
        let parallel = self.n >= 8192;
        let monotonic = |values: &[u32], last: usize| {
            values.first() == Some(&0)
                && values.last().copied().map(|v| v as usize) == Some(last)
                && if parallel {
                    values.par_windows(2).all(|w| w[0] <= w[1])
                } else {
                    values.windows(2).all(|w| w[0] <= w[1])
                }
        };
        let ent_name = self.ent_name();
        let parent = self.parent();
        let dir_entry = self.dir_entry();
        let dir_start = self.dir_start();
        let dir_len = self.dir_len();
        let dir_end = self.dir_end();
        let dir_parent = self.dir_parent();
        let kind = self.kind();
        let dir_prior = self.dir_prior();
        let name_ents_off = self.name_ents_off();
        let name_ents = self.name_ents();

        let basic_ok = monotonic(self.name_off(), self.names_len)
            && monotonic(name_ents_off, self.n)
            && dir_entry.first() == Some(&0)
            && dir_entry.last().is_some_and(|&v| (v as usize) < self.n)
            && dir_parent[0] == 0
            && parent[0] == 0
            && dir_end[0] as usize == self.n
            && self.ext_table().iter().all(|ext| ext[0] <= 15)
            && if parallel {
                ent_name.par_iter().all(|&v| (v as usize) < self.u)
                    && parent.par_iter().all(|&v| (v as usize) < self.d)
                    && dir_entry.par_windows(2).all(|w| w[0] < w[1])
            } else {
                ent_name.iter().all(|&v| (v as usize) < self.u)
                    && parent.iter().all(|&v| (v as usize) < self.d)
                    && dir_entry.windows(2).all(|w| w[0] < w[1])
            };
        if !basic_ok {
            return false;
        }

        let check_dir = |d: usize| -> Option<usize> {
            let e = dir_entry[d] as usize;
            let start = dir_start[d] as usize;
            let len = dir_len[d] as usize;
            let end = dir_end[d] as usize;
            if kind[e] & 3 != KIND_DIR
                || parent[e] != dir_parent[d]
                || (d != 0 && dir_parent[d] as usize >= d)
                || start <= e
                || start > self.n
                || len > self.n - start
                || end < start + len
                || end > self.n
            {
                return None;
            }
            Some(len)
        };
        let total_children = if parallel {
            (0..self.d)
                .into_par_iter()
                .try_fold(
                    || 0usize,
                    |acc, d| {
                        let len = check_dir(d)?;
                        acc.checked_add(len).filter(|&sum| sum < self.n)
                    },
                )
                .try_reduce(
                    || 0usize,
                    |a, b| a.checked_add(b).filter(|&sum| sum < self.n),
                )
        } else {
            let mut sum = 0usize;
            let mut ok = true;
            for d in 0..self.d {
                let Some(len) = check_dir(d) else {
                    ok = false;
                    break;
                };
                if len > self.n - 1 - sum {
                    ok = false;
                    break;
                }
                sum += len;
            }
            ok.then_some(sum)
        };
        if total_children != Some(self.n - 1) {
            return false;
        }

        let check_parent_range = |entry: usize| -> bool {
            let d = parent[entry] as usize;
            let start = dir_start[d] as usize;
            entry >= start && entry - start < dir_len[d] as usize
        };
        let parents_ok = if parallel {
            (1..self.n).into_par_iter().all(check_parent_range)
        } else {
            (1..self.n).all(check_parent_range)
        };
        if !parents_ok {
            return false;
        }

        let check_name = |name: usize| -> bool {
            let entries = &name_ents[name_ents_off[name] as usize..name_ents_off[name + 1] as usize];
            if entries
                .iter()
                .any(|&e| e as usize >= self.n || ent_name[e as usize] as usize != name)
            {
                return false;
            }
            entries.windows(2).all(|w| {
                // The portable core orders a name's entries by descending
                // directory prior, then entry ordinal within that prior.
                let key = |e: u32| (std::cmp::Reverse(dir_prior[parent[e as usize] as usize]), e);
                key(w[0]) < key(w[1])
            })
        };
        if parallel {
            (0..self.u).into_par_iter().all(check_name)
        } else {
            (0..self.u).all(check_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Index {
        Index::build(
            vec![Listing {
                id: 0,
                names: vec![],
                ents: vec![],
            }],
            7,
            123,
            &[],
        )
    }

    #[test]
    fn duplicate_names_in_different_ranking_folders_remain_loadable() {
        let file = || Listing {
            id: 0,
            names: b"report.txt".to_vec(),
            ents: vec![crate::walk::RawEnt {
                name_off: 0,
                name_len: 10,
                kind: 0,
                size: 1,
                mtime: 42,
                child: crate::walk::NONE,
            }],
        };
        let mut a = file();
        a.id = 1;
        let mut b = file();
        b.id = 2;
        let root = Listing {
            id: 0,
            names: b"AAADownloads".to_vec(),
            ents: vec![
                crate::walk::RawEnt {
                    name_off: 0,
                    name_len: 3,
                    kind: KIND_DIR,
                    size: 0,
                    mtime: 0,
                    child: 1,
                },
                crate::walk::RawEnt {
                    name_off: 3,
                    name_len: 9,
                    kind: KIND_DIR,
                    size: 0,
                    mtime: 0,
                    child: 2,
                },
            ],
        };
        let index = Index::build(vec![root, a, b], 0, 42, &[]);
        let name = index.ent_name()[3] as usize;
        let off = index.name_ents_off();
        assert_eq!(
            &index.name_ents()[off[name] as usize..off[name + 1] as usize],
            &[4, 3]
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");
        index.save(&path).unwrap();
        assert_eq!(Index::load(&path).unwrap().n, 5);
    }

    #[test]
    fn malformed_saved_dimensions_are_rejected_without_panics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");
        fixture().save(&path).unwrap();
        let valid = std::fs::read(&path).unwrap();
        for (field, value) in [
            (0, u64::MAX),
            (1, u64::MAX),
            (2, u64::MAX),
            (3, u64::MAX),
            (5, u64::MAX),
            (0, 0),
        ] {
            let mut bytes = valid.clone();
            bytes[8 + field * 8..16 + field * 8].copy_from_slice(&value.to_le_bytes());
            std::fs::write(&path, bytes).unwrap();
            assert!(Index::load(&path).is_none(), "field {field}");
        }
        for length in [0, 55, HDR, valid.len() - 1] {
            std::fs::write(&path, &valid[..length]).unwrap();
            assert!(Index::load(&path).is_none());
        }
    }

    #[test]
    fn broken_mapped_references_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");
        let index = fixture();
        index.save(&path).unwrap();
        let valid = std::fs::read(&path).unwrap();
        for section in [
            Sec::NameOff,
            Sec::EntName,
            Sec::Parent,
            Sec::DirEntry,
            Sec::DirParent,
            Sec::NameEnts,
        ] {
            let mut bytes = valid.clone();
            let at = index.off[section as usize];
            bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            std::fs::write(&path, bytes).unwrap();
            assert!(Index::load(&path).is_none());
        }
    }

    #[test]
    fn checkpoint_replacement_preserves_old_reader_and_matching_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.bin");
        let mut index = fixture();
        index.save_with_state(&path, Some(b"cursor-seven")).unwrap();
        let old = Index::load(&path).unwrap();
        index.event_id = 8;
        index.save_with_state(&path, Some(b"cursor-eight")).unwrap();
        let new = Index::load(&path).unwrap();
        assert_eq!(
            (old.event_id, old.saved_state()),
            (7, Some(b"cursor-seven".as_slice()))
        );
        assert_eq!(
            (new.event_id, new.saved_state()),
            (8, Some(b"cursor-eight".as_slice()))
        );
        // An unfinished temporary write cannot replace the last complete file.
        std::fs::write(path.with_extension("tmp"), b"interrupted").unwrap();
        assert_eq!(Index::load(&path).unwrap().event_id, 8);
    }

    /// The folder weights are process-wide; tests that read or set them take turns.
    static WEIGHTS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A tree from `/`-separated paths; folders are listed as needed.
    fn tree(paths: &[&str]) -> Vec<Listing> {
        let mut all = vec![Listing {
            id: 0,
            names: vec![],
            ents: vec![],
        }];
        let mut dirs: HashMap<String, u32> = HashMap::new();
        for path in paths {
            let mut parent = 0u32;
            let mut sofar = String::new();
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            for (i, part) in parts.iter().enumerate() {
                sofar.push('/');
                sofar.push_str(part);
                let file = i + 1 == parts.len();
                if !file && let Some(&id) = dirs.get(&sofar) {
                    parent = id;
                    continue;
                }
                let id = all.len() as u32;
                let l = &mut all[parent as usize];
                l.ents.push(crate::walk::RawEnt {
                    name_off: l.names.len() as u32,
                    name_len: part.len() as u16,
                    kind: if file { 0 } else { KIND_DIR },
                    size: 1,
                    mtime: 42,
                    child: if file { crate::walk::NONE } else { id },
                });
                l.names.extend_from_slice(part.as_bytes());
                if !file {
                    all.push(Listing {
                        id,
                        names: vec![],
                        ents: vec![],
                    });
                    dirs.insert(sofar.clone(), id);
                    parent = id;
                }
            }
        }
        all
    }

    fn prior_of(index: &Index, path: &str) -> i8 {
        let e = index.lookup(path.as_bytes()).unwrap();
        index.dir_prior()[index.dir_of(e).unwrap() as usize]
    }

    #[test]
    fn windows_weights_apply_by_drive_level_case_and_home() {
        let _weights = WEIGHTS_LOCK.lock().unwrap();
        let index = Index::build(
            tree(&[
                "/C:/Windows/System32/a.dll",
                "/C:/Users/me/Projects/Windows/b.txt",
                "/C:/Users/me/DOWNLOADS/c.pdf",
                "/C:/Users/me/AppData/Local/Temp/d.tmp",
                "/C:/Users/other/e.txt",
            ]),
            0,
            42,
            b"/C:/Users/ME",
        );
        // A drive-level rule: C:\Windows sinks, a Windows folder elsewhere does not.
        assert_eq!(prior_of(&index, "/C:/Windows"), -45);
        let home = prior_of(&index, "/C:/Users/me");
        assert_eq!(home, 15, "the profile is matched without regard to case");
        assert_eq!(prior_of(&index, "/C:/Users/me/Projects/Windows"), home);
        // Case-insensitive names, adding up along the path.
        assert_eq!(prior_of(&index, "/C:/Users/me/DOWNLOADS"), home + 16);
        assert_eq!(
            prior_of(&index, "/C:/Users/me/AppData/Local/Temp"),
            home - 25 - 20
        );
        assert_eq!(prior_of(&index, "/C:/Users/other"), 0);
    }

    #[test]
    fn relisted_index_rebuilds_the_same_tree_and_takes_new_weights() {
        let _weights = WEIGHTS_LOCK.lock().unwrap();
        let paths = [
            "/C:/Users/me/Documents/x.txt",
            "/C:/Users/me/AppData/y.txt",
            "/D:/z.bin",
        ];
        let index = Index::build(tree(&paths), 3, 42, b"/C:/Users/me");
        let rebuilt = Index::build(index.relisted(), 3, 42, b"/C:/Users/me");
        assert_eq!(rebuilt.n, index.n);
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..index.n {
            index.path(i, &mut a);
            rebuilt.path(i, &mut b);
            assert_eq!(a, b);
            assert_eq!(index.kind()[i], rebuilt.kind()[i]);
            assert_eq!(index.size_of(i), rebuilt.size_of(i));
            assert_eq!(index.mtime()[i], rebuilt.mtime()[i]);
        }
        assert!(rebuilt.valid_structure());
        set_weights(Some(vec![FolderWeight {
            name: "documents".into(),
            weight: 40,
            top: false,
        }]));
        let reweighted = Index::build(index.relisted(), 3, 42, b"/C:/Users/me");
        set_weights(None);
        assert_eq!(prior_of(&reweighted, "/C:/Users/me/Documents"), 15 + 40);
        assert_eq!(prior_of(&reweighted, "/C:/Users/me/AppData"), 15);
    }
}
