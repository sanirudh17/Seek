//! In-process Windows driver. Searcher and live overlay are vendored portable code.
use crate::{
    index::Index,
    live::Live,
    query::{Query, Searcher},
    walk::{self, FLAG_SYNTH, KIND_DIR, Listing, NONE, RawEnt},
    watch::{Change, Watch},
};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, RwLock, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
mod changes;
mod helper_sync;
mod startup;
#[derive(Clone, Copy, Debug, Default)]
pub enum SourceMode {
    #[default]
    Auto,
    Walker,
    Helper,
}

#[derive(Clone)]
pub struct Options {
    pub dir: PathBuf,
    pub roots: Vec<PathBuf>,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct Found {
    pub path: PathBuf,
    pub kind: u8,
    pub size: u64,
    pub mtime: u32,
    pub score: i32,
}
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Status {
    pub ready: bool,
    pub catching_up: bool,
    pub entries: usize,
    pub dirs: usize,
    pub index_bytes: usize,
    pub skipped: usize,
    pub catch_up_ms: f64,
    pub error: Option<String>,
    pub source: String,
    pub helper_note: Option<String>,
    /// Per-session evidence: distinguish replay from a hidden full rescan.
    pub journal_batches: usize,
    pub journal_directories: usize,
    pub journal_resets: usize,
    pub journal_reconciliations: usize,
    pub ntfs_fallbacks: usize,
    pub scan_profiles: Vec<crate::ntfs::ScanProfile>,
    pub progress: startup::Progress,
}
type Notify = Arc<dyn Fn() + Send + Sync>;
struct Shared {
    closing: std::sync::atomic::AtomicBool,
    roots: Vec<Vec<u8>>,
    live: RwLock<Option<Live>>,
    status: Mutex<Status>,
    ready: Condvar,
    notify: Mutex<Option<Notify>>,
    opened: RwLock<HashMap<Vec<u8>, u32>>,
    journal: Mutex<Option<helper_sync::SavedState>>,
    helper_cancel: Mutex<Option<crate::kernel::Cancel>>,
}
struct Control {
    tx: mpsc::Sender<Change>,
    thread: Mutex<Option<JoinHandle<()>>>,
    shared: Arc<Shared>,
}
impl Drop for Control {
    fn drop(&mut self) {
        self.shared
            .closing
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(cancel) = self.shared.helper_cancel.lock().unwrap().as_ref() {
            cancel.cancel();
        }
        let _ = self.tx.send(Change::Stop);
        if let Some(thread) = self.thread.lock().unwrap().take() {
            let _ = thread.join();
        }
    }
}
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
    control: Arc<Control>,
}

impl Shared {
    fn install(&self, index: Index) {
        self.install_live(Live::new(index));
    }
    fn install_fast(&self, index: Index) -> Arc<Index> {
        let live = Live::new_without_prefault(index);
        let base = live.base.clone();
        self.install_live(live);
        base
    }
    fn install_live(&self, next: Live) {
        let previous = self.live.write().unwrap().replace(next);
        // Releasing a large mmap/overlay can be slow on Windows. Readers can
        // use the new snapshot while the old allocation is destroyed.
        drop(previous);
    }
    fn announce(&self) {
        self.ready.notify_all();
        if let Some(notify) = self.notify.lock().unwrap().clone() {
            notify();
        }
    }
    fn update_status(&self) {
        let live = self.live.read().unwrap();
        let mut status = self.status.lock().unwrap();
        if let Some(live) = live.as_ref() {
            status.ready = true;
            status.entries = live.base.n - live.dead_count + live.over.len();
            status.dirs = live.base.d;
            status.index_bytes = live.base.bytes();
        }
        status.skipped = walk::DENIED
            .lock()
            .unwrap()
            .keys()
            .filter(|path| {
                self.roots.iter().any(|root| {
                    path.len() >= root.len()
                        && crate::paths::cmp_ci(&path[..root.len()], root).is_eq()
                        && (path.len() == root.len() || path.get(root.len()) == Some(&b'/'))
                })
            })
            .count();
    }
}

impl Engine {
    pub fn start(options: Options) -> Result<Self, String> {
        Self::start_with_source(options, SourceMode::Auto)
    }
    pub fn start_with_source(options: Options, source: SourceMode) -> Result<Self, String> {
        if options.roots.is_empty() {
            return Err("At least one indexed root is required".into());
        }
        let shared = Arc::new(Shared {
            closing: std::sync::atomic::AtomicBool::new(false),
            roots: options
                .roots
                .iter()
                .map(|p| crate::paths::internal(p))
                .collect(),
            live: RwLock::new(None),
            status: Mutex::new(Status {
                catching_up: true,
                source: "walker".into(),
                ..Default::default()
            }),
            ready: Condvar::new(),
            notify: Mutex::new(None),
            opened: RwLock::new(HashMap::new()),
            journal: Mutex::new(None),
            helper_cancel: Mutex::new(None),
        });
        let (tx, rx) = mpsc::channel();
        let thread_shared = shared.clone();
        let watch_tx = tx.clone();
        let thread = thread::Builder::new()
            .name("seek-index".into())
            .spawn(move || {
                if let Err(error) = run(&thread_shared, &options, source, watch_tx, rx) {
                    thread_shared.status.lock().unwrap().error = Some(error);
                    thread_shared.announce();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            shared: shared.clone(),
            control: Arc::new(Control {
                tx,
                thread: Mutex::new(Some(thread)),
                shared,
            }),
        })
    }
    pub fn set_notifier(&self, notify: impl Fn() + Send + Sync + 'static) {
        *self.shared.notify.lock().unwrap() = Some(Arc::new(notify));
        self.shared.announce();
    }
    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }
    pub fn wait_ready(&self, timeout: Duration) -> Result<Status, String> {
        let status = self.shared.status.lock().unwrap();
        let (status, timed) = self
            .shared
            .ready
            .wait_timeout_while(status, timeout, |s| s.catching_up && s.error.is_none())
            .unwrap();
        if let Some(error) = &status.error {
            return Err(error.clone());
        }
        if timed.timed_out() || !status.ready {
            return Err("Index/catch-up timed out".into());
        }
        Ok(status.clone())
    }
    /// Original engine's Searcher invocation and materialization, adapted to WTF-8 paths.
    pub fn search(&self, q: &Query) -> Result<Vec<Found>, String> {
        let guard = self.shared.live.read().unwrap();
        let live = guard.as_ref().ok_or("Building index")?;
        let opened = self.shared.opened.read().unwrap();
        Ok(search_live(live, q, &opened))
    }
    /// Release cached search name tables and scratch pools once typing has
    /// been idle for `idle`, freeing tens of MB without idle polling.
    pub fn trim_search_cache(&self, idle: Duration) {
        if let Ok(guard) = self.shared.live.read()
            && let Some(live) = guard.as_ref()
        {
            live.names_cache.trim_if_idle(idle);
        } else {
            crate::query::trim_pools();
        }
    }
    /// Complete newest-first namespace, materializing paths only for one page.
    /// Uses a parallel bounded top-k scan for ordinary page offsets so opening
    /// All locations over millions of entries avoids a full-drive allocation.
    pub fn all_locations_page(
        &self,
        q: &Query,
        offset: usize,
        count: usize,
    ) -> Result<(usize, Vec<Found>), String> {
        use rayon::prelude::*;
        if q.cancelled() {
            return Err("Cancelled".into());
        }
        let guard = self.shared.live.read().unwrap();
        let live = guard.as_ref().ok_or("Building index")?;
        let overlay: Vec<_> = live.over.iter().collect();
        let need = offset.saturating_add(count);
        let use_bounded = need <= 10_000 && live.base.n > 8_192;
        let has_dir_meta = live.has_dir_metadata();
        let has_exclusions = !q.excluded_paths.is_empty();
        let base_kind = live.base.kind();
        let base_mtime = live.base.mtime();

        type PageKey = (std::cmp::Reverse<u32>, u32);
        let (mut total, mut order): (usize, Vec<PageKey>) = if use_bounded {
            const CHUNK: usize = 65_536;
            let chunks = (live.base.n - 1).div_ceil(CHUNK);
            let parts: Result<Vec<(usize, Vec<PageKey>)>, ()> = (0..chunks)
                .into_par_iter()
                .map(|c| {
                    let lo = 1 + c * CHUNK;
                    let hi = (lo + CHUNK).min(live.base.n);
                    let mut chunk_total = 0usize;
                    let mut top: Vec<(std::cmp::Reverse<u32>, u32)> = Vec::new();
                    let mut worst: Option<(std::cmp::Reverse<u32>, u32)> = None;
                    let mut path = Vec::new();
                    let cut_at = (need * 2).max(1024);
                    for i in lo..hi {
                        if i & 4095 == 0 && q.cancelled() {
                            return Err(());
                        }
                        if live.is_dead(i as u32) {
                            continue;
                        }
                        let (kind, mtime) = if has_dir_meta {
                            let (k, _, m) = live.attributes(i);
                            (k, m)
                        } else {
                            (base_kind[i], base_mtime[i])
                        };
                        if kind & FLAG_SYNTH != 0 {
                            continue;
                        }
                        if q.hide_hidden_system
                            && kind & (walk::FLAG_HIDDEN | walk::FLAG_SYSTEM) != 0
                        {
                            continue;
                        }
                        if has_exclusions {
                            live.base.path(i, &mut path);
                            let size = live.base.size_of(i);
                            if q.match_path(&path, kind, size, mtime).is_none() {
                                continue;
                            }
                        }
                        chunk_total += 1;
                        if need > 0 {
                            let key = (std::cmp::Reverse(mtime), i as u32);
                            if worst.is_none_or(|w| key < w) {
                                top.push(key);
                                if top.len() >= cut_at {
                                    top.select_nth_unstable(need - 1);
                                    top.truncate(need);
                                    worst = Some(top[need - 1]);
                                }
                            }
                        }
                    }
                    if need > 0 && top.len() > need {
                        top.select_nth_unstable(need - 1);
                        top.truncate(need);
                    }
                    Ok((chunk_total, top))
                })
                .collect();
            let parts = parts.map_err(|()| "Cancelled".to_string())?;
            let mut sum = 0usize;
            let mut merged = Vec::with_capacity(parts.iter().map(|(_, v)| v.len()).sum());
            for (n, v) in parts {
                sum += n;
                merged.extend(v);
            }
            (sum, merged)
        } else {
            let mut order = Vec::new();
            let mut path = Vec::new();
            for i in 1..live.base.n {
                if i % 4096 == 0 && q.cancelled() {
                    return Err("Cancelled".into());
                }
                if live.is_dead(i as u32) {
                    continue;
                }
                let (kind, size, mtime) = live.attributes(i);
                if kind & FLAG_SYNTH != 0 {
                    continue;
                }
                if q.hide_hidden_system && kind & (walk::FLAG_HIDDEN | walk::FLAG_SYSTEM) != 0 {
                    continue;
                }
                if has_exclusions {
                    live.base.path(i, &mut path);
                    if q.match_path(&path, kind, size, mtime).is_none() {
                        continue;
                    }
                }
                order.push((std::cmp::Reverse(mtime), i as u32));
            }
            (order.len(), order)
        };

        for (i, (path, entry)) in overlay.iter().enumerate() {
            if q.cancelled() {
                return Err("Cancelled".into());
            }
            if entry.kind & FLAG_SYNTH == 0
                && q.match_path(path, entry.kind, entry.size, entry.mtime)
                    .is_some()
            {
                total += 1;
                if !use_bounded || need > 0 {
                    order.push((std::cmp::Reverse(entry.mtime), (live.base.n + i) as u32));
                }
            }
        }
        let start = offset.min(total);
        let end = start.saturating_add(count).min(total);
        if start == end {
            return Ok((total, vec![]));
        }
        if start > 0 {
            order.select_nth_unstable(start);
        }
        let rest = &mut order[start..];
        let take = end - start;
        if take < rest.len() {
            rest.select_nth_unstable(take);
        }
        rest[..take].sort_unstable();
        let mut path = Vec::new();
        let rows = rest[..take]
            .iter()
            .map(|(_, ordinal)| {
                let i = *ordinal as usize;
                let (kind, size, mtime) = if i < live.base.n {
                    live.base.path(i, &mut path);
                    live.attributes(i)
                } else {
                    let (p, e) = overlay[i - live.base.n];
                    path.clone_from(p);
                    (e.kind, e.size, e.mtime)
                };
                Found {
                    path: crate::paths::native(&path),
                    kind,
                    size,
                    mtime,
                    score: 0,
                }
            })
            .collect();
        Ok((total, rows))
    }
    /// Refresh a bounded set of already displayed hits from the live index.
    /// This allows recent-file views to retain their order without retaining
    /// deleted files or doing a directory walk.
    pub fn refresh_results(&self, previous: &[Found], q: &Query) -> Vec<Found> {
        let guard = self.shared.live.read().unwrap();
        let Some(live) = guard.as_ref() else {
            return vec![];
        };
        previous
            .iter()
            .filter_map(|hit| {
                let mut path = crate::paths::internal(&hit.path);
                let (kind, size, mtime) = if let Some(over) = live.over.get(&path) {
                    (over.kind, over.size, over.mtime)
                } else {
                    let entry = live.base.lookup(&path).filter(|e| !live.is_dead(*e))?;
                    live.base.path(entry as usize, &mut path);
                    live.attributes(entry as usize)
                };
                if kind & FLAG_SYNTH != 0 {
                    return None;
                }
                let score = q.match_path(&path, kind, size, mtime)?;
                Some(Found {
                    path: crate::paths::native(&path),
                    kind,
                    size,
                    mtime,
                    score,
                })
            })
            .collect()
    }
    pub fn checkpoint(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.control
            .tx
            .send(Change::Checkpoint(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }
    /// Lightweight shutdown checkpoint: skips work when nothing changed and
    /// avoids reloading/prefaulting the 200 MB mmap right before exit.
    pub fn checkpoint_for_shutdown(&self) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.control
            .tx
            .send(Change::ShutdownCheckpoint(tx))
            .map_err(|e| e.to_string())?;
        rx.recv().map_err(|e| e.to_string())?
    }
    /// Signals the engine thread to stop immediately (e.g. when a new Seek
    /// instance is launching while this one is shutting down).
    pub fn abort_shutdown(&self) {
        self.shared
            .closing
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(cancel) = self.shared.helper_cancel.lock().unwrap().as_ref() {
            cancel.cancel();
        }
        let _ = self.control.tx.send(Change::Stop);
    }
    pub fn record_open(&self, path: &Path) {
        let _ = self
            .control
            .tx
            .send(Change::Opened(crate::paths::internal(path)));
    }
    /// Explicit user-requested reconciliation; never a polling timer.
    pub fn rebuild(&self) {
        for root in &self.shared.roots {
            let _ = self.control.tx.send(Change::Rebuild(root.clone()));
        }
    }
    pub fn refresh_parent(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = self
                .control
                .tx
                .send(Change::Directories(vec![crate::paths::internal(parent)]));
        }
    }
    /// Reads `folders` again now instead of when the drive's journal gets to
    /// them, and waits for it, at most `wait`. False when it took longer.
    pub fn relist_now(&self, folders: &[PathBuf], wait: Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        let paths = folders.iter().map(|p| crate::paths::internal(p)).collect();
        self.control.tx.send(Change::Relist(paths, tx)).is_ok() && rx.recv_timeout(wait).is_ok()
    }
    /// Direct indexed children; never scans disk or truncates to query top-k.
    /// Is a directory present in the published namespace? Missing is not empty.
    pub fn has_directory(&self, folder: &Path) -> bool {
        let root = crate::paths::internal(folder);
        let guard = self.shared.live.read().unwrap();
        guard.as_ref().is_some_and(|live| {
            live.base
                .lookup(&root)
                .is_some_and(|e| !live.is_dead(e) && live.base.kind()[e as usize] & 3 == KIND_DIR)
                || live.over.get(&root).is_some_and(|e| e.kind & 3 == KIND_DIR)
        })
    }
    pub fn children(&self, folder: &Path, show_hidden: bool, excluded: &[PathBuf]) -> Vec<Found> {
        self.profiled_children(folder, show_hidden, excluded).0
    }
    /// Storage by category and by child folder for `scope`, from the index
    /// only (Phase 9.1). Bounded by `deadline` and `cancel`.
    pub fn storage(
        &self,
        scope: &Path,
        cluster: u64,
        deadline: Instant,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> crate::live::storage::Storage {
        let scope = crate::paths::internal(scope);
        self.shared.live.read().unwrap().as_ref().map_or_else(
            || crate::live::storage::Storage {
                stopped: Some("The index is still loading".into()),
                ..Default::default()
            },
            |live| live.storage(&scope, cluster, deadline, cancel),
        )
    }
    /// Zero-allocation fast byte total for a folder subtree.
    pub fn subtree_bytes(
        &self,
        scope: &Path,
        deadline: Instant,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> u64 {
        let scope = crate::paths::internal(scope);
        self.shared
            .live
            .read()
            .unwrap()
            .as_ref()
            .map_or(0, |live| live.subtree_bytes(&scope, deadline, cancel))
    }
    pub fn largest(&self, query: &Query, folders: bool) -> Vec<Found> {
        self.shared
            .live
            .read()
            .unwrap()
            .as_ref()
            .map_or_else(Vec::new, |live| live.largest(query, folders))
    }
    /// Diagnostic stages: waiting for the index lock, base children, overlay children.
    pub fn profiled_children(
        &self,
        folder: &Path,
        show_hidden: bool,
        excluded: &[PathBuf],
    ) -> (Vec<Found>, [f64; 3]) {
        let started = Instant::now();
        let guard = self.shared.live.read().unwrap();
        let locked = Instant::now();
        let Some(live) = guard.as_ref() else {
            return (vec![], [0.; 3]);
        };
        let mut root = crate::paths::internal(folder);
        while root.last() == Some(&b'/') {
            root.pop();
        }
        let filter = Query {
            hide_hidden_system: !show_hidden,
            excluded_paths: excluded
                .iter()
                .map(|p| {
                    let mut path = crate::paths::internal(p);
                    while path.last() == Some(&b'/') {
                        path.pop();
                    }
                    path
                })
                .collect(),
            ..Default::default()
        };
        let mut rows = vec![];
        let mut path = vec![];
        if let Some(entry) = live.base.lookup(&root).filter(|e| !live.is_dead(*e))
            && let Some(dir) = live.base.dir_of(entry)
        {
            for i in live.base.children(dir) {
                let (kind, size, mtime) = live.attributes(i);
                if live.is_dead(i as u32) || kind & FLAG_SYNTH != 0 || !filter.kind_ok(kind) {
                    continue;
                }
                live.base.path(i, &mut path);
                if !filter.path_allowed(&path) {
                    continue;
                }
                rows.push(Found {
                    path: crate::paths::native(&path),
                    kind,
                    size,
                    mtime,
                    score: 0,
                });
            }
        }
        let base_done = Instant::now();
        for (path, e) in live.overlay_children(&root) {
            if e.kind & FLAG_SYNTH != 0 || !filter.kind_ok(e.kind) || !filter.path_allowed(path) {
                continue;
            }
            rows.push(Found {
                path: crate::paths::native(path),
                kind: e.kind,
                size: e.size,
                mtime: e.mtime,
                score: 0,
            });
        }
        (
            rows,
            [
                (locked - started).as_secs_f64() * 1000.,
                (base_done - locked).as_secs_f64() * 1000.,
                base_done.elapsed().as_secs_f64() * 1000.,
            ],
        )
    }
    /// Complete snapshot used by verify, without applying search limits or ranking.
    pub fn snapshot(&self) -> Vec<Found> {
        let guard = self.shared.live.read().unwrap();
        let Some(live) = guard.as_ref() else {
            return Vec::new();
        };
        let mut path = Vec::new();
        let mut entries = Vec::with_capacity(live.base.n + live.over.len());
        for i in 1..live.base.n {
            if live.is_dead(i as u32) || live.base.kind()[i] & FLAG_SYNTH != 0 {
                continue;
            }
            live.base.path(i, &mut path);
            let (kind, size, mtime) = live.attributes(i);
            entries.push(Found {
                path: crate::paths::native(&path),
                kind,
                size,
                mtime,
                score: 0,
            });
        }
        for (path, e) in &live.over {
            if e.kind & FLAG_SYNTH == 0 {
                entries.push(Found {
                    path: crate::paths::native(path),
                    kind: e.kind,
                    size: e.size,
                    mtime: e.mtime,
                    score: 0,
                });
            }
        }
        entries
    }
}

fn run(
    shared: &Arc<Shared>,
    options: &Options,
    source: SourceMode,
    tx: mpsc::Sender<Change>,
    rx: mpsc::Receiver<Change>,
) -> Result<(), String> {
    std::fs::create_dir_all(&options.dir).map_err(|e| e.to_string())?;
    let root_bytes: Vec<_> = options
        .roots
        .iter()
        .map(|p| crate::paths::internal(p))
        .collect();
    let mut watchers: Vec<(Vec<u8>, Watch)> = Vec::new();
    for root in &root_bytes {
        match Watch::start(root.clone(), tx.clone()) {
            Ok(watch) => watchers.push((root.clone(), watch)),
            Err(e) => {
                walk::DENIED
                    .lock()
                    .unwrap()
                    .insert(root.clone(), e.raw_os_error().unwrap_or(0) as u32);
            }
        }
    }
    let root_file = options.dir.join("roots.json");
    let roots_match = std::fs::read(&root_file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Vec<u8>>>(&b).ok())
        .is_some_and(|saved| saved == root_bytes);
    load_ranking(&options.dir);
    let load_started = Instant::now();
    let saved = roots_match
        .then(|| Index::load(&options.dir.join("index.bin")))
        .flatten()
        .map(|index| reweighted(index, &options.dir));
    shared.status.lock().unwrap().progress.load_ms = load_started.elapsed().as_secs_f64() * 1000.;
    let started = Instant::now();
    let cached = saved.is_some();
    if let Some(index) = saved {
        *shared.journal.lock().unwrap() = index
            .saved_state()
            .and_then(|b| serde_json::from_slice::<helper_sync::SavedState>(b).ok())
            .filter(|s| s.roots == root_bytes);
        if let Some(state) = shared.journal.lock().unwrap().as_ref() {
            walk::DENIED
                .lock()
                .unwrap()
                .extend(state.skipped.iter().cloned());
        }
        let base = shared.install_fast(index);
        shared.update_status();
        shared.announce();
        let prefault_shared = Arc::clone(shared);
        let _ = thread::Builder::new()
            .name("seek-index-prefault".into())
            .spawn(move || {
                crate::qos::utility();
                base.prefault_until(&prefault_shared.closing);
            });
    }
    // Lower priority only after the cached index is published so cold startup
    // renders at full priority while background catch-up stays polite.
    crate::qos::utility();
    if let Ok(bytes) = std::fs::read(options.dir.join("opened.json"))
        && let Ok(items) = serde_json::from_slice::<Vec<(Vec<u8>, u32)>>(&bytes)
    {
        shared.opened.write().unwrap().extend(items);
    }
    let connect_started = Instant::now();
    let mut helper = match helper_sync::Session::start(shared, &root_bytes, source, tx.clone()) {
        Ok(session) => session,
        Err(error) if matches!(source, SourceMode::Auto) => {
            shared.status.lock().unwrap().helper_note =
                Some(format!("Helper unavailable; using walker: {error}"));
            None
        }
        Err(error) => return Err(error),
    };
    shared.status.lock().unwrap().progress.connect_ms =
        connect_started.elapsed().as_secs_f64() * 1000.;
    if helper.is_some() {
        // Neither live nor a plain scan until the helper has caught up.
        shared.status.lock().unwrap().source = "syncing".into();
        shared.status.lock().unwrap().progress.phase = if cached {
            "Replaying journal"
        } else {
            "Reading drive metadata"
        }
        .into();
        shared.announce();
    }
    let mut helper_initial = false;
    // The optional journal connection starts first; replay can queue while the
    // ordinary-user worker refreshes the folders used for daily work.
    if cached {
        startup::refresh(shared, helper.is_none(), started);
        startup::retry_failures(shared);
    }
    let mut synced = helper
        .as_mut()
        .map(|session| helper_sync::initial(shared, &root_bytes, session, Some((&rx, &options.dir))));
    if synced.as_ref().is_some_and(|r| r.as_ref().is_err_and(|e| e == helper_sync::JOURNAL_LOST))
        && !shared.closing.load(std::sync::atomic::Ordering::Acquire)
    {
        // Ask again without a saved position. The cached index stays in use
        // until the new one is in.
        *shared.journal.lock().unwrap() = None;
        drop(helper.take());
        shared.status.lock().unwrap().progress.phase = "Reading drive metadata".into();
        shared.announce();
        synced = match helper_sync::Session::start(shared, &root_bytes, source, tx.clone()) {
            Ok(session) => {
                helper = session;
                helper.as_mut().map(|session| {
                    helper_sync::initial(shared, &root_bytes, session, Some((&rx, &options.dir)))
                })
            }
            Err(error) => Some(Err(error)),
        };
        if synced.is_none() {
            shared.status.lock().unwrap().source = "walker".into();
        }
    }
    if let Some(synced) = synced {
        match synced {
            Ok(()) => helper_initial = true,
            Err(_)
                if shared
                    .helper_cancel
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|cancel| cancel.cancelled()) =>
            {
                return Ok(());
            }
            Err(error) if matches!(source, SourceMode::Helper) => return Err(error),
            Err(error) => {
                {
                    let mut status = shared.status.lock().unwrap();
                    status.helper_note = Some(error);
                    status.source = "walker".into();
                }
                helper = None;
                *shared.journal.lock().unwrap() = None;
            }
        }
    }
    if !helper_initial && shared.live.read().unwrap().is_none() {
        shared.install(Index::build(
            graft_roots(&root_bytes, |root| {
                walk::scan_observed(root, 4, &|count| {
                    {
                        let mut s = shared.status.lock().unwrap();
                        s.progress.phase = "Building index".into();
                        s.progress.completed = count;
                        s.progress.total = None;
                    }
                    shared.announce();
                })
            }),
            0,
            crate::query::now_secs(),
            &crate::places::home(),
        ));
        shared.update_status();
        shared.announce();
    }
    if cached && !helper_initial && !shared.status.lock().unwrap().progress.full_relist_done {
        // NTFS folder mtimes alone do not reliably capture file-content/metadata changes.
        // One launch-only relist per indexed directory keeps the helper-absent path correct.
        let dirs = {
            let live = shared.live.read().unwrap();
            let live = live.as_ref().unwrap();
            let mut path = Vec::new();
            let mut dirs = Vec::with_capacity(live.base.d);
            for &entry in live.base.dir_entry().iter().skip(1) {
                if live.base.kind()[entry as usize] & FLAG_SYNTH == 0 {
                    live.base.path(entry as usize, &mut path);
                    dirs.push(path.clone());
                }
            }
            dirs
        };
        for path in dirs {
            if shared.closing.load(std::sync::atomic::Ordering::Acquire) {
                return Ok(());
            }
            relist(shared, &path, false);
        }
    } else if !cached || helper_initial {
        shared.status.lock().unwrap().progress.phase = "Saving index".into();
        shared.announce();
        save(shared, &options.dir)?;
        std::fs::write(
            &root_file,
            serde_json::to_vec(&root_bytes).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    }
    // Drop duplicate ReadDirectoryChangesW watchers for drives actively tailed
    // by seek-helper's USN journal: keeping both caused every write to be
    // relisted twice and 64 KiB watcher buffer overflows to trigger full-drive
    // recursive walks (high CPU and RAM spikes). Watchers stay active for any
    // non-USN root and are re-armed automatically if the helper disconnects.
    let mut helper_drives: Vec<u8> = if helper_initial && helper.is_some() {
        let covered: Vec<u8> = shared
            .journal
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| {
                s.cursors
                    .iter()
                    .map(|c| c.drive.to_ascii_uppercase())
                    .collect()
            })
            .unwrap_or_default();
        watchers.retain(|(root, _)| {
            root_drive(root).is_none_or(|drive| !covered.contains(&drive))
        });
        covered
    } else {
        Vec::new()
    };
    let mut catch_up_started = Some(started);
    let mut reconciliation = 0u64;
    let _ = tx.send(Change::Reconciled(reconciliation));
    let mut pending = None;
    loop {
        if shared.closing.load(std::sync::atomic::Ordering::Acquire) {
            break;
        }
        // A crawl/relist can race filesystem changes. Keep the catch-up warning
        // until notifications already queued during that work have been applied.
        // Once drained, block on the channel; there is no idle polling.
        let change = match pending.take().map(Ok).unwrap_or_else(|| rx.try_recv()) {
            Ok(change) => change,
            Err(mpsc::TryRecvError::Empty) => {
                if let Some(started) = catch_up_started.take() {
                    shared.update_status();
                    {
                        let mut status = shared.status.lock().unwrap();
                        status.catching_up = false;
                        status.catch_up_ms = started.elapsed().as_secs_f64() * 1000.;
                    }
                    shared.announce();
                }
                match rx.recv() {
                    Ok(change) => change,
                    Err(_) => break,
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => break,
        };
        if std::env::var_os("SEEK_TRACE").is_some() {
            eprintln!("seek event: {change:?}");
        }
        match change {
            Change::Stop => break,
            Change::Reconciled(completed) => {
                // A busy drive need not become completely silent to finish
                // catch-up. This FIFO boundary includes all earlier changes.
                if completed == reconciliation
                    && let Some(started) = catch_up_started.take()
                {
                    let mut status = shared.status.lock().unwrap();
                    status.catching_up = false;
                    status.catch_up_ms = started.elapsed().as_secs_f64() * 1000.;
                }
            }
            Change::HelperAvailable => {
                let mut failed = None;
                let mut reconciled = false;
                if let Some(session) = helper.as_mut() {
                    let mut pending_paths = std::collections::BTreeSet::new();
                    let mut pending_cursors: Vec<crate::ntfs::Cursor> = Vec::new();
                    let mut pending_dirs = 0usize;
                    let mut pending_batches = 0usize;
                    let flush_changes = |pending_paths: &mut std::collections::BTreeSet<Vec<u8>>,
                                         pending_cursors: &mut Vec<crate::ntfs::Cursor>,
                                         pending_dirs: &mut usize,
                                         pending_batches: &mut usize| {
                        if *pending_dirs == 0
                            && *pending_batches == 0
                            && pending_paths.is_empty()
                            && pending_cursors.is_empty()
                        {
                            return;
                        }
                        helper_sync::apply_coalesced(
                            shared,
                            &root_bytes,
                            std::mem::take(pending_paths),
                            std::mem::take(pending_cursors),
                            std::mem::take(pending_dirs),
                            std::mem::take(pending_batches),
                        );
                    };
                    for turn in 0..64 {
                        let Some(response) = session.try_recv() else {
                            break;
                        };
                        match response {
                            crate::helper::Response::Changes {
                                paths,
                                cursor,
                                commit,
                            } => {
                                pending_dirs += paths.len();
                                pending_batches += usize::from(commit);
                                pending_paths.extend(paths);
                                if commit {
                                    if let Some(old) = pending_cursors
                                        .iter_mut()
                                        .find(|c| c.drive == cursor.drive)
                                    {
                                        *old = cursor;
                                    } else {
                                        pending_cursors.push(cursor);
                                    }
                                }
                            }
                            other => {
                                flush_changes(
                                    &mut pending_paths,
                                    &mut pending_cursors,
                                    &mut pending_dirs,
                                    &mut pending_batches,
                                );
                                if matches!(other, crate::helper::Response::Overflow { .. }) {
                                    reconciliation = reconciliation.wrapping_add(1);
                                    reconciled = true;
                                    catch_up_started.get_or_insert_with(Instant::now);
                                }
                                if let Err(error) = helper_sync::apply(shared, &root_bytes, other) {
                                    failed = Some(error);
                                    break;
                                }
                            }
                        }
                        if turn == 63 {
                            // Continuous journal traffic must not starve the
                            // queued completion boundary or control messages.
                            let _ = tx.send(Change::HelperAvailable);
                        }
                    }
                    flush_changes(
                        &mut pending_paths,
                        &mut pending_cursors,
                        &mut pending_dirs,
                        &mut pending_batches,
                    );
                }
                if let Some(error) = failed {
                    // Cancelling the pipe during intentional shutdown is not
                    // a lost-helper event. Never start a drive crawl on quit.
                    if shared.closing.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    helper = None;
                    helper_drives.clear();
                    *shared.journal.lock().unwrap() = None;
                    for root in &root_bytes {
                        if !watchers.iter().any(|(r, _)| r == root) {
                            match Watch::start(root.clone(), tx.clone()) {
                                Ok(watch) => watchers.push((root.clone(), watch)),
                                Err(e) => {
                                    walk::DENIED
                                        .lock()
                                        .unwrap()
                                        .insert(root.clone(), e.raw_os_error().unwrap_or(0) as u32);
                                }
                            }
                        }
                    }
                    catch_up_started.get_or_insert_with(Instant::now);
                    {
                        let mut status = shared.status.lock().unwrap();
                        status.catching_up = true;
                        status.source = "walker".into();
                        status.helper_note = Some(format!(
                            "Helper disconnected; reconciling with walker: {error}"
                        ));
                    }
                    shared.announce();
                    for root in &root_bytes {
                        relist(shared, root, true);
                    }
                    reconciliation = reconciliation.wrapping_add(1);
                    reconciled = true;
                }
                if reconciled {
                    let _ = tx.send(Change::Reconciled(reconciliation));
                }
            }
            Change::Checkpoint(reply) => {
                let _ = reply.send(save(shared, &options.dir));
            }
            Change::ShutdownCheckpoint(reply) => {
                let _ = reply.send(save_shutdown(shared, &options.dir));
            }
            Change::Opened(path) => {
                record_open(shared, &options.dir, path)?;
            }
            Change::Relist(paths, reply) => {
                for path in paths {
                    relist(shared, &path, false);
                }
                let _ = reply.send(());
            }
            Change::Rebuild(root) => {
                reconciliation = reconciliation.wrapping_add(1);
                catch_up_started.get_or_insert_with(Instant::now);
                shared.status.lock().unwrap().catching_up = true;
                shared.announce();
                relist(shared, &root, true);
                let _ = tx.send(Change::Reconciled(reconciliation));
            }
            change @ (Change::Directories(_) | Change::Overflow(_)) => {
                let batch = changes::collect(change, &rx);
                pending = batch.pending;
                let paths: Vec<_> = batch
                    .paths
                    .into_iter()
                    .filter(|(path, _)| {
                        root_drive(path).is_none_or(|drive| !helper_drives.contains(&drive))
                    })
                    .collect();
                if paths.iter().any(|(_, recursive)| *recursive) {
                    reconciliation = reconciliation.wrapping_add(1);
                    catch_up_started.get_or_insert_with(Instant::now);
                    shared.status.lock().unwrap().catching_up = true;
                    shared.announce();
                }
                for (path, recursive) in paths {
                    relist(shared, &path, recursive);
                }
                if catch_up_started.is_some() {
                    let _ = tx.send(Change::Reconciled(reconciliation));
                }
            }
            Change::Error(root, error) => {
                walk::DENIED.lock().unwrap().insert(root, error);
                shared.status.lock().unwrap().error =
                    Some(format!("Filesystem watcher failed: Windows error {error}"));
            }
        }
        shared.update_status();
        shared.announce();
    }
    drop(watchers);
    Ok(())
}

fn root_drive(path: &[u8]) -> Option<u8> {
    (path.len() >= 3 && path[0] == b'/' && path[1].is_ascii_alphabetic() && path[2] == b':')
        .then(|| path[1].to_ascii_uppercase())
}

fn record_open(shared: &Shared, dir: &Path, path: Vec<u8>) -> Result<(), String> {
    let mut opened = shared.opened.write().unwrap();
    let count = opened.entry(path).or_default();
    *count = count.saturating_add(1);
    let mut items: Vec<_> = opened.iter().map(|(p, &n)| (p.clone(), n)).collect();
    items.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    items.truncate(4096);
    *opened = items.iter().cloned().collect();
    std::fs::write(
        dir.join("opened.json"),
        serde_json::to_vec(&items).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

fn relist(shared: &Shared, path: &[u8], recursive: bool) {
    let began = Instant::now();
    let (fetched, snapshot) = {
        let live = shared.live.read().unwrap();
        let Some(live) = live.as_ref() else {
            return;
        };
        let fetched = live.fetch(path, recursive);
        if live.is_unchanged(&fetched) {
            shared.status.lock().unwrap().progress.read_ms += began.elapsed().as_secs_f64() * 1000.;
            return;
        }
        let snapshot = live.bulk_update(&fetched).then(|| live.fork_for_update());
        (fetched, snapshot)
    };
    shared.status.lock().unwrap().progress.read_ms += began.elapsed().as_secs_f64() * 1000.;
    let began = Instant::now();
    if let Some(mut snapshot) = snapshot {
        snapshot.apply(fetched);
        // A full-drive overflow or large recursive relist can leave hundreds of
        // thousands of entries in the BTreeMap overlay; compact back into a flat
        // Index off-lock so memory stays low and searches/Storage stay fast.
        if recursive && snapshot.over.len() > 100_000 {
            let listings = snapshot.to_listings();
            let index = Index::build(
                listings,
                snapshot.event_id,
                snapshot.synced_at,
                &crate::places::home(),
            );
            snapshot = Live::new(index);
        }
        shared.install_live(snapshot);
        shared.status.lock().unwrap().progress.apply_ms += began.elapsed().as_secs_f64() * 1000.;
        return;
    }
    if let Some(live) = shared.live.write().unwrap().as_mut() {
        live.apply(fetched);
    }
    shared.status.lock().unwrap().progress.apply_ms += began.elapsed().as_secs_f64() * 1000.;
}
fn save(shared: &Shared, dir: &Path) -> Result<(), String> {
    save_inner(shared, dir, true)
}

fn save_shutdown(shared: &Shared, dir: &Path) -> Result<(), String> {
    // If nothing changed since the last saved index (no dead base entries, no
    // overlay additions, no dir metadata updates, and same USN cursor), skip
    // rebuilding and rewriting `index.bin` completely so closing is instant.
    let path = dir.join("index.bin");
    if path.is_file() {
        let state = shared.journal.lock().unwrap().clone();
        let event_id = state
            .as_ref()
            .and_then(|s| s.cursors.first())
            .map_or(0, |c| c.next_usn as u64);
        let guard = shared.live.read().unwrap();
        if let Some(live) = guard.as_ref()
            && live.dead_count == 0
            && live.over.is_empty()
            && !live.has_dir_metadata()
            && live.base.event_id == event_id
        {
            return Ok(());
        }
    }
    save_inner(shared, dir, false)
}

fn save_inner(shared: &Shared, dir: &Path, reload: bool) -> Result<(), String> {
    let saving = Instant::now();
    if !reload && shared.closing.load(std::sync::atomic::Ordering::Acquire) {
        return Ok(());
    }
    let Some(listings) = shared
        .live
        .read()
        .unwrap()
        .as_ref()
        .map(Live::to_listings)
    else {
        return Ok(());
    };
    if !reload && shared.closing.load(std::sync::atomic::Ordering::Acquire) {
        return Ok(());
    }
    let mut state = shared.journal.lock().unwrap().clone();
    if let Some(state) = state.as_mut() {
        state.skipped = walk::DENIED
            .lock()
            .unwrap()
            .iter()
            .filter(|(path, _)| {
                state.roots.iter().any(|root| {
                    path.len() >= root.len()
                        && crate::paths::cmp_ci(&path[..root.len()], root).is_eq()
                        && (path.len() == root.len() || path.get(root.len()) == Some(&b'/'))
                })
            })
            .map(|(path, error)| (path.clone(), *error))
            .collect();
    }
    let event_id = state
        .as_ref()
        .and_then(|s| s.cursors.first())
        .map_or(0, |c| c.next_usn as u64);
    // During shutdown, release the previous mmap/overlay before allocating the
    // new Index so closing does not spike RAM by holding both snapshots at once.
    if !reload {
        let previous = shared.live.write().unwrap().take();
        drop(previous);
    }
    let index = Index::build(
        listings,
        event_id,
        crate::query::now_secs(),
        &crate::places::home(),
    );
    if !reload && shared.closing.load(std::sync::atomic::Ordering::Acquire) {
        return Ok(());
    }
    let state_bytes = state
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|e| e.to_string())?;
    let path = dir.join("index.bin");
    if reload {
        // File-backed mappings are immutable snapshots; replacement is done after dropping the old map.
        shared.install(index);
        shared
            .live
            .read()
            .unwrap()
            .as_ref()
            .unwrap()
            .base
            .save_with_state(&path, state_bytes.as_deref())
            .map_err(|e| e.to_string())?;
        let _ = std::fs::write(dir.join("ranking.applied"), ranking_fingerprint());
        let mapped = Index::load(&path).ok_or("Saved index failed validation")?;
        shared.install(mapped);
    } else {
        // Shutdown path: write directly without prefaulting the new snapshot back into RAM.
        index
            .save_with_state(&path, state_bytes.as_deref())
            .map_err(|e| e.to_string())?;
        let _ = std::fs::write(dir.join("ranking.applied"), ranking_fingerprint());
        shared.install_fast(index);
    }
    shared.status.lock().unwrap().progress.save_ms += saving.elapsed().as_secs_f64() * 1000.;
    Ok(())
}

fn graft_roots(roots: &[Vec<u8>], mut scan: impl FnMut(&[u8]) -> Vec<Listing>) -> Vec<Listing> {
    let mut all: Vec<Listing> = vec![Listing {
        id: 0,
        names: Vec::new(),
        ents: Vec::new(),
    }];
    let mut grafts = BTreeMap::new();
    grafts.insert(b"/".to_vec(), 0u32);
    for root in roots {
        let mut parent = 0;
        let mut path = Vec::new();
        for component in root.split(|&b| b == b'/').filter(|c| !c.is_empty()) {
            path.push(b'/');
            path.extend_from_slice(component);
            let child = if let Some(&id) = grafts.get(&path) {
                id
            } else {
                let id = all.len() as u32;
                let listing = &mut all[parent as usize];
                listing.ents.push(RawEnt {
                    name_off: listing.names.len() as u32,
                    name_len: component.len() as u16,
                    kind: KIND_DIR | FLAG_SYNTH,
                    size: 0,
                    mtime: 0,
                    child: id,
                });
                listing.names.extend_from_slice(component);
                all.push(Listing {
                    id,
                    names: Vec::new(),
                    ents: Vec::new(),
                });
                grafts.insert(path.clone(), id);
                id
            };
            parent = child;
        }
        // Mark the selected root as a real directory, retain synthetic ancestors only.
        for listing in &mut all {
            for entry in &mut listing.ents {
                if entry.child == parent
                    && let Some(attrs) = crate::live::lstat(root)
                {
                    entry.kind = attrs.kind;
                    entry.mtime = attrs.mtime;
                }
            }
        }
        let mut listings = scan(root);
        let offset = all.len() as u32;
        for listing in &mut listings {
            listing.id = if listing.id == 0 {
                parent
            } else {
                offset + listing.id - 1
            };
            for entry in &mut listing.ents {
                if entry.child != NONE {
                    entry.child = offset + entry.child - 1;
                }
            }
        }
        if let Some(pos) = listings.iter().position(|l| l.id == parent) {
            all[parent as usize] = listings.swap_remove(pos);
        }
        listings.sort_by_key(|l| l.id);
        all.extend(listings);
    }
    all
}

/// One name search over a live index, ranked as the app shows it: the
/// engine's score, then whole-name and prefix tiers, recency and how often
/// Seek opened the file. Shared by `Engine::search` and the benchmarks.
/// A read-only view of the index Seek saved, for tools that run while the
/// app is closed (Seek's MCP server). It maps `index.bin` without starting
/// an indexer or writing anything; drop it soon, since Windows won't let the
/// app replace a file another process has mapped.
pub struct SavedIndex {
    live: Live,
}

impl SavedIndex {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let index = Index::load(&dir.join("index.bin"))
            .ok_or("Seek has no saved index yet; open Seek once to build it.")?;
        Ok(Self {
            live: Live::new(index),
        })
    }
    pub fn search(&self, q: &Query) -> Vec<Found> {
        search_live(&self.live, q, &HashMap::new())
    }
    pub fn largest(&self, q: &Query, folders: bool) -> Vec<Found> {
        self.live.largest(q, folders)
    }
    pub fn storage(
        &self,
        scope: &Path,
        cluster: u64,
        deadline: Instant,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> crate::live::storage::Storage {
        self.live
            .storage(&crate::paths::internal(scope), cluster, deadline, cancel)
    }
}

pub fn search_live(live: &Live, q: &Query, opened: &HashMap<Vec<u8>, u32>) -> Vec<Found> {
    let mut path = Vec::new();

    let found = Searcher { live }.search_with_literal(q);
    let mut hits: Vec<Found> = found
        .into_iter()
        .map(|h| {
            let (kind, size, mtime) = match h.over {
                Some(over) => {
                    let o = live.over[&over];
                    path = over;
                    (o.kind, o.size, o.mtime)
                }
                None => {
                    let i = h.idx as usize;
                    live.base.path(i, &mut path);
                    live.attributes(i)
                }
            };
            Found {
                path: crate::paths::native(&path),
                kind,
                size,
                mtime,
                score: h.score,
            }
        })
        .filter(|h| h.kind & FLAG_SYNTH == 0)
        .collect();
    if q.tokens.is_empty() {
        hits.sort_by(|a, b| b.mtime.cmp(&a.mtime).then(b.score.cmp(&a.score)));
    }
    let positive: Vec<String> = q
        .tokens
        .iter()
        .filter(|t| !t.negate)
        .map(|t| String::from_utf8_lossy(&t.text).into_owned())
        .collect();
    let tier = |h: &Found| {
        if positive.is_empty() {
            return 0u8;
        }
        let name = h.path.file_name().unwrap_or_default().to_string_lossy();
        query_name_tier(&name, &positive)
    };
    if !q.tokens.is_empty() {
        let now = crate::query::now_secs();
        let exact_dotted = (positive.len() == 1 && positive[0].contains('.')).then(|| {
            positive[0].as_str()
        });
        hits.sort_by_cached_key(|h| {
            let exact_whole = exact_dotted.is_some_and(|want| {
                h.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(want))
            });
            (
                std::cmp::Reverse(tier(h)),
                std::cmp::Reverse(exact_whole),
                std::cmp::Reverse(
                    h.score
                        + match now.saturating_sub(h.mtime) {
                            0..=86_400 => 6,
                            86_401..=604_800 => 4,
                            604_801..=2_592_000 => 2,
                            _ => 0,
                        }
                        + opened
                            .get(&crate::paths::internal(&h.path))
                            .copied()
                            .unwrap_or(0)
                            .min(5) as i32,
                ),
            )
        });
    }
    hits.truncate(q.limit);
    hits
}

/// How cleanly a one-word query matches a file name, before score: 2 for
/// the whole name or the name without its extension, 1 for a match at the
/// start of the name or of a word in it (after a space or punctuation, or a
/// lower-to-upper case change), 0 otherwise (inside a word, or fuzzy).
/// Within a tier the score decides, so a user's `project config.txt` can
/// rank above `config.json` deep in AppData; a typo never beats a clean match.
fn name_tier(name: &str, text: &str) -> u8 {
    if name.is_ascii() && text.is_ascii() {
        // No copy: compare in place, ignoring ASCII case.
        let (n, t) = (name.as_bytes(), text.as_bytes());
        let stem = match n.iter().rposition(|&b| b == b'.') {
            Some(i) if i > 0 => &n[..i],
            _ => n,
        };
        if n.eq_ignore_ascii_case(t) || stem.eq_ignore_ascii_case(t) {
            return 2;
        }
        if t.is_empty() || t.len() > n.len() {
            return 0;
        }
        return (0..=n.len() - t.len()).any(|i| {
            n[i..i + t.len()].eq_ignore_ascii_case(t)
                && (i == 0 || {
                    let (p, c) = (n[i - 1], n[i]);
                    !p.is_ascii_alphanumeric()
                        || (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                        || (p.is_ascii_digit() != c.is_ascii_digit())
                })
        }) as u8;
    }
    let lower = name.to_lowercase();
    let stem = match lower.rfind('.') {
        Some(i) if i > 0 => &lower[..i],
        _ => &lower[..],
    };
    if lower == text || stem == text {
        return 2;
    }
    if text.is_empty() || lower.len() != name.len() {
        // Case folding changed byte offsets: prefixes only.
        return lower.starts_with(text) as u8;
    }
    let bytes = name.as_bytes();
    lower.match_indices(text).any(|(i, _)| {
        i == 0 || {
            let (p, c) = (bytes[i - 1], bytes[i]);
            !p.is_ascii_alphanumeric()
                || (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                || (p.is_ascii_digit() != c.is_ascii_digit())
        }
    }) as u8
}

/// First case-insensitive match position of `needle` in `name` starting at or
/// after `from` (byte offset). Returns `(pos, at_word_boundary)`.
fn find_token_in_name(name: &str, needle: &str, from: usize) -> Option<(usize, bool)> {
    if needle.is_empty() || from >= name.len() {
        return None;
    }
    if name.is_ascii() && needle.is_ascii() {
        let (n, t) = (name.as_bytes(), needle.as_bytes());
        if t.len() > n.len() - from {
            return None;
        }
        let mut first: Option<(usize, bool)> = None;
        for i in from..=n.len() - t.len() {
            if n[i..i + t.len()].eq_ignore_ascii_case(t) {
                let boundary = i == 0 || {
                    let (p, c) = (n[i - 1], n[i]);
                    !p.is_ascii_alphanumeric()
                        || (p.is_ascii_lowercase() && c.is_ascii_uppercase())
                        || (p.is_ascii_digit() != c.is_ascii_digit())
                };
                if boundary {
                    return Some((i, true));
                }
                if first.is_none() {
                    first = Some((i, false));
                }
            }
        }
        return first;
    }
    let lower = name.to_lowercase();
    let needle_lower = needle.to_lowercase();
    let slice = lower.get(from..)?;
    let rel = slice.find(&needle_lower)?;
    let pos = from + rel;
    let boundary = pos == 0
        || lower[..pos]
            .chars()
            .next_back()
            .is_some_and(|ch| !ch.is_alphanumeric());
    Some((pos, boundary))
}

/// Rank tier for single-word or multi-word queries based on how completely the
/// item's own file name matches the query words:
/// - Single word: exact existing `name_tier` (2 whole/stem, 1 word-start, 0 other).
/// - Multi-word:
///   - 5: all query words appear in the file name in query order at word boundaries
///   - 4: all query words appear in the file name in query order
///   - 3: all query words appear in the file name (any order)
///   - 2: multiple (but not all) query words appear in the file name
///   - 1: one query word appears in the file name (others matched ancestor folders)
///   - 0: no direct literal match in file name (fuzzy or path-only)
fn query_name_tier(name: &str, tokens: &[String]) -> u8 {
    match tokens {
        [] => 0,
        [only] => name_tier(name, only),
        many => {
            let mut matched_any = 0usize;
            for tok in many {
                if find_token_in_name(name, tok, 0).is_some() {
                    matched_any += 1;
                }
            }
            if matched_any == many.len() {
                let mut cursor = 0usize;
                let mut in_order = true;
                let mut all_boundary = true;
                for tok in many {
                    if let Some((pos, boundary)) = find_token_in_name(name, tok, cursor) {
                        all_boundary &= boundary;
                        cursor = pos + tok.len();
                    } else {
                        in_order = false;
                        break;
                    }
                }
                if in_order {
                    if all_boundary { 5 } else { 4 }
                } else {
                    3
                }
            } else if matched_any >= 2 {
                2
            } else if matched_any == 1 {
                1
            } else {
                0
            }
        }
    }
}

/// `ranking.json` in the data folder replaces the default folder weights
/// (docs/SEARCH_RANKING.md). The weights are process-wide, and only the main
/// index's folder has the file: a folder-browsing engine, whose data folder
/// has none, leaves them alone. An unreadable file means defaults.
fn load_ranking(dir: &Path) {
    let Ok(bytes) = std::fs::read(dir.join("ranking.json")) else {
        return;
    };
    crate::index::set_weights(serde_json::from_slice(&bytes).ok());
}

/// What the location prior was computed from: the weights and the profile.
fn ranking_fingerprint() -> String {
    serde_json::json!({
        "weights": crate::index::weights(),
        "home": String::from_utf8_lossy(&crate::places::home()),
    })
    .to_string()
}

/// A saved index whose location prior came from other weights (or an older
/// Seek) is rebuilt from itself, not from the disk, and saved again.
fn reweighted(index: Index, dir: &Path) -> Index {
    let marker = dir.join("ranking.applied");
    let fingerprint = ranking_fingerprint();
    if std::fs::read_to_string(&marker).is_ok_and(|applied| applied == fingerprint) {
        return index;
    }
    let state = index.saved_state().map(<[u8]>::to_vec);
    let rebuilt = Index::build(
        index.relisted(),
        index.event_id,
        index.synced_at,
        &crate::places::home(),
    );
    drop(index);
    let path = dir.join("index.bin");
    if rebuilt.save_with_state(&path, state.as_deref()).is_err() {
        return rebuilt;
    }
    let _ = std::fs::write(&marker, fingerprint);
    // The file-backed map can be paged out; the freshly built one cannot.
    Index::load(&path).unwrap_or(rebuilt)
}

#[cfg(test)]
mod tier_tests {
    use super::{name_tier, query_name_tier};

    #[test]
    fn whole_name_then_word_starts_then_the_rest() {
        assert_eq!(name_tier("config", "config"), 2);
        assert_eq!(name_tier("Config.json", "config"), 2);
        assert_eq!(name_tier("config.old.json", "config"), 1);
        assert_eq!(name_tier("project config.txt", "config"), 1);
        assert_eq!(name_tier("project_config.txt", "config"), 1);
        assert_eq!(name_tier("projectConfig.ts", "config"), 1);
        assert_eq!(name_tier("report2026.pdf", "2026"), 1);
        assert_eq!(name_tier("reconfigure.sh", "config"), 0);
        assert_eq!(name_tier("cnofig.txt", "config"), 0);
        assert_eq!(name_tier("Ärger config.txt", "config"), 1);
        assert_eq!(name_tier("Ärger.txt", "ärger"), 2);
    }

    #[test]
    fn multi_word_ranks_both_words_in_filename_above_single_word_filename() {
        let q = vec!["seek".to_string(), "sample".to_string()];
        let both_ordered_boundary = query_name_tier("Seek-1.2-Sample-Data", &q);
        let both_ordered_joined = query_name_tier("myseeksample.txt", &q);
        let both_reversed = query_name_tier("sample-seek.txt", &q);
        let single_word = query_name_tier("sample-clip.mp4", &q);
        let path_only = query_name_tier("notes.txt", &q);
        assert_eq!(both_ordered_boundary, 5);
        assert_eq!(both_ordered_joined, 4);
        assert_eq!(both_reversed, 3);
        assert_eq!(single_word, 1);
        assert_eq!(path_only, 0);
        assert!(both_ordered_boundary > both_ordered_joined);
        assert!(both_ordered_joined > both_reversed);
        assert!(both_reversed > single_word);
        assert!(single_word > path_only);
    }

    #[test]
    fn large_index_parallel_validation_and_bounded_paging_match_exact_order() {
        use super::*;
        const FILES: usize = 9_000;
        let mut root_listing = Listing {
            id: 0,
            names: Vec::new(),
            ents: Vec::new(),
        };
        for i in 0..FILES {
            let name = format!("entry-{i:05}.bin");
            root_listing.ents.push(RawEnt {
                name_off: root_listing.names.len() as u32,
                name_len: name.len() as u16,
                kind: 0,
                size: i as u64,
                mtime: 1_700_000_000 + (i as u32) * 3,
                child: NONE,
            });
            root_listing.names.extend_from_slice(name.as_bytes());
        }
        let idx = Index::build(vec![root_listing], 0, 1_700_100_000, &[]);
        let temp = tempfile::tempdir().unwrap();
        let idx_path = temp.path().join("index.bin");
        idx.save(&idx_path).unwrap();

        // Reload exercises parallel `valid_structure()` (`self.n >= 8192`).
        let loaded = Index::load(&idx_path).expect("parallel validation must accept valid 9k index");
        assert!(loaded.n > 8192);

        let shared = Arc::new(Shared {
            closing: std::sync::atomic::AtomicBool::new(false),
            roots: vec![b"/".to_vec()],
            live: RwLock::new(None),
            status: Mutex::new(Status::default()),
            ready: Condvar::new(),
            notify: Mutex::new(None),
            opened: RwLock::new(HashMap::new()),
            journal: Mutex::new(None),
            helper_cancel: Mutex::new(None),
        });
        let _base = shared.install_fast(loaded);
        let (tx, _rx) = mpsc::channel();
        let engine = Engine {
            shared: shared.clone(),
            control: Arc::new(Control {
                tx,
                thread: Mutex::new(None),
                shared,
            }),
        };

        let q = Query::parse("", "").unwrap();
        let (total0, page0) = engine.all_locations_page(&q, 0, 500).unwrap();
        let (total1, page1) = engine.all_locations_page(&q, 500, 500).unwrap();
        assert_eq!(total0, FILES);
        assert_eq!(total1, FILES);
        assert_eq!(page0.len(), 500);
        assert_eq!(page1.len(), 500);
        // Exact newest entry must be entry-08999.bin, descending by 3s per item.
        assert_eq!(page0[0].path.file_name().unwrap(), "entry-08999.bin");
        assert_eq!(page0[499].path.file_name().unwrap(), "entry-08500.bin");
        assert_eq!(page1[0].path.file_name().unwrap(), "entry-08499.bin");
        assert_eq!(page1[499].path.file_name().unwrap(), "entry-08000.bin");
        assert!(page0.windows(2).all(|w| w[0].mtime > w[1].mtime));
        assert!(page1.windows(2).all(|w| w[0].mtime > w[1].mtime));
    }
}
