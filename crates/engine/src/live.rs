//! The index as it is right now: the immutable base, a bitset of base
//! entries that are gone, and a small overlay of entries added since.
//!
//! Every FSEvents directory event is handled the same way: list that one
//! directory and diff it against what we have. The diff is idempotent, so
//! replaying history, duplicate events, and events that race a compaction
//! are all harmless.

use crate::index::{Index, enc_size};
use crate::walk::{self, FLAG_MOUNT, KIND_DIR, Listing, NONE, RawEnt};
use std::collections::{BTreeMap, HashMap};
mod children;
mod largest;
mod prior_cache;
pub mod storage;
use prior_cache::PriorCache;

#[derive(Clone, Copy)]
pub struct OEnt {
    pub kind: u8,
    pub size: u64,
    pub mtime: u32,
    /// `index::name_mask` of the entry's name, so a search rejects most of
    /// the overlay with one AND.
    pub mask: u64,
    /// Location prior of the nearest folder the base knows (set on insert).
    pub prior: i8,
    /// Its slot in `Live::flat` (set on insert).
    slot: u32,
}

impl OEnt {
    /// `path` may be the whole path or just the name.
    pub fn new(path: &[u8], kind: u8, size: u64, mtime: u32) -> OEnt {
        let name = &path[path.iter().rposition(|&b| b == b'/').map_or(0, |p| p + 1)..];
        OEnt {
            kind,
            size,
            mtime,
            mask: crate::index::name_mask(name),
            prior: 0,
            slot: 0,
        }
    }
}

/// The overlay laid out for searches: every entry's name mask in one array
/// to scan (walking the map cost ~7 ns an entry, 0.35 ms a search at 50k
/// entries), its path and value in the same slot. A removed entry's slot
/// is reused; until then its mask is 0, which no name has.
#[derive(Clone, Default)]
pub struct Flat {
    pub masks: Vec<u64>,
    pub items: Vec<(Vec<u8>, OEnt)>,
    free: Vec<u32>,
}

impl Flat {
    fn set(&mut self, path: &[u8], e: OEnt) {
        let s = e.slot as usize;
        if s == self.masks.len() {
            self.masks.push(0);
            self.items.push((Vec::new(), e));
        }
        self.masks[s] = e.mask;
        if self.items[s].0 != path {
            self.items[s].0 = path.to_vec();
        }
        self.items[s].1 = e;
    }

    fn clear(&mut self, e: OEnt) {
        self.masks[e.slot as usize] = 0;
        self.items[e.slot as usize].0 = Vec::new();
        self.free.push(e.slot);
    }
}

pub struct Live {
    pub base: std::sync::Arc<Index>,
    dead: Vec<u64>,
    pub dead_count: usize,
    /// Updated directory attributes without replacing its contiguous base subtree.
    dir_metadata: HashMap<u32, (u8, u32)>,
    pub over: BTreeMap<Vec<u8>, OEnt>,
    /// `over` laid out for searches.
    pub flat: Flat,
    /// Last FSEvents id fully applied.
    pub event_id: u64,
    /// The last name search's scored names, reused while you type.
    pub names_cache: crate::query::NameCache,
    /// Wall-clock second up to which every change is known applied.
    pub synced_at: u32,
    /// Overlay folder -> prior of its nearest base folder.
    priors: PriorCache,
}

/// What `Live::fetch` read from disk for one folder update.
pub struct Fetched {
    path: Vec<u8>,
    recursive: bool,
    blocked: bool,
    attrs: Option<OEnt>,
    listing: Option<Listing>,
    scans: HashMap<Vec<u8>, Vec<Listing>>,
}

pub enum Applied {
    Done,
    /// The whole disk needs rescanning (history lost at the root).
    Rebuild,
}

impl Live {
    pub fn new(base: Index) -> Live {
        base.prefault();
        Self::new_without_prefault(base)
    }

    /// Construct a live index without blocking on synchronous mmap prefaulting.
    /// Callers can publish the index immediately for cold startup and run
    /// `base.prefault()` asynchronously on a background thread.
    pub fn new_without_prefault(base: Index) -> Live {
        let words = base.n.div_ceil(64);
        let event_id = base.event_id;
        let synced_at = base.synced_at;
        Live {
            base: std::sync::Arc::new(base),
            dead: vec![0; words],
            dead_count: 0,
            dir_metadata: HashMap::new(),
            over: BTreeMap::new(),
            flat: Flat::default(),
            event_id,
            names_cache: Default::default(),
            synced_at,
            priors: PriorCache::default(),
        }
    }

    /// Fork only mutable overlay state; the immutable mmap is shared. A large
    /// reconciliation can then finish without holding up foreground readers.
    pub(crate) fn fork_for_update(&self) -> Self {
        Self {
            base: self.base.clone(),
            dead: self.dead.clone(),
            dead_count: self.dead_count,
            dir_metadata: self.dir_metadata.clone(),
            over: self.over.clone(),
            flat: self.flat.clone(),
            event_id: self.event_id,
            names_cache: Default::default(),
            synced_at: self.synced_at,
            priors: Default::default(),
        }
    }

    /// Whether `apply(f)` would be a complete no-op. Checked under the read
    /// lock so unchanged folders during startup/USN relists skip overlay
    /// cloning (`fork_for_update`) and write-lock acquisition entirely.
    pub(crate) fn is_unchanged(&self, f: &Fetched) -> bool {
        if f.blocked {
            return true;
        }
        if f.recursive || !f.scans.is_empty() {
            return false;
        }
        let Some(listing) = &f.listing else {
            return f.attrs.is_some();
        };
        if let Some(attrs) = f.attrs {
            if let Some(entry) = self.base_alive(&f.path) {
                if self.base.kind()[entry as usize] & 3 == KIND_DIR {
                    let (cur_kind, _, cur_mtime) = self.attributes(entry as usize);
                    if (cur_kind, cur_mtime) != (attrs.kind, attrs.mtime) {
                        return false;
                    }
                }
            } else if let Some(old) = self.over.get(&f.path)
                && (old.kind, old.size, old.mtime) != (attrs.kind, attrs.size, attrs.mtime)
            {
                return false;
            }
        }
        // Fast zero-allocation path: directory lives in base with no overlay
        // entries anywhere below it (true for almost every folder on startup).
        let (lo, hi) = subtree_bounds(&f.path);
        if self.over.range(lo..hi).next().is_none()
            && let Some(d) = self.base_alive(&f.path).and_then(|e| self.base.dir_of(e))
        {
            let range = self.base.children(d);
            let alive_count = range.clone().filter(|&c| !self.is_dead(c as u32)).count();
            if alive_count != listing.ents.len() {
                return false;
            }
            for r in &listing.ents {
                let name = &listing.names[r.name_off as usize..][..r.name_len as usize];
                let (mut lo_i, mut hi_i) = (range.start, range.end);
                while lo_i < hi_i {
                    let mid = (lo_i + hi_i) / 2;
                    if crate::paths::cmp_ci(self.base.name(mid), name).is_lt() {
                        lo_i = mid + 1;
                    } else {
                        hi_i = mid;
                    }
                }
                let mut matched = None;
                let mut i = lo_i;
                while i < range.end && crate::paths::cmp_ci(self.base.name(i), name).is_eq() {
                    if !self.is_dead(i as u32) && self.base.name(i) == name {
                        matched = Some(i);
                        break;
                    }
                    i += 1;
                }
                let Some(c) = matched else {
                    return false;
                };
                let was_kind = self.base.kind()[c];
                if was_kind & 3 != r.kind & 3 {
                    return false;
                }
                if r.kind & 3 == KIND_DIR {
                    let (cur_kind, _, cur_mtime) = self.attributes(c);
                    if (cur_kind, cur_mtime) != (r.kind, r.mtime) {
                        return false;
                    }
                } else if was_kind != r.kind
                    || self.base.size_raw()[c] != enc_size(r.size)
                    || self.base.mtime()[c] != r.mtime
                {
                    return false;
                }
            }
            return true;
        }
        // When overlay entries exist under `f.path`, still avoid cloning the
        // entire overlay (`fork_for_update`) for large unchanged directories.
        if listing.ents.len() <= 512 {
            return false;
        }
        let mut cur = self.current_children(&f.path);
        if cur.len() != listing.ents.len() {
            return false;
        }
        for r in &listing.ents {
            let name = &listing.names[r.name_off as usize..][..r.name_len as usize];
            match cur.remove(name) {
                None => return false,
                Some(Some(c)) => {
                    let c = c as usize;
                    let was_kind = self.base.kind()[c];
                    if was_kind & 3 != r.kind & 3 {
                        return false;
                    }
                    if r.kind & 3 == KIND_DIR {
                        let (cur_kind, _, cur_mtime) = self.attributes(c);
                        if (cur_kind, cur_mtime) != (r.kind, r.mtime) {
                            return false;
                        }
                    } else if was_kind != r.kind
                        || self.base.size_raw()[c] != enc_size(r.size)
                        || self.base.mtime()[c] != r.mtime
                    {
                        return false;
                    }
                }
                Some(None) => {
                    let child = join(&f.path, name);
                    let Some(old) = self.over.get(&child) else {
                        return false;
                    };
                    if (old.kind, old.size, old.mtime) != (r.kind, r.size, r.mtime) {
                        return false;
                    }
                }
            }
        }
        cur.is_empty()
    }

    pub(crate) fn bulk_update(&self, fetched: &Fetched) -> bool {
        let candidate = fetched.recursive
            || !fetched.scans.is_empty()
            || fetched.listing.as_ref().is_some_and(|l| l.ents.len() > 512)
            || self
                .base_alive(&fetched.path)
                .and_then(|e| self.base.dir_of(e))
                .is_some_and(|d| {
                    self.base.dir_end()[d as usize] - self.base.dir_entry()[d as usize] > 512
                })
            || {
                let (lo, hi) = subtree_bounds(&fetched.path);
                self.over.range(lo..hi).take(513).count() > 512
            };
        if !candidate || fetched.blocked {
            return false;
        }
        if fetched.recursive || !fetched.scans.is_empty() {
            return true;
        }
        let Some(listing) = &fetched.listing else {
            return fetched.attrs.is_none();
        };
        if listing.ents.len() > 512 {
            return true;
        }
        // A large descendant subtree does not make an unchanged parent diff
        // large. Only fork the overlay for many direct changes, or when a
        // removed/retyped directory can actually remove a large subtree.
        let children = self.current_children(&fetched.path);
        if children.len() > 512 {
            return true;
        }
        let kept_dirs: std::collections::HashSet<&[u8]> = listing
            .ents
            .iter()
            .filter(|e| e.kind & 3 == KIND_DIR)
            .map(|e| &listing.names[e.name_off as usize..][..e.name_len as usize])
            .collect();
        for (name, entry) in children {
            if kept_dirs.contains(name.as_slice()) {
                continue;
            }
            if let Some(entry) = entry {
                if let Some(d) = self.base.dir_of(entry)
                    && self.base.dir_end()[d as usize] - entry > 512
                {
                    return true;
                }
            } else {
                let child = join(&fetched.path, &name);
                if self
                    .over
                    .get(&child)
                    .is_some_and(|e| e.kind & 3 == KIND_DIR)
                {
                    let (lo, hi) = subtree_bounds(&child);
                    if self.over.range(lo..hi).take(513).count() > 512 {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Put an entry in the overlay, stamping the prior it ranks with.
    fn put(&mut self, path: Vec<u8>, mut e: OEnt) {
        let cut = path.iter().rposition(|&b| b == b'/').unwrap_or(0);
        e.prior = match self.priors.get(&path[..cut]) {
            Some(p) => p,
            None => {
                let mut up = &path[..cut];
                let mut prior = 0;
                while !up.is_empty() {
                    if let Some(d) = self.base.lookup(up).and_then(|e| self.base.dir_of(e)) {
                        prior = self.base.dir_prior()[d as usize];
                        break;
                    }
                    up = &up[..up.iter().rposition(|&b| b == b'/').unwrap_or(0)];
                }
                self.priors.insert(path[..cut].to_vec(), prior);
                prior
            }
        };
        e.slot = match self.over.get(&path) {
            Some(old) => old.slot,
            None => self.flat.free.pop().unwrap_or(self.flat.masks.len() as u32),
        };
        self.flat.set(&path, e);
        self.over.insert(path, e);
    }

    #[inline]
    pub fn is_dead(&self, i: u32) -> bool {
        self.dead[i as usize >> 6] & (1 << (i & 63)) != 0
    }

    pub fn attributes(&self, i: usize) -> (u8, u64, u32) {
        let (kind, mtime) = self
            .dir_metadata
            .get(&(i as u32))
            .copied()
            .unwrap_or((self.base.kind()[i], self.base.mtime()[i]));
        (kind, self.base.size_of(i), mtime)
    }
    pub fn has_dir_metadata(&self) -> bool {
        !self.dir_metadata.is_empty()
    }
    fn directory_attributes(&mut self, i: u32, kind: u8, mtime: u32) {
        if (kind, mtime) == (self.base.kind()[i as usize], self.base.mtime()[i as usize]) {
            self.dir_metadata.remove(&i);
        } else {
            self.dir_metadata.insert(i, (kind, mtime));
        }
    }

    fn kill(&mut self, i: u32) {
        let w = &mut self.dead[i as usize >> 6];
        if *w & (1 << (i & 63)) == 0 {
            *w |= 1 << (i & 63);
            self.dead_count += 1;
        }
    }

    fn kill_subtree(&mut self, e: u32) {
        self.kill(e);
        if let Some(d) = self.base.dir_of(e) {
            let (a, b) = (
                self.base.dir_start()[d as usize],
                self.base.dir_end()[d as usize],
            );
            for i in a..b {
                self.kill(i);
            }
        }
    }

    fn drop_over_subtree(&mut self, path: &[u8]) {
        if let Some(o) = self.over.remove(path) {
            self.flat.clear(o);
        }
        let (lo, hi) = subtree_bounds(path);
        let keys: Vec<Vec<u8>> = self.over.range(lo..hi).map(|(k, _)| k.clone()).collect();
        for k in keys {
            if let Some(o) = self.over.remove(&k) {
                self.flat.clear(o);
            }
        }
    }

    /// Alive base entry for a path, if the base has one.
    fn base_alive(&self, path: &[u8]) -> Option<u32> {
        self.base.lookup(path).filter(|&e| !self.is_dead(e))
    }

    fn remove_path(&mut self, path: &[u8]) {
        if let Some(e) = self.base_alive(path) {
            self.kill_subtree(e);
        }
        self.drop_over_subtree(path);
    }

    /// Bring one directory (or, with `recursive`, its whole subtree) in line
    /// with the disk.
    pub fn apply_dir(&mut self, path: &[u8], recursive: bool) -> Applied {
        let f = self.fetch(path, recursive);
        self.apply(f)
    }

    /// The disk half of `apply_dir`: list the folder (or stat it) and scan
    /// any folder that will be new to the index. Needs only `&self`, so the
    /// caller does this under a read lock and searches keep answering.
    pub fn fetch(&self, path: &[u8], recursive: bool) -> Fetched {
        let p = normalize(path);
        let mut f = Fetched {
            path: p,
            recursive,
            blocked: false,
            attrs: None,
            listing: None,
            scans: HashMap::new(),
        };
        // Not even an lstat inside folders we may not touch.
        if walk::blocked(&f.path) {
            f.blocked = true;
            return f;
        }
        if recursive {
            if f.path != b"/" {
                f.attrs = lstat(&f.path);
                if f.attrs
                    .is_some_and(|a| a.kind & 3 == KIND_DIR && a.kind & FLAG_MOUNT == 0)
                {
                    f.scans.insert(f.path.clone(), walk::scan(&f.path, 4));
                }
            }
            return f;
        }
        let Some(listing) = walk::list_one(&f.path) else {
            f.attrs = lstat(&f.path);
            return f;
        };
        f.attrs = lstat(&f.path);
        // Children that will be added as folders get their subtree scanned now.
        let cur = self.current_children(&f.path);
        for r in &listing.ents {
            if r.kind & 3 != KIND_DIR || r.kind & FLAG_MOUNT != 0 {
                continue;
            }
            let name = &listing.names[r.name_off as usize..][..r.name_len as usize];
            let was_dir = match cur.get(name) {
                Some(Some(c)) => self.base.kind()[*c as usize] & 3 == KIND_DIR,
                Some(None) => self
                    .over
                    .get(&join(&f.path, name))
                    .is_some_and(|o| o.kind & 3 == KIND_DIR),
                None => false,
            };
            if !was_dir {
                let child = join(&f.path, name);
                let ls = walk::scan(&child, 4);
                f.scans.insert(child, ls);
            }
        }
        f.listing = Some(listing);
        f
    }

    /// Children the index holds for `p`: name -> base entry, or None for an
    /// overlay entry.
    fn current_children(&self, p: &[u8]) -> HashMap<Vec<u8>, Option<u32>> {
        let mut cur: HashMap<Vec<u8>, Option<u32>> = HashMap::new();
        if let Some(d) = self.base_alive(p).and_then(|e| self.base.dir_of(e)) {
            for c in self.base.children(d) {
                if !self.is_dead(c as u32) {
                    cur.insert(self.base.name(c).to_vec(), Some(c as u32));
                }
            }
        }
        let (lo, hi) = subtree_bounds(p);
        let plen = lo.len();
        for k in self.over.range(lo..hi).map(|(k, _)| k) {
            if !k[plen..].contains(&b'/') {
                cur.insert(k[plen..].to_vec(), None);
            }
        }
        cur
    }

    /// The memory half of `apply_dir`: diff what `fetch` read into the index.
    pub fn apply(&mut self, mut f: Fetched) -> Applied {
        if f.blocked {
            return Applied::Done;
        }
        let p = std::mem::take(&mut f.path);
        if f.recursive {
            if p == b"/" {
                return Applied::Rebuild;
            }
            self.remove_path(&p);
            if let Some(attrs) = f.attrs {
                let scan = f.scans.remove(&p);
                self.add_new(p, attrs, scan);
            }
            return Applied::Done;
        }
        let Some(listing) = f.listing else {
            if f.attrs.is_none() {
                self.remove_path(&p);
            }
            return Applied::Done;
        };
        if let Some(attrs) = f.attrs {
            if let Some(entry) = self.base_alive(&p) {
                if self.base.kind()[entry as usize] & 3 == KIND_DIR {
                    self.directory_attributes(entry, attrs.kind, attrs.mtime);
                }
            } else if self.over.contains_key(&p) {
                self.put(p.clone(), attrs);
            }
        }
        let mut cur = self.current_children(&p);
        for r in &listing.ents {
            let name = &listing.names[r.name_off as usize..][..r.name_len as usize];
            let child = join(&p, name);
            let now = OEnt::new(name, r.kind, r.size, r.mtime);
            match cur.remove(name) {
                None => {
                    let scan = f.scans.remove(&child);
                    self.add_new(child, now, scan)
                }
                Some(Some(c)) => {
                    let c = c as usize;
                    let was_kind = self.base.kind()[c];
                    if was_kind & 3 != now.kind & 3 {
                        self.kill_subtree(c as u32);
                        let scan = f.scans.remove(&child);
                        self.add_new(child, now, scan);
                    } else if now.kind & 3 == KIND_DIR {
                        self.directory_attributes(c as u32, now.kind, now.mtime);
                    } else if self.base.kind()[c] != now.kind
                        || self.base.size_raw()[c] != enc_size(now.size)
                        || self.base.mtime()[c] != now.mtime
                    {
                        self.kill(c as u32);
                        self.put(child, now);
                    }
                }
                Some(None) => {
                    let old = self.over[&child];
                    if old.kind & 3 != now.kind & 3 {
                        self.drop_over_subtree(&child);
                        let scan = f.scans.remove(&child);
                        self.add_new(child, now, scan);
                    } else if (old.kind, old.size, old.mtime) != (now.kind, now.size, now.mtime) {
                        self.put(child, now);
                    }
                }
            }
        }
        for (name, c) in cur {
            let child = join(&p, &name);
            match c {
                Some(c) => self.kill_subtree(c),
                None => self.drop_over_subtree(&child),
            }
        }
        Applied::Done
    }

    /// Add an entry and, if it is a directory, its subtree (`scan`, read
    /// ahead by `fetch`; scanned here if missing).
    fn add_new(&mut self, path: Vec<u8>, e: OEnt, scan: Option<Vec<Listing>>) {
        let is_dir = e.kind & 3 == KIND_DIR && e.kind & FLAG_MOUNT == 0;
        self.put(path.clone(), e);
        if !is_dir {
            return;
        }
        let ls = scan.unwrap_or_else(|| walk::scan(&path, 4));
        for_each_path(&ls, &path, |p, r| {
            let e = OEnt::new(&p, r.kind, r.size, r.mtime);
            self.put(p, e);
        });
    }

    /// Folders whose listing may have changed since `since` (a wall-clock
    /// second): adding, removing or renaming an entry bumps its folder's
    /// mtime. One lstat per folder, in parallel, under a read lock;
    /// relisting the few that changed is `apply_dir`'s job. This is how lost
    /// FSEvents history is recovered without crawling the whole disk.
    pub fn changed_dirs(&self, since: u32) -> Vec<Vec<u8>> {
        use rayon::prelude::*;
        let idx = &self.base;
        let de = idx.dir_entry();
        let check = |p: &[u8]| !walk::blocked(p) && lstat(p).is_some_and(|o| o.mtime >= since);
        let pool = stat_pool();
        let mut out: Vec<Vec<u8>> = pool.install(|| {
            (1..idx.d)
                .into_par_iter()
                .with_min_len(1024)
                .filter(|&k| !self.is_dead(de[k]))
                .map_init(Vec::new, |buf, k| {
                    idx.path(de[k] as usize, buf);
                    check(buf).then(|| buf.clone())
                })
                .flatten()
                .collect()
        });
        out.extend(
            self.over
                .iter()
                .filter(|(p, o)| o.kind & 3 == KIND_DIR && o.kind & FLAG_MOUNT == 0 && check(p))
                .map(|(p, _)| p.clone()),
        );
        if lstat(b"/").is_some_and(|o| o.mtime >= since) {
            out.push(b"/".to_vec());
        }
        out.sort();
        out
    }

    /// Everything alive, as listings for Index::build.
    pub fn to_listings(&self) -> Vec<Listing> {
        let mut by_parent: HashMap<&[u8], Vec<(&[u8], OEnt)>> = HashMap::new();
        for (k, v) in &self.over {
            let cut = k.iter().rposition(|&b| b == b'/').unwrap_or(0);
            let parent: &[u8] = if cut == 0 { b"/" } else { &k[..cut] };
            by_parent
                .entry(parent)
                .or_default()
                .push((&k[cut + 1..], *v));
        }
        let mut out = Vec::new();
        // (base dir id if alive in base, path, listing id)
        let mut stack: Vec<(Option<u32>, Vec<u8>, u32)> = vec![(Some(0), b"/".to_vec(), 0)];
        let mut next = 1u32;
        while let Some((bd, path, id)) = stack.pop() {
            let mut l = Listing {
                id,
                names: Vec::new(),
                ents: Vec::new(),
            };
            let mut push = |l: &mut Listing,
                            name: &[u8],
                            kind: u8,
                            size: u64,
                            mtime: u32,
                            child_path: Option<Vec<u8>>,
                            bdir: Option<u32>| {
                let child = match child_path {
                    Some(cp) => {
                        let c = next;
                        next += 1;
                        stack.push((bdir, cp, c));
                        c
                    }
                    None => NONE,
                };
                l.ents.push(RawEnt {
                    name_off: l.names.len() as u32,
                    name_len: name.len() as u16,
                    kind,
                    size,
                    mtime,
                    child,
                });
                l.names.extend_from_slice(name);
            };
            if let Some(d) = bd {
                for c in self.base.children(d) {
                    if self.is_dead(c as u32) {
                        continue;
                    }
                    let name = self.base.name(c);
                    let (k, size, mtime) = self.attributes(c);
                    let sub = self.base.dir_of(c as u32);
                    let cp = sub.map(|_| join(&path, name));
                    push(&mut l, name, k, size, mtime, cp, sub);
                }
            }
            if let Some(kids) = by_parent.get(path.as_slice()) {
                for &(name, o) in kids {
                    let descend = o.kind & 3 == KIND_DIR && o.kind & FLAG_MOUNT == 0;
                    push(
                        &mut l,
                        name,
                        o.kind,
                        o.size,
                        o.mtime,
                        descend.then(|| join(&path, name)),
                        None,
                    );
                }
            }
            out.push(l);
        }
        out
    }
}

/// Threads for bulk lstat: path lookups scale further than opens do.
pub fn stat_pool() -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(12)
        .start_handler(|_| crate::no_materialize())
        .build()
        .unwrap()
}

/// Visit every entry of a scan with its full path.
pub fn for_each_path(ls: &[Listing], root: &[u8], mut f: impl FnMut(Vec<u8>, &RawEnt)) {
    let mut by_id: HashMap<u32, &Listing> = HashMap::with_capacity(ls.len());
    for l in ls {
        by_id.insert(l.id, l);
    }
    let mut stack = vec![(0u32, root.to_vec())];
    while let Some((id, path)) = stack.pop() {
        let Some(l) = by_id.get(&id) else { continue };
        for r in &l.ents {
            let p = join(
                &path,
                &l.names[r.name_off as usize..][..r.name_len as usize],
            );
            if r.child != NONE {
                stack.push((r.child, p.clone()));
            }
            f(p, r);
        }
    }
}

pub(crate) fn normalize(path: &[u8]) -> Vec<u8> {
    let mut p = path.to_vec();
    while p.len() > 1 && p.last() == Some(&b'/') {
        p.pop();
    }
    p
}

pub fn join(dir: &[u8], name: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(dir.len() + 1 + name.len());
    p.extend_from_slice(dir);
    if dir != b"/" {
        p.push(b'/');
    }
    p.extend_from_slice(name);
    p
}

/// Key range holding everything strictly under `path`.
fn subtree_bounds(path: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let lo = join(path, b"");
    let mut hi = lo.clone();
    *hi.last_mut().unwrap() += 1; // '/' + 1 == '0'
    (lo, hi)
}

pub fn lstat(path: &[u8]) -> Option<OEnt> {
    use windows_sys::Win32::Storage::FileSystem::*;
    if path == b"/" {
        return Some(OEnt::new(path, KIND_DIR | walk::FLAG_SYNTH, 0, 0));
    }
    let wide = crate::paths::extended(path);
    let mut data: WIN32_FILE_ATTRIBUTE_DATA = unsafe { std::mem::zeroed() };
    if unsafe {
        GetFileAttributesExW(
            wide.as_ptr(),
            GetFileExInfoStandard,
            &mut data as *mut _ as _,
        )
    } == 0
    {
        return None;
    }
    Some(OEnt::new(
        path,
        walk::flags_with_tag(
            data.dwFileAttributes,
            if data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                walk::reparse_tag(path).unwrap_or(0)
            } else {
                0
            },
        ),
        ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64,
        walk::timestamp(data.ftLastWriteTime),
    ))
}

#[cfg(test)]
mod bulk_tests {
    use super::*;
    #[test]
    fn unchanged_large_subtree_avoids_fork_but_deletion_and_retyping_still_fork() {
        let root = Listing {
            id: 0,
            names: b"large".to_vec(),
            ents: vec![RawEnt {
                name_off: 0,
                name_len: 5,
                kind: KIND_DIR,
                size: 0,
                mtime: 0,
                child: 1,
            }],
        };
        let mut large = Listing {
            id: 1,
            names: vec![],
            ents: vec![],
        };
        for i in 0..600 {
            let name = format!("file-{i:04}");
            large.ents.push(RawEnt {
                name_off: large.names.len() as u32,
                name_len: name.len() as u16,
                kind: walk::KIND_FILE,
                size: 1,
                mtime: 0,
                child: NONE,
            });
            large.names.extend(name.as_bytes());
        }
        let mut live = Live::new(Index::build(vec![root.clone(), large.clone()], 0, 0, &[]));
        let fetched = |listing| Fetched {
            path: b"/".to_vec(),
            recursive: false,
            blocked: false,
            attrs: Some(OEnt::new(b"/", KIND_DIR, 0, 0)),
            listing: Some(listing),
            scans: HashMap::new(),
        };
        assert!(!live.bulk_update(&fetched(root.clone())));
        let empty = Listing {
            id: 0,
            names: vec![],
            ents: vec![],
        };
        assert!(live.bulk_update(&fetched(empty.clone())));
        let mut retyped = root.clone();
        retyped.ents[0].kind = walk::KIND_FILE;
        retyped.ents[0].child = NONE;
        assert!(live.bulk_update(&fetched(retyped)));
        // Journal-reset recovery can have the whole subtree in the overlay.
        // The same unchanged-parent rule must apply there, without losing
        // protection for a later removal of that large overlay subtree.
        large.id = 0;
        live.apply(Fetched {
            path: b"/large".to_vec(),
            recursive: true,
            blocked: false,
            attrs: Some(OEnt::new(b"large", KIND_DIR, 0, 0)),
            listing: None,
            scans: [(b"/large".to_vec(), vec![large])].into(),
        });
        assert!(!live.bulk_update(&fetched(root)));
        assert!(live.bulk_update(&fetched(empty)));
    }

    #[test]
    fn unchanged_directory_skips_write_lock_and_overlay_fork_but_detects_any_change() {
        let mut listing = Listing {
            id: 0,
            names: vec![],
            ents: vec![],
        };
        for i in 0..600 {
            let name = format!("item-{i:04}.txt");
            listing.ents.push(RawEnt {
                name_off: listing.names.len() as u32,
                name_len: name.len() as u16,
                kind: walk::KIND_FILE,
                size: 100 + i as u64,
                mtime: 1_700_000_000 + i,
                child: NONE,
            });
            listing.names.extend(name.as_bytes());
        }
        let live = Live::new(Index::build(vec![listing.clone()], 0, 0, &[]));
        let mk = |l: Listing| Fetched {
            path: b"/".to_vec(),
            recursive: false,
            blocked: false,
            attrs: Some(OEnt::new(b"/", KIND_DIR, 0, 0)),
            listing: Some(l),
            scans: HashMap::new(),
        };
        assert!(live.is_unchanged(&mk(listing.clone())));
        // Any single file mtime change invalidates unchanged.
        let mut changed_mtime = listing.clone();
        changed_mtime.ents[10].mtime += 1;
        assert!(!live.is_unchanged(&mk(changed_mtime)));
        // Any single file size change invalidates unchanged.
        let mut changed_size = listing.clone();
        changed_size.ents[10].size += 1;
        assert!(!live.is_unchanged(&mk(changed_size)));
        // A removed entry invalidates unchanged.
        let mut removed = listing.clone();
        removed.ents.pop();
        assert!(!live.is_unchanged(&mk(removed)));
    }
}
