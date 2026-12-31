use seek_engine::{Engine, Found, Options, Query, Status};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Instant,
};
use windows_sys::Win32::Storage::FileSystem::*;

/// The longest a changed index waits before the current view refreshes during catch-up.
const REFRESH_COALESCE: std::time::Duration = std::time::Duration::from_millis(750);
/// Once the index is settled, coalesce unrelated drive-wide background writes
/// more gently so background OS/browser churn does not spin full-drive views.
const IDLE_REFRESH_COALESCE: std::time::Duration = std::time::Duration::from_secs(3);
/// Free tens of MB of search scratch pools once searching has been idle.
const SEARCH_CACHE_IDLE_TRIM: std::time::Duration = std::time::Duration::from_secs(30);

/// One listed item. Its data is shared: copying a row, as every view and
/// re-sort does, only counts a reference, and changing a field copies it
/// first if another view still holds it.
#[derive(Clone)]
pub struct Row(std::sync::Arc<RowData>);
impl std::ops::Deref for Row {
    type Target = RowData;
    fn deref(&self) -> &RowData {
        &self.0
    }
}
impl std::ops::DerefMut for Row {
    fn deref_mut(&mut self) -> &mut RowData {
        std::sync::Arc::make_mut(&mut self.0)
    }
}
#[derive(Clone)]
pub struct RowData {
    pub file: Found,
    pub name: String,
    /// Shared by the rows of one folder: a listing holds its path once.
    pub folder: Arc<str>,
    /// Shared by the rows modified in the same minute.
    pub modified: Arc<str>,
    pub size: String,
    /// Mostly one of a few fixed names, never copied per row.
    pub kind: std::borrow::Cow<'static, str>,
    pub highlights: Vec<std::ops::Range<usize>>,
    pub sort_name: Vec<u8>,
    pub snippet: Option<String>,
}
#[derive(Clone, Default)]
pub struct Request {
    pub all_offset: usize,
    pub text: String,
    pub scope: Option<PathBuf>,
    pub show_hidden: bool,
    pub exclusions: Vec<PathBuf>,
    pub expanded: Vec<PathBuf>,
    pub generation: u64,
    pub started: Option<Instant>,
    pub native_input: bool,
    pub largest: Option<bool>,
    pub content: bool,
    pub content_locations: Vec<PathBuf>,
    pub remember_document_text: bool,
}
impl Request {
    fn same_view(&self, other: &Self) -> bool {
        self.text == other.text
            && self.all_offset == other.all_offset
            && self.scope == other.scope
            && self.show_hidden == other.show_hidden
            && self.exclusions == other.exclusions
            && self.largest == other.largest
            && self.content == other.content
            && self.content_locations == other.content_locations
            && self.remember_document_text == other.remember_document_text
    }
}
pub enum Command {
    Search(Request),
    Changed,
    /// Coalesced notification from the background index watcher.
    IndexChanged,
    CancelContent(u64),
    ClearDocumentCache(u64),
    BrowseFinished(PathBuf, u64, Result<Vec<Found>, String>),
    /// The start-up folder, read once for the first window and handed over,
    /// with the rows the window shows, so the backend shares them.
    BrowseSeeded(PathBuf, Result<Vec<Found>, String>, Vec<Row>),
    Open(PathBuf, bool),
    /// The launch thread finished opening (or revealing) a file.
    OpenFinished(PathBuf, bool, Result<(), String>),
    /// Free idle search scratch pools when the window is hidden/minimized.
    TrimCache,
    Stop,
    HelperStatus,
    HelperAction(bool),
    HelperFinished(Result<(), String>),
    Rebuild,
    RefreshParents(Vec<PathBuf>),
    /// A folder shown in a pane changed on disk: read it again (its cached
    /// rows stay until then) and bring the index up to date.
    FolderChanged(PathBuf),
    FilesRemoved(Vec<PathBuf>),
}
#[derive(Clone, Default)]
pub struct HelperState {
    pub installed: bool,
    pub busy: bool,
    pub message: Option<String>,
}
/// A remembered All locations page: offset, hidden shown, exclusions,
/// total and rows.
type AllPage = (usize, bool, Vec<PathBuf>, usize, Vec<Found>);

pub struct Update {
    pub all_total: Option<usize>,
    pub content_failures: Vec<crate::content::Failure>,
    pub rows: Vec<Row>,
    pub status: Status,
    pub generation: u64,
    pub message: Option<String>,
    pub started: Option<Instant>,
    pub native_input: bool,
    pub favorites: Vec<(String, PathBuf)>,
    pub roots: Vec<PathBuf>,
    pub helper: HelperState,
    pub children: std::collections::HashMap<PathBuf, Vec<Row>>,
    pub cache_epoch: u64,
    pub progress_only: bool,
    /// What these rows answer: folder, query and whether it was a search
    /// inside files. The window shows them only for that same view, so rows
    /// meant for one view can never land in another even if a generation
    /// number were to line up.
    pub view: Option<AnsweredView>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct AnsweredView {
    pub scope: Option<PathBuf>,
    pub text: String,
    pub content: bool,
}
impl AnsweredView {
    fn of(request: &Request) -> Option<Self> {
        Some(Self {
            scope: request.scope.clone(),
            text: request.text.clone(),
            content: request.content,
        })
    }
    /// Whether a window showing this folder, query and mode may take the rows.
    pub fn matches(&self, scope: Option<&std::path::Path>, text: &str, content: bool) -> bool {
        self.content == content
            && self.text.trim() == text.trim()
            && match (self.scope.as_deref(), scope) {
                (None, None) => true,
                (Some(a), Some(b)) => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
                _ => false,
            }
    }
}
#[derive(Clone)]
pub struct Backend {
    pub tx: mpsc::Sender<Command>,
    pub generation: Arc<AtomicU64>,
    /// Set while the window is minimized or hidden: changes elsewhere on the
    /// drive then don't re-run the view (a drive-wide search and a redraw
    /// every few seconds for nobody); the window asks again when shown.
    pub hidden: Arc<AtomicBool>,
}

impl Backend {
    /// Opens or reveals a file at once, on a thread of its own. WHY (an installer opened seconds late,
    /// and pressing Enter again meanwhile queued more launches and made Seek lag): the open used to
    /// wait its turn behind searches on the backend's thread, so under load it started late; and every
    /// Enter started another. The backend still records the open, or reports a file that is gone.
    pub fn open(&self, path: PathBuf, reveal: bool) {
        let tx = self.tx.clone();
        crate::launch::trace("backend open asked");
        let spawned = std::thread::Builder::new().name("seek-open".into()).spawn(move || {
            crate::launch::trace("open thread started");
            if !reveal && !crate::launch::begin(&path) {
                crate::launch::trace("already opening: ignored");
                // This file is still being opened: a repeated Enter or double-click.
                return;
            }
            match std::fs::metadata(&path) {
                Ok(_) => {
                    let target = path.clone();
                    let reply = tx.clone();
                    crate::launch::open(path, reveal, move |result| {
                        if !reveal {
                            crate::launch::end(&target);
                        }
                        let _ = reply.send(Command::OpenFinished(target, reveal, result));
                    });
                }
                Err(_) => {
                    if !reveal {
                        crate::launch::end(&path);
                    }
                    // The backend refreshes the folder and says why.
                    let _ = tx.send(Command::Open(path, reveal));
                }
            }
        });
        if let Err(error) = spawned {
            eprintln!("cannot start open thread: {error}");
        }
    }
}

/// The running index, for bounded read-only reports on other threads
/// (Storage overview). Set once the engine has started.
pub static ENGINE: std::sync::OnceLock<Engine> = std::sync::OnceLock::new();

#[cfg(test)]
pub fn start(
    root: Option<PathBuf>,
    data: PathBuf,
    source: seek_engine::SourceMode,
    locations: Vec<PathBuf>,
) -> (
    Backend,
    async_channel::Receiver<Update>,
    thread::JoinHandle<()>,
) {
    start_with_initial_scope(root, data, source, locations, None, false)
}

pub fn start_with_initial_scope(
    root: Option<PathBuf>,
    data: PathBuf,
    source: seek_engine::SourceMode,
    locations: Vec<PathBuf>,
    initial_scope: Option<PathBuf>,
    // The caller reads `initial_scope` itself and sends it as BrowseSeeded.
    initial_seeded: bool,
) -> (
    Backend,
    async_channel::Receiver<Update>,
    thread::JoinHandle<()>,
) {
    let (tx, rx) = mpsc::channel();
    let (result_tx, result_rx) = async_channel::bounded(1);
    let generation = Arc::new(AtomicU64::new(0));
    let hidden = Arc::new(AtomicBool::new(false));
    let backend = Backend {
        tx: tx.clone(),
        generation: generation.clone(),
        hidden: hidden.clone(),
    };
    let worker = thread::Builder::new()
        .name("seek-search".into())
        .spawn(move || {
            crate::metrics::phase("search_worker_started");
            let roots = root.map_or_else(|| if locations.is_empty(){drives()}else{locations}, |r| vec![std::fs::canonicalize(&r).unwrap_or(r)]);
            let favorites = favorites();
            crate::metrics::phase("known_folders_resolved");
            let engine = match Engine::start_with_source(Options {
                dir: data.clone(),
                roots: roots.clone(),
            }, source) {
                Ok(engine) => engine,
                Err(error) => {
                    let _ = result_tx.force_send(Update {
                        all_total: None,
                        content_failures:vec![],
                        rows: vec![],
                        status: Status {
                            error: Some(error),
                            ..Default::default()
                        },
                        generation: 0,
                        view: None,
                        message: None,
                        started: None,
                        native_input: false,
                        favorites,
                        roots,
                        helper:HelperState::default(),
                        children: Default::default(),
                        cache_epoch:0,progress_only:false,
                    });
                    return;
                }
            };
            let _ = ENGINE.set(engine.clone());
            let notify=tx.clone();
            let changed = Arc::new(AtomicBool::new(false));
            let notify_changed = changed.clone();
            let ready_sent = Arc::new(AtomicBool::new(engine.status().ready));
            let engine_notify = engine.clone();
            // Index changes arrive continuously during a catch-up. Re-running the
            // current view for each one redrew the window ~10 times a second, so
            // ongoing changes are coalesced. The first transition to `ready` must
            // wake the UI immediately instead of waiting behind REFRESH_COALESCE.
            engine.set_notifier(move || {
                let st = engine_notify.status();
                if !ready_sent.load(Ordering::Acquire)
                    && st.ready
                    && !ready_sent.swap(true, Ordering::AcqRel)
                {
                    let _ = notify.send(Command::IndexChanged);
                    return;
                }
                if !notify_changed.swap(true, Ordering::Relaxed) {
                    let notify = notify.clone();
                    let delay = if st.ready && !st.catching_up {
                        IDLE_REFRESH_COALESCE
                    } else {
                        REFRESH_COALESCE
                    };
                    let _ = thread::Builder::new()
                        .name("seek-change-coalesce".into())
                        .spawn(move || {
                            thread::sleep(delay);
                            let _ = notify.send(Command::IndexChanged);
                        });
                }
            });
            let mut helper=HelperState::default();
            let mut request = Request::default();
            let mut first_cached_search = true;
            let mut last_search_at: Option<Instant> = None;
            let mut last_settled = false;
            let mut shown_ready = false;
            let mut recent_files = Vec::<Row>::new();
            let mut cache_epoch=0u64;
            let mut content_cache: Option<(Vec<Row>, String)> = None;
            let mut content_failures = Vec::new();
            let mut removed_files=Vec::<Found>::new();
            // The last All locations page (offset, hidden, exclusions, total,
            // rows): shown at once when All locations opens again, while the
            // index is asked afresh (which can wait while it writes changes).
            let mut all_cache: Option<AllPage> = None;
            let mut browse = crate::browse::Cache::new(tx.clone());
            if let Some(folder) = initial_scope.as_ref() {
                if initial_seeded {
                    browse.expect(folder);
                } else {
                    browse.refresh(folder);
                }
            }
            let mut startup_locations=favorites.iter().filter(|(_,folder)|roots.iter().any(|root|crate::file_changes::under_any(folder,std::slice::from_ref(root)))).cloned().collect::<Vec<_>>();
            startup_locations.extend(roots.iter().map(|root|(root.display().to_string(),root.clone())));
            browse.prime(&startup_locations);

            loop {
                if let Some(at) = last_search_at
                    && at.elapsed() >= SEARCH_CACHE_IDLE_TRIM
                {
                    engine.trim_search_cache(std::time::Duration::from_secs(25));
                    last_search_at = None;
                }
                let first = if let Some(at) = last_search_at {
                    let wait = SEARCH_CACHE_IDLE_TRIM.saturating_sub(at.elapsed());
                    match rx.recv_timeout(wait) {
                        Ok(cmd) => cmd,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            engine.trim_search_cache(std::time::Duration::from_secs(25));
                            last_search_at = None;
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match rx.recv() {
                        Ok(cmd) => cmd,
                        Err(_) => break,
                    }
                };
                let mut command = Some(first);
                let mut message = None;
                let mut only_index_changed = true;
                let mut only_trim = true;
                loop {
                    let next_cmd = command.take().unwrap();
                    if !matches!(next_cmd, Command::TrimCache) {
                        only_trim = false;
                    }
                    if !matches!(next_cmd, Command::IndexChanged | Command::TrimCache) {
                        only_index_changed = false;
                    }
                    match next_cmd {
                        Command::TrimCache => {
                            engine.trim_search_cache(std::time::Duration::ZERO);
                            last_search_at = None;
                        }
                        Command::Stop => {
                            return;
                        }
                        Command::CancelContent(cancel_generation) => { if generation.load(Ordering::Relaxed)==cancel_generation {request.generation=cancel_generation;} },
                        Command::ClearDocumentCache(clear_generation) => {
                            request.generation=clear_generation;
                            let summary=match crate::text_cache::clear(&crate::text_cache::Config::new(&data,false)){Ok(())=>"Saved document text cleared.".to_owned(),Err(error)=>format!("Cannot clear saved document text: {error}")};
                            if let Some((_,old))=&mut content_cache{*old=summary.clone();}else if request.content{content_cache=Some((vec![],summary.clone()));}
                            message=Some(summary);
                        },
                        Command::Search(next) => {
                            content_failures.clear();
                            if (request.content_locations!=next.content_locations || request.remember_document_text!=next.remember_document_text || request.exclusions!=next.exclusions)
                                && let Err(error)=crate::text_cache::maintain(&crate::text_cache::Config::new(&data,next.remember_document_text),&next.content_locations,&next.exclusions){eprintln!("Cannot maintain document cache: {error}");}
                            content_cache = None;
                            if !next.content && next.text.trim().is_empty() && next.largest.is_none() && let Some(folder)=next.scope.as_ref(){browse.revalidate(folder);}
                            if !request.same_view(&next) { recent_files.clear(); }
                            request = next;
                        },
                        Command::BrowseFinished(folder, revision, result) => { browse.finish(folder, revision, result); },
                        Command::BrowseSeeded(folder, result, rows) => browse.seed(folder, result, &rows),
                        Command::Changed => {changed.store(false, Ordering::Relaxed); cache_epoch=cache_epoch.wrapping_add(1);if let Some(folder)=&request.scope{browse.refresh(folder);}},
                        Command::IndexChanged => {changed.store(false, Ordering::Relaxed); cache_epoch=cache_epoch.wrapping_add(1);},
                        Command::Rebuild => { engine.rebuild(); },
                        Command::FilesRemoved(paths)=>{
                            content_cache=None;
                            // A set, not a scan per path: a large delete sends thousands.
                            let mut known:std::collections::HashSet<PathBuf>=removed_files.iter().map(|f|f.path.clone()).collect();
                            let mut parents=std::collections::HashSet::<PathBuf>::new();
                            for path in paths {
                                if known.insert(path.clone()){removed_files.push(Found{path:path.clone(),kind:0,size:0,mtime:0,score:0});}
                                // Each folder once, however many of its items went.
                                if let Some(parent)=path.parent()&&parents.insert(parent.to_path_buf()){
                                    browse.invalidate(parent);browse.refresh(parent);
                                    engine.refresh_parent(&path);
                                }
                            }
                        },
                        Command::FolderChanged(folder)=>{cache_epoch=cache_epoch.wrapping_add(1);browse.refresh(&folder);engine.refresh_parent(&folder.join(".seek-refresh"));},
                        Command::RefreshParents(paths)=>{if !paths.is_empty(){content_cache=None;}for path in paths{browse.invalidate(&path);engine.refresh_parent(&path.join(".seek-refresh"));}},
                        Command::HelperStatus=>{
                            match seek_engine::helper::user_sid().and_then(|sid|seek_engine::helper::service_present(&sid)) {Ok(installed)=>helper.installed=installed,Err(e)=>helper.message=Some(e.to_string())}
                        },
                        Command::HelperAction(install)=>{
                            if !helper.busy{
                                helper.busy=true;helper.message=Some("Waiting for administrator approval…".into());let reply=tx.clone();
                                thread::spawn(move ||{let _=reply.send(Command::HelperFinished(helper_action(install)));});
                            }
                        },
                        Command::HelperFinished(result)=>{
                            helper.busy=false;
                            helper.installed=seek_engine::helper::user_sid().and_then(|sid|seek_engine::helper::service_present(&sid)).unwrap_or(false);
                            helper.message=Some(match result{Ok(())=>if helper.installed{"Helper installed. Close and reopen Seek to enable fast indexing.".into()}else{"Helper removed. Standard indexing remains available.".into()},Err(e)=>e});
                        },
                        Command::OpenFinished(path, reveal, result) => {
                            #[cfg(feature = "benchmarks")]
                            crate::metrics::interaction("shell_dispatch", serde_json::json!({"path": path, "reveal": reveal, "accepted": result.is_ok()}));
                            if let Err(error) = result {
                                message = Some(error);
                            } else if !reveal {
                                engine.record_open(&path);
                                crate::media::record_open(&data, &path);
                                cache_epoch=cache_epoch.wrapping_add(1);
                            }
                        }
                        Command::Open(path, reveal) => match std::fs::metadata(&path) {
                            Ok(_) => {
                                // Launch off this thread: Windows' security check of a large
                                // download, or its prompt, must not stall searching.
                                let reply = tx.clone();
                                let target = path.clone();
                                crate::launch::open(path, reveal, move |result| {
                                    let _ = reply.send(Command::OpenFinished(target, reveal, result));
                                });
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                #[cfg(feature = "benchmarks")]
                                crate::metrics::interaction("stale_open", serde_json::json!({"path": path}));
                                engine.refresh_parent(&path);
                                content_cache = None;
                                message =
                                    Some("That file no longer exists. Updating results…".into());
                            }
                            Err(error) => message = Some(format!("Cannot open this file: {error}")),
                        },
                    }
                    match rx.try_recv() {
                        Ok(next) => command = Some(next),
                        Err(_) => break,
                    }
                }
                if only_trim {
                    continue;
                }
                let status = engine.status();
                let settled = status.ready && !status.catching_up;
                // Nobody sees the view: the window refreshes it when shown.
                // Until the first ready page is out, keep going (startup).
                if only_index_changed && hidden.load(Ordering::Relaxed) && shown_ready {
                    continue;
                }
                let was_settled = std::mem::replace(&mut last_settled, settled);
                // While catching up with a cached index already on screen, avoid
                // re-running full-drive All locations / Largest scans or re-sorting
                // open folders every 750ms; publish progress-only status updates
                // until catch-up finishes (or the user searches/navigates).
                if only_index_changed
                    && !settled
                    && shown_ready
                    && !request.content
                    && request.text.trim().is_empty()
                {
                    let _ = result_tx.try_send(Update {
                        all_total: None,
                        content_failures: vec![],
                        rows: vec![],
                        status: status.clone(),
                        generation: request.generation,
                        view: AnsweredView::of(&request),
                        message: None,
                        started: None,
                        native_input: false,
                        favorites: favorites.clone(),
                        roots: roots.clone(),
                        helper: helper.clone(),
                        children: Default::default(),
                        cache_epoch,
                        progress_only: true,
                    });
                    continue;
                }
                shown_ready |= status.ready;
                // Once settled, unrelated drive-wide OS/browser writes must not
                // re-scan a folder (LiveFolders already watches it directly) or
                // re-run a full-drive Largest scan.
                if only_index_changed
                    && settled
                    && was_settled
                    && !request.content
                    && ((request.text.trim().is_empty()
                        && request.largest.is_none()
                        && request.scope.is_some())
                        || request.largest.is_some())
                {
                    continue;
                }
                if status.ready && first_cached_search {
                    crate::metrics::phase("cached_search_started");
                }
                let work_started = Instant::now();
                let mut dates = std::collections::HashMap::new();
                let mut all_total=None;
                let mut rows = if !request.content && request.text.trim().is_empty() && request.largest.is_none() && let Some(folder)=request.scope.as_ref() {
                    // A direct folder listing is independent of a long catch-up index write lock.
                    // Keep its cached rows while a finite refresh validates this visit.
                    let probe=Instant::now();
                    let files=browse.get(folder,request.show_hidden,&request.exclusions);
                    let got_ms=probe.elapsed().as_secs_f64()*1000.;
                    match files {
                        Some(Ok(files))=>{
                            message=Some(if files.is_empty(){crate::browse::nothing_in(folder).into()}else{"Folder contents".into()});
                            // The cache's own rows, shared: nothing is built again.
                            let mut built=files;built.sort_unstable_by(|a,b|b.file.mtime.cmp(&a.file.mtime).then_with(|| a.file.path.as_os_str().cmp(b.file.path.as_os_str())));
                            let sorted_ms=probe.elapsed().as_secs_f64()*1000.;
                            let kept_ms=probe.elapsed().as_secs_f64()*1000.;
                            let rows=retain_browse_order(&recent_files,built);recent_files=rows.clone();
                            #[cfg(feature="benchmarks")]
                            crate::metrics::interaction("browse_stages", serde_json::json!({"before_ms":work_started.elapsed().as_secs_f64()*1000.-probe.elapsed().as_secs_f64()*1000.,"get_ms":got_ms,"sorted_ms":sorted_ms,"kept_ms":kept_ms,"rows_ms":probe.elapsed().as_secs_f64()*1000.}));
                            let _=(got_ms,sorted_ms,kept_ms);
                            rows
                        },
                        Some(Err(error))=>{message=Some(format!("Folder unavailable: {error}"));vec![]},
                        None=>{message=Some("Indexing this folder...".into());vec![]},
                    }
                } else if request.content {
                    if content_cache.is_none() {
                        let mut published_rows=0;
                        let report = crate::text_cache::policy(Some(crate::text_cache::Config::new(&data,request.remember_document_text)), || crate::content_catalog::search(&request.text, &request.content_locations, request.scope.as_deref(), &request.exclusions, request.show_hidden, generation.clone(), request.generation, &mut |partial| {
                            #[cfg(feature="benchmarks")]
                            crate::metrics::interaction("content_partial", serde_json::json!({"matches":partial.rows.len(),"checked":partial.checked,"elapsed_ms":request.started.map(|t|t.elapsed().as_secs_f64()*1000.)}));
                            use std::hash::{Hash, Hasher};
                            let mut signature=std::collections::hash_map::DefaultHasher::new();
                            for row in &partial.rows {row.file.path.hash(&mut signature);row.snippet.hash(&mut signature);}
                            let signature=signature.finish();
                            let progress_only=signature==published_rows;
                            let update=Update {
                                all_total:None,
                                content_failures: partial.failures.clone(),
                                rows: if progress_only {vec![]}else{partial.rows.clone()}, status: status.clone(), generation:request.generation, view:AnsweredView::of(&request),
                                message:Some(partial.message()),
                                started:request.started, native_input:request.native_input,
                                favorites:favorites.clone(), roots:roots.clone(), helper:helper.clone(),
                                children:Default::default(),cache_epoch,progress_only,
                            };
                            if progress_only {let _=result_tx.try_send(update);}else{let _=result_tx.force_send(update);published_rows=signature;}
                        }));
                        #[cfg(feature="benchmarks")]
                        crate::metrics::interaction("content_search", serde_json::json!({"checked":report.checked,"skipped":report.skipped,"errors":report.errors,"total":report.total,"finished":report.finished,"cancelled":report.cancelled,"elapsed_ms":report.elapsed_ms,"matches":report.rows.len(),"first_result_ms":report.first_result_ms,"formats":report.formats,"cache":report.cache,"first_failures":report.first_failures,"failures":report.failures,"retried":report.retried,"recovered":report.recovered}));
                        let summary = report.message();
                        content_failures = report.failures.clone();
                        content_cache = Some((report.rows, summary));
                    }
                    let (rows, summary) = content_cache.as_ref().unwrap();
                    message = Some(summary.clone());
                    rows.clone()
                } else if status.ready {
                    let parsed = Query::parse(
                        &request.text,
                        &std::env::var("USERPROFILE").unwrap_or_default(),
                    );
                    match parsed {
                        Ok(mut query) => {
                            query.limit = query.limit.min(200);
                            if !request.text.contains("limit:") {
                                query.limit = 200;
                            }
                            if query.scope.is_none() {
                                query.scope = request
                                    .scope
                                    .as_ref()
                                    .map(|s| seek_engine::paths::internal(s));
                            }
                            query.hide_hidden_system = !request.show_hidden;
                            query.excluded_paths = request.exclusions.iter().map(|p| {let mut root=seek_engine::paths::internal(p);while root.last()==Some(&b'/'){root.pop();}root}).collect();
                            query.cancellation = Some((generation.clone(), request.generation));
                            let search = if request.text.trim().is_empty() && request.scope.is_none() && request.largest.is_none() {
                                if let Some((offset, hidden, exclusions, total, files)) = &all_cache
                                    && *offset == request.all_offset
                                    && *hidden == request.show_hidden
                                    && *exclusions == request.exclusions
                                {
                                    let mut dates = std::collections::HashMap::new();
                                    // The cached page predates any delete since: leave
                                    // out what was deleted, as the fresh page below does.
                                    let removed = crate::file_changes::Removed::new(&removed_files.iter().map(|f| f.path.clone()).collect::<Vec<_>>());
                                    let _ = result_tx.force_send(Update {
                                        all_total: Some(*total),
                                        content_failures: vec![],
                                        rows: files
                                            .iter()
                                            .filter(|file| !removed.covers(&file.path))
                                            .cloned()
                                            .map(|file| Row::with_dates(file, &mut dates))
                                            .collect(),
                                        status: status.clone(),
                                        generation: request.generation, view: AnsweredView::of(&request),
                                        message: Some(format!("All locations · {total} items")),
                                        started: None,
                                        native_input: request.native_input,
                                        favorites: favorites.clone(),
                                        roots: roots.clone(),
                                        helper: helper.clone(),
                                        children: Default::default(),
                                        cache_epoch,
                                        progress_only: false,
                                    });
                                }
                                match engine.all_locations_page(&query,request.all_offset,500) {
                                    Ok((total,files))=>{
                                        all_cache = Some((request.all_offset, request.show_hidden, request.exclusions.clone(), total, files.clone()));
                                        all_total=Some(total);message=Some(format!("All locations · {total} items"));Some(Ok(files))},
                                    Err(error)=>Some(Err(error)),
                                }
                            }else if let Some(folders)=request.largest {
                                Some(Ok(engine.largest(&query,folders)))
                            }else if request.text.trim().is_empty() {
                                request.scope.as_ref().map(|folder| {
                                    #[cfg(feature = "benchmarks")]
                                    let mut files = {
                                        let queued_ms = request.started.map(|t| t.elapsed().as_secs_f64()*1000.);
                                        let (files, stages) = engine.profiled_children(folder, request.show_hidden, &request.exclusions);
                                        crate::metrics::interaction("browse_profile", serde_json::json!({"folder":folder.file_name().map(|n| n.to_string_lossy()),"queued_ms":queued_ms,"stages_ms":stages,"rows":files.len()}));
                                        files
                                    };
                                    #[cfg(not(feature = "benchmarks"))]
                                    let mut files = engine.children(folder, request.show_hidden, &request.exclusions);
                                    files.sort_unstable_by(|a, b| b.mtime.cmp(&a.mtime).then_with(|| a.path.as_os_str().cmp(b.path.as_os_str())));
                                    Ok(files)
                                })
                            } else { None };
                            // A folder outside every indexed location: walk it.
                            let search = search.or_else(|| {
                                let folder = request.scope.as_ref()?;
                                (!request.text.trim().is_empty() && !crate::file_changes::under_any(folder, &roots)).then(|| {
                                    let (files, stopped) = crate::browse::live_search(std::slice::from_ref(folder), &query);
                                    message = Some(if stopped { "This folder isn't indexed · searched part of it".into() } else { "This folder isn't indexed · searched it directly".into() });
                                    Ok(files)
                                })
                            });
                            match search.unwrap_or_else(|| {
                                last_search_at = Some(Instant::now());
                                engine.search(&query)
                            }) {
                                Ok(files) => {
                                    if request.text.trim().is_empty() && request.largest.is_none() && request.scope.is_some() {
                                        let rows = retain_browse_order(&recent_files, Row::reusing(&recent_files, files));
                                        recent_files = rows.clone();
                                        rows
                                    } else {
                                    recent_files.clear();
                                    files.into_iter().map(|file| {
                                        let mut row = Row::with_dates(file, &mut dates);
                                        if request.largest.is_some(){row.size=format!("≈ {}",if row.file.size>=1<<30{format!("{:.2} GB",row.file.size as f64/(1u64<<30)as f64)}else{format!("{:.1} KB",row.file.size as f64/1024.)});}
                                        row.highlights = crate::highlights::ranges(&row.name, &query);
                                        row
                                    }).collect()
                                    }
                                },
                                Err(error) => {
                                    message = Some(error);
                                    vec![]
                                }
                            }
                        }
                        Err(error) => {
                            message = Some(error);
                            vec![]
                        }
                    }
                } else if !request.content && request.text.trim().is_empty() && request.scope.is_none() && request.largest.is_none() {
                    message=Some("Recent files · indexing all locations...".into());
                    browse.recent(&startup_locations,request.show_hidden,&request.exclusions)
                } else if !request.content && !request.text.trim().is_empty() && request.largest.is_none() {
                    // The index is still being built: walk the folder, or the
                    // person's own folders for All locations, with the same matching.
                    match Query::parse(&request.text, &std::env::var("USERPROFILE").unwrap_or_default()) {
                        Ok(mut query) => {
                            query.limit = 200;
                            query.hide_hidden_system = !request.show_hidden;
                            query.excluded_paths = request.exclusions.iter().map(|p| seek_engine::paths::internal(p)).collect();
                            query.cancellation = Some((generation.clone(), request.generation));
                            let folders: Vec<PathBuf> = match &request.scope {
                                Some(folder) => vec![folder.clone()],
                                None => favorites.iter().map(|(_, f)| f.clone()).filter(|f| f.is_dir()).collect(),
                            };
                            let (files, _) = crate::browse::live_search(&folders, &query);
                            message = Some(if request.scope.is_some() { "Still indexing · searched this folder directly".into() } else { "Still indexing · showing matches from your folders".into() });
                            files.into_iter().map(|file| {
                                let mut row = Row::with_dates(file, &mut dates);
                                row.highlights = crate::highlights::ranges(&row.name, &query);
                                row
                            }).collect()
                        }
                        Err(error) => { message = Some(error); vec![] }
                    }
                } else {
                    message=Some("Indexing files...".into());
                    vec![]
                };
                #[cfg(feature="benchmarks")]
                if !request.content && request.text.trim().is_empty() && request.scope.is_some(){crate::metrics::interaction("folder_view",serde_json::json!({"scope":request.scope,"generation":request.generation,"rows":rows.len(),"message":message,"index_ready":status.ready}));}
                #[cfg(feature="benchmarks")]
                crate::metrics::interaction("search_work", serde_json::json!({"generation":request.generation,"elapsed_ms":work_started.elapsed().as_secs_f64()*1000.}));
                let _ = work_started;
                if generation.load(Ordering::Relaxed) != request.generation {
                    continue;
                }
                if status.ready && first_cached_search {
                    crate::metrics::phase("cached_rows_materialized");
                    first_cached_search = false;
                }
                let mut children:std::collections::HashMap<PathBuf,Vec<Row>>=if request.content {Default::default()} else {request.expanded.iter().map(|folder|{
                    // The index answers for folders it covers; a folder it
                    // doesn't (or hasn't reached yet) is read from disk, so the
                    // expand arrow shows what a double-click would.
                    let mut found=if engine.has_directory(folder){engine.children(folder,request.show_hidden,&request.exclusions)}else{vec![]};
                    if found.is_empty(){found=crate::browse::listing(folder,request.show_hidden,&request.exclusions).unwrap_or_default();}
                    (folder.clone(),found.into_iter().map(Row::new).collect())
                }).collect()};
                // Only retain a suppression while the index still has the deleted entry.
                // A same-path file recreated on disk is a new visible item, never hidden.
                removed_files.retain(|f|std::fs::symlink_metadata(&f.path).is_err_and(|e|e.kind()==std::io::ErrorKind::NotFound));
                let removed=crate::file_changes::Removed::new(&removed_files.iter().map(|f|f.path.clone()).collect::<Vec<_>>());
                if !removed.is_empty(){
                    rows.retain(|r|!removed.covers(&r.file.path));
                    for rows in children.values_mut(){rows.retain(|r|!removed.covers(&r.file.path));}
                }
                // Keep a suppression while the index still lists the entry. The query
                // must match any file: Query::default() has empty size/date ranges,
                // so it matched nothing and dropped every suppression at once,
                // letting deleted rows come back until the index caught up.
                removed_files=engine.refresh_results(&removed_files,&Query{size:(0,u64::MAX),mtime:(0,u32::MAX),..Query::default()});
                let progress_only=message.as_deref()==Some("Indexing this folder...");
                
                if result_tx
                    .force_send(Update {
                        all_total,
                        content_failures: if request.content {content_failures.clone()} else {vec![]},
                        rows,
                        status,
                        generation: request.generation,
                        view: AnsweredView::of(&request),
                        message,
                        started: request.started.take(),
                        native_input: request.native_input,
                        favorites: favorites.clone(),
                        roots: roots.clone(),
                        helper:helper.clone(),
                        children,
                        cache_epoch,progress_only,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .expect("start search worker");
    (backend, result_rx, worker)
}

/// A complete indexed folder listing already contains current metadata. Retain
/// surviving row positions by joining it once, rather than re-querying every
/// previous path and moving newly modified files to the top during scrolling.
/// A folder read again keeps the order it was shown in, so rows don't jump
/// while the person looks at them; what is new since (a finished download, a
/// file saved by another app) goes first, newest first, where it is seen,
/// and what is gone drops out. `files` comes newest first.
/// What browse ordering needs from a listed item: its path.
trait Listed {
    fn listed_path(&self) -> &std::ffi::OsStr;
}
impl Listed for Found {
    fn listed_path(&self) -> &std::ffi::OsStr {
        self.path.as_os_str()
    }
}
impl Listed for Row {
    fn listed_path(&self) -> &std::ffi::OsStr {
        self.file.path.as_os_str()
    }
}
fn retain_browse_order<T: Listed>(previous: &[T], files: Vec<T>) -> Vec<T> {
    // First visit, or nothing moved: the new order stands. Paths are keyed
    // by their raw bytes, far cheaper to hash than path components.
    if previous.is_empty()
        || (previous.len() == files.len()
            && previous.iter().zip(&files).all(|(a, b)| a.listed_path() == b.listed_path()))
    {
        return files;
    }
    let order: Vec<usize> = {
        let known: std::collections::HashSet<&std::ffi::OsStr> =
            previous.iter().map(|f| f.listed_path()).collect();
        let mut current: std::collections::HashMap<&std::ffi::OsStr, usize> =
            files.iter().enumerate().map(|(i, f)| (f.listed_path(), i)).collect();
        let mut order: Vec<usize> = files
            .iter()
            .enumerate()
            .filter(|(_, f)| !known.contains(f.listed_path()))
            .map(|(i, _)| i)
            .collect();
        for old in previous {
            if let Some(i) = current.remove(old.listed_path()) {
                order.push(i);
            }
        }
        order
    };
    let mut slots: Vec<Option<T>> = files.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}
fn helper_action(install: bool) -> Result<(), String> {
    use windows_sys::Win32::{System::Threading::*, UI::Shell::*};
    let sid = seek_engine::helper::user_sid().map_err(|e| e.to_string())?;
    let executable = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("seek-helper.exe");
    if !executable.is_file() {
        return Err("seek-helper.exe is missing beside Seek. Build the workspace first.".into());
    }
    let file = seek_engine::paths::extended(&seek_engine::paths::internal(&executable));
    let verb = seek_engine::helper::wide("runas");
    let args = seek_engine::helper::wide(&format!(
        "{} --sid {sid}",
        if install { "install" } else { "uninstall" }
    ));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of_val(&info) as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = args.as_ptr();
    info.nShow = 0;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = std::io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(1223) {
            "Administrator approval was cancelled. Standard indexing continues.".into()
        } else {
            format!("Cannot start helper installer: {error}")
        });
    }
    let process =
        unsafe { seek_engine::kernel::Handle::owned(info.hProcess) }.map_err(|e| e.to_string())?;
    unsafe {
        WaitForSingleObject(process.raw(), INFINITE);
    }
    let mut code = 0;
    if unsafe { GetExitCodeProcess(process.raw(), &mut code) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if code == 0 {
        Ok(())
    } else {
        Err(format!(
            "Helper setup failed (exit {code}). Run seek-helper {} in an administrator terminal for details.",
            if install { "install" } else { "uninstall" }
        ))
    }
}

/// A byte count as the Size column shows it.
pub fn size_text(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024. * 1024. * 1024.))
    }
}
impl Row {
    /// Whether two result lists show the same files with the same size,
    /// date and highlights, in the same order.
    pub fn same_rows(a: &[Row], b: &[Row]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                // Bytes, not Path's component-wise comparison: 100,000 of
                // those took most of a frame.
                std::sync::Arc::ptr_eq(&a.0, &b.0)
                    || (a.file.path.as_os_str() == b.file.path.as_os_str()
                        && a.file.size == b.file.size
                        && a.file.mtime == b.file.mtime
                        && a.file.kind == b.file.kind
                        && a.highlights == b.highlights
                        && a.snippet == b.snippet)
            })
    }
    /// Rows for `files`, sharing a row of `known` where it is the same file
    /// unchanged (path, size, date and kind): a folder listed again then
    /// holds one copy of its rows, the one the view already shows, rather
    /// than a second copy of every name, path and date. Only new or changed
    /// files get new rows. The order of `files` is kept.
    pub(crate) fn reusing(known: &[Row], files: Vec<Found>) -> Vec<Row> {
        fn same(row: &Row, file: &Found) -> bool {
            row.file.path.as_os_str() == file.path.as_os_str()
                && row.file.size == file.size
                && row.file.mtime == file.mtime
                && row.file.kind == file.kind
                && row.file.score == file.score
                && row.highlights.is_empty()
                && row.snippet.is_none()
        }
        if known.is_empty() {
            return Self::many(files);
        }
        // Most often nothing changed and the order is the same.
        if known.len() == files.len() && known.iter().zip(&files).all(|(row, file)| same(row, file)) {
            return known.to_vec();
        }
        let by_path: std::collections::HashMap<&std::ffi::OsStr, &Row> =
            known.iter().map(|row| (row.file.path.as_os_str(), row)).collect();
        let mut out: Vec<Option<Row>> = Vec::with_capacity(files.len());
        let mut fresh = Vec::new();
        let mut slots = Vec::new();
        for file in files {
            match by_path.get(file.path.as_os_str()) {
                Some(row) if same(row, &file) => out.push(Some((*row).clone())),
                _ => {
                    slots.push(out.len());
                    out.push(None);
                    fresh.push(file);
                }
            }
        }
        for (slot, row) in slots.into_iter().zip(Self::many(fresh)) {
            out[slot] = Some(row);
        }
        out.into_iter().flatten().collect()
    }
    /// Rows for many files at once, built on every core for a large folder.
    /// The order of `files` is kept.
    pub(crate) fn many(files: Vec<Found>) -> Vec<Row> {
        use rayon::prelude::*;
        if files.len() < 2_000 {
            let mut dates = std::collections::HashMap::new();
            return files.into_iter().map(|file| Row::with_dates(file, &mut dates)).collect();
        }
        files
            .into_par_iter()
            .with_min_len(1_024)
            .map_init(std::collections::HashMap::new, |dates, file| Row::with_dates(file, dates))
            .collect()
    }
    pub(crate) fn new(file: Found) -> Self {
        Self::with_date(file, None)
    }
    fn date(mtime: u32) -> Arc<str> {
        chrono::DateTime::from_timestamp(mtime as i64, 0)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%d %b %Y, %H:%M")
                    .to_string()
            })
            .unwrap_or_default()
            .into()
    }
    /// The folder's text, shared with the row made just before on this
    /// thread when it is in the same folder, as in a folder listing.
    fn folder_of(path: &std::path::Path) -> Arc<str> {
        thread_local! {
            static LAST: std::cell::RefCell<Option<Arc<str>>> = const { std::cell::RefCell::new(None) };
        }
        let text = path.parent().map(|p| p.to_string_lossy()).unwrap_or_default();
        LAST.with_borrow_mut(|last| match last {
            Some(shared) if **shared == *text => shared.clone(),
            _ => {
                let shared: Arc<str> = text.into();
                *last = Some(shared.clone());
                shared
            }
        })
    }
    pub(crate) fn with_dates(
        file: Found,
        dates: &mut std::collections::HashMap<u32, Arc<str>>,
    ) -> Self {
        if dates.len() >= 512 && !dates.contains_key(&file.mtime) {
            return Self::new(file);
        }
        let modified = dates
            .entry(file.mtime)
            .or_insert_with(|| Self::date(file.mtime))
            .clone();
        Self::with_date(file, Some(modified))
    }
    fn with_date(file: Found, modified: Option<Arc<str>>) -> Self {
        use std::os::windows::ffi::OsStrExt;
        let sort_name = seek_engine::paths::encode(
            &file
                .path
                .file_name()
                .unwrap_or(file.path.as_os_str())
                .encode_wide()
                .collect::<Vec<_>>(),
        );
        let name = file
            .path
            .file_name()
            .unwrap_or(file.path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let folder = Self::folder_of(&file.path);
        let modified = modified.unwrap_or_else(|| Self::date(file.mtime));
        let kind = if file.kind & 3 == seek_engine::walk::KIND_DIR {
            "Folder".into()
        } else if file.kind & 3 == seek_engine::walk::KIND_LINK {
            "Link / reparse point".into()
        } else {
            match file
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "txt" => "Text document".into(),
                "md" => "Markdown".into(),
                "pdf" => "PDF document".into(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "svg" => "Image".into(),
                "rs" | "py" | "js" | "ts" | "cpp" | "h" | "cs" => "Source code".into(),
                "zip" | "7z" | "rar" | "tar" | "gz" => "Archive".into(),
                "exe" | "msi" => "Application".into(),
                "doc" | "docx" => "Word document".into(),
                "xls" | "xlsx" => "Excel workbook".into(),
                "ppt" | "pptx" => "PowerPoint".into(),
                "" => "File".into(),
                ext => format!("{} file", ext.to_uppercase()).into(),
            }
        };
        let size = if file.kind & 3 == seek_engine::walk::KIND_DIR {
            "—".into()
        } else {
            size_text(file.size)
        };
        Self(std::sync::Arc::new(RowData {
            file,
            name,
            folder,
            modified,
            size,
            kind,
            highlights: vec![],
            sort_name,
            snippet: None,
        }))
    }
}

pub(crate) fn drives() -> Vec<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|letter| mask & (1 << letter) != 0)
        .map(|letter| PathBuf::from(format!("{}:\\", char::from(b'A' + letter))))
        .collect()
}
pub(crate) fn favorites() -> Vec<(String, PathBuf)> {
    seek_engine::places::favorites()
}
#[cfg(test)]
mod reuse_tests {
    use super::*;
    fn file(name: &str, size: u64) -> Found {
        Found { path: PathBuf::from(format!(r"C:\Folder\{name}")), kind: 0, size, mtime: 1_700_000_000, score: 0 }
    }
    #[test]
    fn a_folder_listed_again_shares_its_unchanged_rows() {
        let first = Row::many(vec![file("a.txt", 1), file("b.txt", 2), file("c.txt", 3)]);
        // The same files: every row is the one already held.
        let same = Row::reusing(&first, vec![file("a.txt", 1), file("b.txt", 2), file("c.txt", 3)]);
        assert!(first.iter().zip(&same).all(|(a, b)| Arc::ptr_eq(&a.0, &b.0)));
        // Read in another order, b changed and d new: a and c are shared,
        // b and d are new rows, and the new order is kept.
        let next = Row::reusing(&first, vec![file("c.txt", 3), file("d.txt", 4), file("b.txt", 5), file("a.txt", 1)]);
        let names: Vec<&str> = next.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["c.txt", "d.txt", "b.txt", "a.txt"]);
        assert!(Arc::ptr_eq(&next[0].0, &first[2].0));
        assert!(Arc::ptr_eq(&next[3].0, &first[0].0));
        assert!(!Arc::ptr_eq(&next[2].0, &first[1].0));
        assert_eq!(next[2].file.size, 5);
        // Rows of one folder hold its path once.
        assert!(Arc::ptr_eq(&first[0].folder, &first[1].folder));
        assert_eq!(&*first[0].folder, r"C:\Folder");
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn all_locations_reaches_full_pages_after_startup_and_preserves_totals_on_refresh() {
        use super::*;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("owned");
        std::fs::create_dir(&root).unwrap();
        for n in 0..1105 {
            std::fs::write(root.join(format!("file-{n:04}.txt")), b"owned").unwrap();
        }
        let (backend, updates, worker) = start(
            Some(root),
            temp.path().join("profile"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        let ask = |id, offset| {
            backend.generation.store(id, Ordering::Relaxed);
            backend
                .tx
                .send(Command::Search(Request {
                    generation: id,
                    all_offset: offset,
                    show_hidden: true,
                    ..Default::default()
                }))
                .unwrap();
            let began = Instant::now();
            loop {
                if let Ok(update) = updates.try_recv()
                    && update.generation == id
                    && update.status.ready
                    && !update.progress_only
                    && update.all_total.is_some()
                {
                    break update;
                }
                assert!(
                    began.elapsed().as_secs() < 10,
                    "All locations never supplied its indexed page total"
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        let first = ask(1, 0);
        let total = first.all_total.unwrap();
        assert!(total >= 1105);
        assert_eq!(first.rows.len(), 500);
        let second = ask(2, 500);
        assert_eq!(second.all_total, Some(total));
        assert_eq!(second.rows.len(), 500);
        let last = ask(3, 1000);
        assert_eq!(last.all_total, Some(total));
        assert_eq!(last.rows.len(), total - 1000);
        let unique = first
            .rows
            .iter()
            .chain(&second.rows)
            .chain(&last.rows)
            .map(|r| &r.file.path)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(unique.len(), total);
        let restored = ask(4, 0);
        assert_eq!(restored.all_total, Some(total));
        assert_eq!(restored.rows.len(), 500);
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    /// After a delete, the UI asks All locations again. The instant cached
    /// page it gets back first must not bring the deleted rows back.
    #[test]
    fn hidden_window_skips_index_refreshes_until_shown() {
        use super::*;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("owned");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("a.txt"), b"owned").unwrap();
        let (backend, updates, worker) = start(
            Some(root),
            temp.path().join("profile"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        backend.generation.store(1, Ordering::Relaxed);
        backend
            .tx
            .send(Command::Search(Request { generation: 1, show_hidden: true, ..Default::default() }))
            .unwrap();
        let began = Instant::now();
        let ready = || updates.try_recv().ok().filter(|u| u.status.ready && !u.progress_only && u.all_total.is_some());
        while ready().is_none() {
            assert!(began.elapsed().as_secs() < 10, "All locations never answered");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let quiet = |ms: u128| {
            let began = Instant::now();
            while began.elapsed().as_millis() < ms {
                if ready().is_some() {
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            true
        };
        assert!(quiet(300));
        backend.hidden.store(true, Ordering::Relaxed);
        for _ in 0..5 {
            backend.tx.send(Command::IndexChanged).unwrap();
        }
        assert!(quiet(600), "a hidden window's view was searched again");
        // Shown again: the window's one IndexChanged brings it up to date.
        backend.hidden.store(false, Ordering::Relaxed);
        backend.tx.send(Command::IndexChanged).unwrap();
        assert!(!quiet(3000), "the shown window never refreshed");
        // A real search still runs while hidden.
        backend.hidden.store(true, Ordering::Relaxed);
        backend.generation.store(2, Ordering::Relaxed);
        backend
            .tx
            .send(Command::Search(Request { generation: 2, text: "a".into(), show_hidden: true, ..Default::default() }))
            .unwrap();
        let began = Instant::now();
        loop {
            if updates.try_recv().is_ok_and(|u| u.generation == 2 && !u.progress_only) {
                break;
            }
            assert!(began.elapsed().as_secs() < 10, "a search typed while hidden never answered");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn all_locations_cached_page_never_returns_deleted_files() {
        use super::*;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("owned");
        std::fs::create_dir(&root).unwrap();
        for n in 0..40 {
            std::fs::write(root.join(format!("file-{n:04}.txt")), b"owned").unwrap();
        }
        let (backend, updates, worker) = start(
            Some(root),
            temp.path().join("profile"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        let search = |id| {
            backend.generation.store(id, Ordering::Relaxed);
            backend
                .tx
                .send(Command::Search(Request {
                    generation: id,
                    show_hidden: true,
                    ..Default::default()
                }))
                .unwrap();
        };
        search(1);
        let began = Instant::now();
        let first = loop {
            if let Ok(update) = updates.try_recv()
                && update.generation == 1
                && update.status.ready
                && !update.progress_only
                && update.all_total.is_some()
            {
                break update;
            }
            assert!(began.elapsed().as_secs() < 10, "All locations never answered");
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        let deleted: Vec<PathBuf> =
            first.rows.iter().map(|r| r.file.path.clone()).filter(|p| p.extension().is_some_and(|e| e == "txt")).take(5).collect();
        assert_eq!(deleted.len(), 5);
        for path in &deleted {
            std::fs::remove_file(path).unwrap();
        }
        backend.tx.send(Command::FilesRemoved(deleted.clone())).unwrap();
        search(2);
        // Every page sent for the new request, cached or fresh, must leave the
        // deleted files out.
        let began = Instant::now();
        let mut pages = 0;
        while began.elapsed().as_millis() < 1500 {
            if let Ok(update) = updates.try_recv()
                && update.generation == 2
                && !update.progress_only
            {
                pages += 1;
                for row in &update.rows {
                    assert!(
                        !deleted.contains(&row.file.path),
                        "deleted {} came back in All locations",
                        row.file.path.display()
                    );
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(pages > 0, "All locations never answered after the delete");
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    /// A folder view drops a large delete at once: the UI reports removals in
    /// batches as Windows confirms them and asks again after each, and no
    /// answer may bring a deleted file back or take long.
    #[test]
    fn folder_view_drops_large_deletes_in_batches() {
        use super::*;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("owned");
        let folder = root.join("Temp");
        std::fs::create_dir_all(&folder).unwrap();
        let mut deleted = vec![];
        for n in 0..3_000 {
            let path = folder.join(format!("item-{n:04}.tmp"));
            std::fs::write(&path, b"owned").unwrap();
            if n % 6 != 0 {
                deleted.push(path);
            }
        }
        let (backend, updates, worker) = start(
            Some(root),
            temp.path().join("profile"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        let search = |id| {
            backend.generation.store(id, Ordering::Relaxed);
            backend
                .tx
                .send(Command::Search(Request {
                    generation: id,
                    show_hidden: true,
                    scope: Some(folder.clone()),
                    ..Default::default()
                }))
                .unwrap();
        };
        let wait = |id| {
            let began = Instant::now();
            loop {
                if let Ok(update) = updates.try_recv()
                    && update.generation == id
                    && update.status.ready
                    && !update.progress_only
                {
                    break update;
                }
                assert!(began.elapsed().as_secs() < 20, "folder view never answered");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        search(1);
        let mut first = wait(1);
        while first.rows.len() < 3_000 {
            search(1);
            first = wait(1);
        }
        for path in &deleted {
            std::fs::remove_file(path).unwrap();
        }
        let gone: std::collections::HashSet<_> = deleted.iter().collect();
        let began = Instant::now();
        let mut id = 1;
        for batch in deleted.chunks(250) {
            id += 1;
            backend.tx.send(Command::FilesRemoved(batch.to_vec())).unwrap();
            search(id);
        }
        let last = wait(id);
        let elapsed = began.elapsed();
        assert!(
            last.rows.iter().all(|r| !gone.contains(&r.file.path)),
            "a deleted file came back"
        );
        assert_eq!(last.rows.len(), 500, "the 500 kept files remain");
        assert!(elapsed.as_secs() < 5, "took {elapsed:?}");
        println!("folder view settled {} deletions in {:.0} ms", deleted.len(), elapsed.as_secs_f64() * 1000.);
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    #[test]
    fn batch_dates_match_uncached_rows_and_bound_temporary_memory() {
        let mut dates = std::collections::HashMap::new();
        for mtime in (0..600).chain([1, 2, 1]) {
            let file = seek_engine::Found {
                path: r"D:\owned.txt".into(),
                kind: 0,
                size: 42,
                mtime,
                score: 3,
            };
            let cached = super::Row::with_dates(file.clone(), &mut dates);
            let direct = super::Row::new(file);
            assert_eq!(cached.modified, direct.modified);
            assert_eq!(cached.name, direct.name);
            assert_eq!(cached.size, direct.size);
        }
        assert_eq!(dates.len(), 512);
    }

    #[test]
    fn folder_rows_arrive_before_the_first_global_index_is_ready() {
        use super::*;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("files");
        let bulk = root.join("Bulk");
        std::fs::create_dir_all(&bulk).unwrap();
        for n in 0..10_000 {
            std::fs::create_dir(bulk.join(format!("d{n}"))).unwrap();
        }
        std::fs::write(root.join("marker.txt"), "owned").unwrap();
        let (backend, updates, worker) = start(
            Some(root.clone()),
            tmp.path().join("fresh-data"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        backend.generation.store(1, Ordering::Relaxed);
        let began = Instant::now();
        backend
            .tx
            .send(Command::Search(Request {
                scope: Some(root),
                show_hidden: true,
                generation: 1,
                ..Default::default()
            }))
            .unwrap();
        let mut loaded = None;
        while began.elapsed() < std::time::Duration::from_secs(10) {
            match updates.try_recv() {
                Ok(update) if update.generation == 1 && update.rows.len() == 2 => {
                    loaded = Some(update);
                    break;
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        }
        let elapsed = began.elapsed();
        backend.generation.store(2, Ordering::Relaxed);
        let all_began = Instant::now();
        backend
            .tx
            .send(Command::Search(Request {
                generation: 2,
                show_hidden: true,
                ..Default::default()
            }))
            .unwrap();
        let mut all = None;
        while all_began.elapsed().as_secs() < 5 {
            if let Ok(update) = updates.try_recv() {
                if update.generation == 2 && update.rows.iter().any(|r| r.name == "marker.txt") {
                    all = Some(update);
                    break;
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let all = all.expect("All locations must populate before the full scan finishes");
        assert!(!all.status.ready);
        assert!(
            all.message
                .as_deref()
                .unwrap()
                .contains("indexing all locations")
        );
        assert!(
            all.rows
                .iter()
                .all(|r| r.file.kind & 3 == seek_engine::walk::KIND_FILE)
        );
        println!(
            "All locations provisional rows: {:.3} ms, index_ready={}",
            all_began.elapsed().as_secs_f64() * 1000.,
            all.status.ready
        );
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
        let update = loaded.expect("folder metadata did not load");
        assert!(
            !update.status.ready,
            "test must cover a genuinely unfinished first index"
        );
        assert!(update.rows.iter().any(|r| r.name == "marker.txt"));
        eprintln!(
            "Task 1 fresh folder: {} rows, {:.3} ms, global_index_ready={}",
            update.rows.len(),
            elapsed.as_secs_f64() * 1000.,
            update.status.ready
        );
    }
    use super::*;
    #[test]
    fn content_results_refresh_after_a_file_operation_without_a_new_query() {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        std::fs::create_dir(&files).unwrap();
        std::fs::write(files.join("before.md"), "quartz body").unwrap();
        let (backend, updates, worker) = start(
            Some(files.clone()),
            temp.path().join("index"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        backend.generation.store(1, Ordering::Relaxed);
        backend
            .tx
            .send(Command::Search(Request {
                text: "quartz".into(),
                content: true,
                content_locations: vec![files.clone()],
                generation: 1,
                ..Default::default()
            }))
            .unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        let wait_for = |name: &str| {
            loop {
                assert!(Instant::now() < deadline, "Expected content row {name}");
                let Ok(update) = updates.try_recv() else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                };
                if update.rows.len() == 1 && update.rows[0].name == name {
                    break;
                }
            }
        };
        wait_for("before.md");
        std::fs::rename(files.join("before.md"), files.join("after.md")).unwrap();
        backend
            .tx
            .send(Command::RefreshParents(vec![files]))
            .unwrap();
        wait_for("after.md");
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    #[test]
    fn browsing_keeps_survivors_in_place_and_shows_new_files_first() {
        let file = |name: &str, size| Found {
            path: name.into(),
            kind: 0,
            size,
            mtime: size as u32,
            score: 0,
        };
        let old = vec![file("a", 1), file("b", 1), file("c", 1)];
        let current = vec![file("new", 3), file("c", 2), file("a", 1)];
        let rows = retain_browse_order(&old, current);
        assert_eq!(
            rows.iter()
                .map(|r| (r.path.to_str().unwrap(), r.size))
                .collect::<Vec<_>>(),
            // A new download is seen at once, at the top, not below the fold.
            [("new", 3), ("a", 1), ("c", 2)]
        );
        let request = Request {
            scope: Some("folder".into()),
            ..Default::default()
        };
        let mut expanded = request.clone();
        expanded.generation = 15;
        expanded.expanded.push("folder/child".into());
        assert!(
            request.same_view(&expanded),
            "Expansion must not reset browsing order or the viewport"
        );
        expanded.scope = Some("other".into());
        assert!(!request.same_view(&expanded));
    }
    #[test]
    fn confirmed_deletion_cannot_reappear_and_same_path_recreation_is_visible() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("files");
        std::fs::create_dir(&folder).unwrap();
        let deleted = folder.join("Owned.txt");
        let keep = folder.join("Keep.txt");
        std::fs::write(&deleted, "old").unwrap();
        std::fs::write(&keep, "untouched").unwrap();
        let (backend, updates, worker) = start(
            Some(folder.clone()),
            temp.path().join("index"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        let ask = |generation| {
            backend.generation.store(generation, Ordering::Relaxed);
            backend
                .tx
                .send(Command::Search(Request {
                    scope: Some(folder.clone()),
                    generation,
                    ..Default::default()
                }))
                .unwrap();
        };
        let wait = |generation, count| {
            let began = Instant::now();
            loop {
                match updates.try_recv() {
                    Ok(update) if update.generation == generation && !update.progress_only => {
                        if generation == 2 {
                            assert!(!update.rows.iter().any(|r| r.file.path == deleted));
                        }
                        if update.rows.len() == count {
                            break update.rows;
                        }
                    }
                    Ok(_) => {}
                    Err(async_channel::TryRecvError::Empty) => {
                        assert!(began.elapsed().as_secs() < 10, "folder update timed out");
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    Err(e) => panic!("{e}"),
                }
            }
        };
        ask(1);
        wait(1, 2);
        std::fs::remove_file(&deleted).unwrap();
        backend
            .tx
            .send(Command::FilesRemoved(vec![deleted.clone()]))
            .unwrap();
        ask(2);
        assert_eq!(wait(2, 1)[0].file.path, keep);
        std::fs::write(&deleted, "new replacement").unwrap();
        ask(3);
        let rows = wait(3, 2);
        let actual: std::collections::BTreeSet<_> = rows
            .iter()
            .map(|r| r.file.path.file_name().unwrap().to_owned())
            .collect();
        let expected = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(std::fs::read_to_string(&keep).unwrap(), "untouched");
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
    #[test]
    fn indexed_children_are_direct_complete_and_obey_visibility_and_exclusions() {
        use std::os::windows::ffi::OsStrExt;
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        let folder = files.join("Album 🦀");
        std::fs::create_dir_all(folder.join("nested/deeper")).unwrap();
        for i in 0..2048 {
            std::fs::write(folder.join(format!("item-{i:04}.txt")), b"x").unwrap();
        }
        std::fs::write(folder.join("nested/deeper/package.json"), b"{}").unwrap();
        let hidden = folder.join("hidden.txt");
        std::fs::write(&hidden, b"x").unwrap();
        let wide = hidden
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        assert_ne!(
            unsafe { SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN) },
            0
        );
        let engine = Engine::start_with_source(
            Options {
                dir: temp.path().join("index"),
                roots: vec![files],
            },
            seek_engine::SourceMode::Walker,
        )
        .unwrap();
        engine
            .wait_ready(std::time::Duration::from_secs(10))
            .unwrap();
        let children = engine.children(&folder, false, &[]);
        assert_eq!(children.len(), 2049);
        assert!(
            children
                .iter()
                .all(|r| r.path.parent() == Some(folder.as_path()))
        );
        assert_eq!(engine.children(&folder, true, &[]).len(), 2050);
        assert_eq!(
            engine
                .children(&folder, false, &[folder.join("nested")])
                .len(),
            2048
        );
        let case = PathBuf::from(folder.to_string_lossy().to_uppercase());
        assert_eq!(engine.children(&case, false, &[]).len(), 2049);
        let mut query = Query::parse("ext:txt", "").unwrap();
        query.excluded_paths = vec![seek_engine::paths::internal(&folder)];
        assert!(engine.search(&query).unwrap().is_empty());
        std::fs::rename(folder.join("item-0000.txt"), folder.join("renamed.txt")).unwrap();
        engine.refresh_parent(&folder.join("renamed.txt"));
        let timeout = Instant::now();
        loop {
            let children = engine.children(&folder, false, &[]);
            if children
                .iter()
                .any(|r| r.path.file_name().unwrap() == "renamed.txt")
            {
                assert_eq!(children.len(), 2049);
                assert!(
                    !children
                        .iter()
                        .any(|r| r.path.file_name().unwrap() == "item-0000.txt")
                );
                break;
            }
            assert!(timeout.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[test]
    fn sidebar_shows_folders_and_package_search_respects_the_selected_subtree() {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        let pictures = files.join("Pictures");
        std::fs::create_dir_all(pictures.join("album/deeper")).unwrap();
        std::fs::create_dir_all(files.join("Documents/project")).unwrap();
        let inside = pictures.join("album/deeper/package.json");
        let outside = files.join("Documents/project/package.json");
        for path in [&inside, &outside] {
            std::fs::write(path, b"{}").unwrap();
        }
        for i in 0..240 {
            std::fs::write(pictures.join(format!("photo-{i:04}.txt")), b"photo").unwrap();
        }
        let (backend, updates, worker) = start(
            Some(files),
            temp.path().join("index"),
            seek_engine::SourceMode::Walker,
            vec![],
        );
        let ask = |text: &str, scope: Option<PathBuf>, id: u64| {
            backend.generation.store(id, Ordering::Relaxed);
            backend
                .tx
                .send(Command::Search(Request {
                    text: text.into(),
                    scope,
                    generation: id,
                    ..Default::default()
                }))
                .unwrap();
            loop {
                let update = updates.recv_blocking().unwrap();
                assert!(update.status.error.is_none(), "{:?}", update.status.error);
                if update.status.ready && update.generation == id && !update.progress_only {
                    break update.rows;
                }
            }
        };
        let browse = ask("", Some(pictures.clone()), 1);
        assert!(
            browse
                .iter()
                .any(|r| r.name == "album" && r.file.kind & 3 == seek_engine::walk::KIND_DIR)
        );
        assert_eq!(
            browse.len(),
            241,
            "Folder browsing must not use the 200-hit search cap"
        );
        assert!(
            browse
                .iter()
                .all(|r| r.file.path.parent() == Some(pictures.as_path()))
        );
        assert!(!browse.iter().any(|r| r.file.path == inside));
        assert!(!browse.iter().any(|r| r.file.path == outside));
        let all = ask("package.json", None, 2);
        assert_eq!(all.len(), 2);
        let scoped = ask("package.json", Some(pictures), 3);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].file.path, inside);
        backend.tx.send(Command::Stop).unwrap();
        worker.join().unwrap();
    }
}
#[cfg(test)]
mod answered_view {
    use super::AnsweredView;
    use std::path::{Path, PathBuf};
    #[test]
    fn rows_only_land_in_the_view_they_answer() {
        let downloads = AnsweredView {
            scope: Some(PathBuf::from(r"C:\Users\me\Downloads")),
            text: String::new(),
            content: false,
        };
        // Same folder, any letter case: taken.
        assert!(downloads.matches(Some(Path::new(r"c:\users\me\downloads")), "  ", false));
        // A search inside files, another folder, a query or All locations: refused.
        assert!(!downloads.matches(Some(Path::new(r"C:\Users\me\Downloads")), "", true));
        assert!(!downloads.matches(Some(Path::new(r"C:\Users\me\Documents")), "", false));
        assert!(!downloads.matches(Some(Path::new(r"C:\Users\me\Downloads")), "pdf", false));
        assert!(!downloads.matches(None, "", false));
    }
}
