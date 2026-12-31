//! Storage overview (Phase 9.1), shown in place of the file list: free space,
//! the drive as one band by kind, and the largest folders and files. All
//! numbers come from the index (seek_engine Engine::storage), never a walk of
//! the disk; measuring is bounded and says why it stopped.
use super::*;
use super::interface::thousands;
use seek_engine::live::storage::{CATEGORIES, Storage};
use gpui_component::menu::DropdownMenu;
use std::sync::atomic::AtomicBool;

pub(super) struct StoragePage {
    /// The drive being shown, and the folder drilled into (the drive itself
    /// at first).
    pub(super) drive: PathBuf,
    pub(super) scope: PathBuf,
    /// Cached drive list so scrolling Storage doesn't invoke 26 Win32
    /// `GetDriveTypeW` syscalls on every render frame.
    drives: Vec<PathBuf>,
    report: Option<Storage>,
    measuring: bool,
    cancel: Arc<AtomicBool>,
    generation: u64,
    /// Animation keys: only advance when the drive or scope changes (or when
    /// category data first arrives), never on background refreshes or retries
    /// (which previously replayed the bar entrance every 2 seconds).
    drive_anim: u64,
    bar_anim: u64,
    /// The page's scroll, and whether to bring Find duplicates (at the
    /// bottom) into view once the measurement has laid the page out.
    scroll: ScrollHandle,
    reveal_duplicates: bool,
    /// The kind pointed at, on the band or in its key.
    lit: Option<usize>,
    /// Lists opened past their first rows.
    all_folders: bool,
    all_files: bool,
    /// A search started from Jump: show its results when they arrive.
    reveal_results: bool,
    _task: Task<()>,
}

/// Rows a list shows before "Show more".
const ROWS: usize = 8;
/// How long one measurement may run before it reports what it has.
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Formats byte sizes to match Windows File Explorer (`StrFormatByteSizeEx`
/// binary 1024-based units, truncated to three significant digits: e.g.
/// `475 GB`, `87.8 GB`, `5.00 GB`, `488 KB`, `512 B`).
pub(super) fn human(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: &[(u64, &str)] = &[
        (1u64 << 40, "TB"),
        (1u64 << 30, "GB"),
        (1u64 << 20, "MB"),
        (1u64 << 10, "KB"),
    ];
    for &(unit, suffix) in UNITS {
        // Promote at 1000 of the previous unit (e.g. 1023 MB -> 0.99 GB),
        // matching Windows Explorer's three-significant-digit display.
        if bytes >= (unit / 1024) * 1000 {
            let whole = bytes / unit;
            return if whole >= 100 {
                format!("{whole} {suffix}")
            } else if whole >= 10 {
                let tenths = ((bytes as u128 * 10) / unit as u128) as u64;
                format!("{}.{} {suffix}", tenths / 10, tenths % 10)
            } else {
                let hundredths = ((bytes as u128 * 100) / unit as u128) as u64;
                format!("{}.{:02} {suffix}", hundredths / 100, hundredths % 100)
            };
        }
    }
    format!("{bytes} B")
}

fn cluster_size(root: &std::path::Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    let mut root = root.to_path_buf();
    if !root.to_string_lossy().ends_with('\\') {
        root.push("");
    }
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut sectors, mut bytes, mut free, mut total) = (0u32, 0u32, 0u32, 0u32);
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceW(
            wide.as_ptr(),
            &mut sectors,
            &mut bytes,
            &mut free,
            &mut total,
        )
    } != 0;
    if ok && sectors > 0 && bytes > 0 {
        sectors as u64 * bytes as u64
    } else {
        4096
    }
}

/// What a tool on this page says before it has run: its icon, what it does in
/// a line, and nothing else.
pub(super) fn invitation(icon: &'static str, title: &'static str, text: String, p: crate::appearance::Palette) -> Div {
    use crate::tokens::*;
    div()
        .px_4()
        .py(px(18.))
        .flex()
        .items_center()
        .gap(px(14.))
        .child(
            div()
                .size(px(40.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(11.))
                .map(|d| if p.glass.on { crate::liquid::raised(d, &p.glass) } else { d.bg(p.text.opacity(0.06)) })
                .child(Icon::empty().path(icon).size(px(19.)).text_color(p.accent)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().text_size(TEXT_BODY).line_height(px(19.)).font_weight(FontWeight::MEDIUM).child(title))
                .child(div().text_size(TEXT_SMALL).line_height(px(17.)).text_color(p.muted).child(text)),
        )
}

/// Where a file is, short enough to read: the last folders of its path, from
/// the person's own folder where it is inside it.
pub(super) fn trail(folder: &std::path::Path) -> String {
    let text = folder.to_string_lossy();
    let plain = PathBuf::from(text.trim_start_matches(r"\\?\"));
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let inside = home.as_deref().and_then(|home| plain.strip_prefix(home).ok());
    let parts: Vec<String> = match inside {
        Some(rest) if rest.as_os_str().is_empty() => return "Your folder".into(),
        Some(rest) => rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect(),
        None => plain
            .components()
            .filter(|c| !matches!(c, std::path::Component::RootDir))
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect(),
    };
    if parts.len() > 3 {
        format!("… › {}", parts[parts.len() - 3..].join(" › "))
    } else {
        parts.join(" › ")
    }
}

/// A share for the legend that never reads 0% for something that is there.
fn percent(share: f64) -> String {
    if share >= 100. || share == 0. {
        format!("{share:.0}%")
    } else if share >= 1. {
        // Rounded down, so a kind beside others never claims all of it.
        format!("{}%", (share.floor() as u32).max(1))
    } else if share >= 0.1 {
        format!("{share:.1}%")
    } else {
        "<0.1%".into()
    }
}

/// Normalized lowercase path key for `Seek::storage_cache`.
fn cache_key(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

fn report_has_data(report: &Storage) -> bool {
    report.stopped.is_none() && (report.files > 0 || !report.children.is_empty())
}

impl Seek {
    /// Pre-warm the default drive's Storage report once the index is ready so
    /// opening the Storage tab renders "By kind" and largest folders instantly.
    pub(super) fn prewarm_storage(&mut self, cx: &mut Context<Self>) {
        if self.storage_warm_started || self.roots.is_empty() {
            return;
        }
        if crate::backend::ENGINE.get().is_none() {
            return;
        }
        let Some(drive) = self
            .ordered_locations()
            .into_iter()
            .next()
            .or_else(|| self.roots.first().cloned())
        else {
            return;
        };
        let key = cache_key(&drive);
        if self.storage_cache.contains_key(&key) {
            self.storage_warm_started = true;
            return;
        }
        self.storage_warm_started = true;
        let drive_bg = drive.clone();
        let job = cx.background_executor().spawn(async move {
            let engine = crate::backend::ENGINE.get()?;
            let cancel = AtomicBool::new(false);
            Some(engine.storage(
                &drive_bg,
                cluster_size(&drive_bg),
                std::time::Instant::now() + DEADLINE,
                &cancel,
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Some(report) if report_has_data(&report) => {
                        this.storage_cache.insert(key.clone(), report.clone());
                        if let Some(page) = &mut this.storage_page
                            && cache_key(&page.scope) == key
                            && page.report.as_ref().is_none_or(|r| !report_has_data(r))
                        {
                            page.report = Some(report);
                            cx.notify();
                        }
                    }
                    _ => {
                        // Index wasn't populated yet; allow a later update to warm it.
                        this.storage_warm_started = false;
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn open_storage(&mut self, drive: Option<PathBuf>, cx: &mut Context<Self>) {
        let Some(drive) = drive
            .or_else(|| self.ordered_locations().into_iter().next())
            .or_else(|| self.roots.first().cloned())
        else {
            self.message = Some("No locations are indexed yet.".into());
            cx.notify();
            return;
        };
        self.close_worktrees();
        self.view_motion = self.view_motion.wrapping_add(1);
        let cached = self.storage_cache.get(&cache_key(&drive)).cloned();
        self.storage_page = Some(StoragePage {
            drive: drive.clone(),
            scope: drive.clone(),
            drives: drives(),
            report: cached,
            measuring: false,
            cancel: Arc::new(AtomicBool::new(false)),
            generation: 0,
            drive_anim: 1,
            bar_anim: 1,
            scroll: ScrollHandle::new(),
            reveal_duplicates: false,
            reveal_results: false,
            lit: None,
            all_folders: false,
            all_files: false,
            _task: Task::ready(()),
        });
        self.refresh_capacity(cx);
        self.measure_storage(drive, cx);
        self.sync_cleanup_on_storage_open(cx);
    }

    /// Storage with Find duplicates in view, already searching the folder in
    /// view (or everywhere) for identical files or similar pictures: what
    /// Jump's Find duplicates and Find similar images do.
    pub(super) fn open_find_duplicates(&mut self, similar: bool, cx: &mut Context<Self>) {
        let folder = self.scope.clone();
        self.open_storage(None, cx);
        self.duplicates.similar_mode = similar;
        if similar {
            self.find_similar(folder, cx);
        } else {
            self.find_duplicates(folder, cx);
        }
        if let Some(page) = &mut self.storage_page {
            page.reveal_duplicates = true;
            page.reveal_results = true;
            page.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    /// Duplicates or similar pictures have been found: when the search came
    /// from Jump, scroll down to the results (once).
    pub(super) fn reveal_found(&mut self) {
        if let Some(page) = &mut self.storage_page
            && std::mem::take(&mut page.reveal_results)
        {
            page.scroll.scroll_to_bottom();
        }
    }

    pub(super) fn close_storage(&mut self) {
        self.this_pc = None;
        if let Some(page) = self.storage_page.take() {
            page.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Measures the page's folder again (after a cleanup freed space).
    pub(super) fn measure_storage_again(&mut self, scope: PathBuf, cx: &mut Context<Self>) {
        self.measure_storage(scope, cx);
    }

    fn measure_storage(&mut self, scope: PathBuf, cx: &mut Context<Self>) {
        let cached_for_scope = self.storage_cache.get(&cache_key(&scope)).cloned();
        let Some(page) = &mut self.storage_page else {
            return;
        };
        page.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        page.cancel = cancel.clone();
        let scope_changed = !page
            .scope
            .as_os_str()
            .eq_ignore_ascii_case(scope.as_os_str());
        if scope_changed {
            page.bar_anim += 1;
            page.report = cached_for_scope;
        } else if page.report.is_none() {
            page.report = cached_for_scope;
        }
        page.scope = scope.clone();
        page.measuring = true;
        page.generation += 1;
        let generation = page.generation;
        let drive = page.drive.clone();
        let job = cx.background_executor().spawn(async move {
            let Some(engine) = crate::backend::ENGINE.get() else {
                return Storage {
                    stopped: Some("The index is still loading".into()),
                    ..Default::default()
                };
            };
            engine.storage(
                &scope,
                cluster_size(&drive),
                std::time::Instant::now() + DEADLINE,
                &cancel,
            )
        });
        page._task = cx.spawn(async move |this, cx| {
            let report = job.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = &mut this.storage_page
                    && page.generation == generation
                {
                    // The index is still loading or hasn't reached this
                    // folder (after an update or on first start): measure
                    // again shortly instead of stopping at a blank page.
                    let indexed = crate::file_changes::under_any(&page.scope, &this.roots);
                    let mut report = report;
                    if !indexed && report.stopped.as_deref() == Some("This folder isn't in the index yet") {
                        report.stopped = Some("Not indexed · add it in Settings > Locations to see what uses space".into());
                    }
                    let waiting = indexed
                        && report.stopped.as_deref().is_some_and(|why| {
                            why == "The index is still loading" || why == "This folder isn't in the index yet"
                        });
                    // Keep the previous valid report for the same scope while
                    // waiting for an index update so the folder list never
                    // blanks out to "No folders here".
                    let had_data = page.report.as_ref().is_some_and(report_has_data);
                    let now_has_data = report_has_data(&report);
                    if now_has_data {
                        let key = cache_key(&page.scope);
                        if this.storage_cache.len() >= 32 && !this.storage_cache.contains_key(&key)
                        {
                            let drive_key = cache_key(&page.drive);
                            this.storage_cache.retain(|k, _| k == &drive_key);
                        }
                        this.storage_cache.insert(key, report.clone());
                    }
                    if !had_data && now_has_data {
                        page.bar_anim += 1;
                    }
                    if !(waiting && had_data) {
                        page.report = Some(report);
                    }
                    page.measuring = false;
                    if std::mem::take(&mut page.reveal_duplicates) {
                        page.scroll.scroll_to_bottom();
                    }
                    if waiting {
                        let scope = page.scope.clone();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.storage_page.as_ref().is_some_and(|p| p.generation == generation) {
                                    this.measure_storage(scope, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    /// Sends one of the largest files to the Recycle Bin, with the usual Undo.
    fn recycle_large_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.files_pending;
        self.run_file_op(crate::file_ops::Operation::Recycle { paths: vec![path.clone()] }, window, cx);
        if self.files_pending == before {
            return;
        }
        // Off the lists now; the next measurement has the new sizes.
        for report in self
            .storage_page
            .iter_mut()
            .filter_map(|page| page.report.as_mut())
            .chain(self.storage_cache.values_mut())
        {
            report.largest.retain(|(p, _)| *p != path);
        }
        self.cleanup_changed(cx);
        cx.notify();
    }

    pub(super) fn storage_view(
        &self,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::tokens::*;
        let Some(page) = &self.storage_page else {
            return div().into_any_element();
        };
        let capacity = self.places.capacity.get(&page.drive).cloned();
        let report = page.report.clone().unwrap_or_default();
        let at_drive = page.scope == page.drive;
        // Header: title, the drive picker, and the measuring line.
        let owner = cx.entity().downgrade();
        // Every drive on the PC (cached when Storage opened), and any other indexed location.
        let mut roots = page.drives.clone();
        for root in &self.roots {
            if !roots.iter().any(|r| r.as_os_str().eq_ignore_ascii_case(root.as_os_str())) {
                roots.push(root.clone());
            }
        }
        let drive_name = page.drive.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let picker = super::settings_view::choice_control("storage-drive", drive_name.clone(), p, cx)
            .h(button_height())
            .w(px(180.))
            .dropdown_menu(move |menu, window, _| {
                let mut menu = super::daily::menu_style(menu, window);
                for root in &roots {
                    let owner = owner.clone();
                    let chosen = root.clone();
                    menu = menu.item(
                        gpui_component::menu::PopupMenuItem::new(
                            root.to_string_lossy().trim_start_matches(r"\\?\").to_string(),
                        )
                        .on_click(move |_, _, cx| {
                            let chosen = chosen.clone();
                            let _ = owner.update(cx, |this, cx| this.open_storage(Some(chosen), cx));
                        }),
                    );
                }
                menu
            });
        let has_measured_data = report_has_data(&report);
        let status = if page.measuring && !has_measured_data {
            "Measuring…".to_string()
        } else if let Some(reason) = &report.stopped {
            match reason.as_str() {
                "The index is still loading" | "This folder isn't in the index yet" => {
                    "Waiting for the index; this fills in by itself".to_string()
                }
                _ => reason.clone(),
            }
        } else {
            format!(
                "{} files · {} · {} on disk",
                thousands(report.files as usize),
                human(report.bytes),
                human(report.on_disk)
            )
        };
        // One band: the drive by kind with its free space, or, inside a
        // folder, that folder's own contents.
        let measured: u64 = report.categories.iter().map(|(b, _)| *b).sum();
        let mut kinds: Vec<(usize, u64)> =
            report.categories.iter().enumerate().map(|(i, (bytes, _))| (i, *bytes)).collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1));
        let drive = capacity.as_ref().filter(|_| at_drive);
        let (used, whole) = match drive {
            Some(c) => (c.total.saturating_sub(c.free), c.total),
            None => (measured, measured),
        };
        // What the ticked cleanup frees at once on this drive.
        let frees = if at_drive { self.cleanup_frees(&page.drive) } else { 0 };
        let stretches = super::storage_chart::stretches(&kinds, used, whole);
        let colors = crate::appearance::kind_colors(&self.preferences.palette, p.text.l > 0.5);
        let lit = page.lit;
        let hover = |kind: usize| {
            cx.listener(move |this: &mut Self, over: &bool, _, cx| {
                if let Some(page) = &mut this.storage_page {
                    let next = if *over { Some(kind) } else { page.lit.filter(|lit| *lit != kind) };
                    if next != page.lit {
                        page.lit = next;
                        cx.notify();
                    }
                }
            })
        };
        // The band's stretches answer the pointer like the key does.
        let mut spots = div().absolute().inset_0();
        for stretch in &stretches {
            if let Some(kind) = stretch.kind {
                let (bytes, files) = report.categories[kind];
                spots = spots.child(
                    div()
                        .id(("storage-stretch", kind))
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(relative(stretch.from))
                        .w(relative(stretch.to - stretch.from))
                        .on_hover(hover(kind))
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(format!(
                                "{} · {} · {} files",
                                CATEGORIES[kind],
                                human(bytes),
                                thousands(files as usize)
                            ))
                            .build(window, cx)
                        }),
                );
            }
        }
        let back = frees as f32 / whole.max(1) as f32;
        let band = div()
            .relative()
            .w_full()
            .h(px(super::storage_chart::HEIGHT))
            .child(if self.motion_enabled {
                div()
                    .size_full()
                    .with_animation(
                        SharedString::from(format!("storage-band-{}-{}", page.drive_anim, page.bar_anim)),
                        crate::motion::enter(),
                        move |d, t| d.child(super::storage_chart::band(stretches.clone(), back, lit, t, colors, p)),
                    )
                    .into_any_element()
            } else {
                super::storage_chart::band(stretches.clone(), back, lit, 1., colors, p).into_any_element()
            })
            .child(spots);
        let mut legend = div().w_full().grid().grid_cols(3).gap_x_4().gap_y(px(2.));
        for (kind, bytes) in kinds.iter().copied().filter(|(_, bytes)| *bytes > 0) {
            let files = report.categories[kind].1;
            let share = bytes as f64 * 100. / measured.max(1) as f64;
            let dimmed = lit.is_some_and(|lit| lit != kind);
            legend = legend.child(
                div()
                    .id(("storage-category", kind))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(RADIUS_ROW)
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .text_size(TEXT_SMALL)
                    .when(lit == Some(kind), |d| d.bg(p.hover))
                    .when(dimmed, |d| d.opacity(0.55))
                    .on_hover(hover(kind))
                    .child(
                        div()
                            .size(px(11.))
                            .flex_shrink_0()
                            .rounded(px(3.5))
                            .bg(super::storage_chart::paint(colors[kind])),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(CATEGORIES[kind]))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(FONT_MONO)
                            .text_color(p.muted)
                            .child(format!("{} · {}", human(bytes), percent(share))),
                    )
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(format!("{} files", thousands(files as usize)))
                            .build(window, cx)
                    }),
            );
        }
        let summary = div()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .rounded(RADIUS_CARD)
            .border_1()
            .border_color(p.text.opacity(0.1))
            .bg(p.settings_card)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .justify_between()
                    .gap_x_4()
                    .gap_y_1()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_3()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(TEXT_TITLE)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(match drive {
                                        Some(c) => format!("{} free of {}", human(c.free), human(c.total)),
                                        None => human(report.bytes),
                                    }),
                            )
                            .when_some(drive, |d, c| {
                                let used = c.total.saturating_sub(c.free);
                                d.child(
                                    div()
                                        .text_size(TEXT_SMALL)
                                        .text_color(p.muted)
                                        .child(format!(
                                            "{} used · {:.0}%",
                                            human(used),
                                            used as f64 * 100. / c.total.max(1) as f64
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(TEXT_SMALL)
                            .text_color(p.muted)
                            .child(status),
                    ),
            )
            .child(band)
            .when(frees > 0, |d| {
                d.child(
                    div()
                        .text_size(TEXT_SMALL)
                        .text_color(p.muted)
                        .child(format!("Hatched: the {} your ticked cleanup below gives back", human(frees))),
                )
            })
            .when(measured > 0, |d| d.child(legend));
        // Where we are: the drive, then each folder drilled into.
        let mut crumbs = div().flex().items_center().gap_1().text_size(TEXT_SMALL);
        let mut walk = page.drive.clone();
        // Compared without case: the index and the sidebar may spell the
        // same drive differently.
        let lower = |p: &std::path::Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        let at_top = lower(&page.scope) == lower(&page.drive);
        let rest: Vec<String> = if at_top {
            vec![]
        } else {
            match lower(&page.scope).strip_prefix(lower(&page.drive)) {
                Ok(r) => {
                    // Take the real spelling from the scope's own tail.
                    let n = r.components().count();
                    let all: Vec<String> = page
                        .scope
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    all[all.len().saturating_sub(n)..].to_vec()
                }
                Err(_) => vec![page.scope.to_string_lossy().into_owned()],
            }
        };
        let mut parts = vec![(page.drive.clone(), drive_name.clone())];
        let outside = !at_top && rest.len() == 1 && PathBuf::from(&rest[0]).is_absolute();
        for part in rest {
            walk = if outside { PathBuf::from(&part) } else { walk.join(&part) };
            parts.push((walk.clone(), part));
        }
        let last = parts.len() - 1;
        for (index, (path, label)) in parts.into_iter().enumerate() {
            if index > 0 {
                crumbs = crumbs.child(div().text_color(p.muted).child("›"));
            }
            crumbs = crumbs.child(
                div()
                    .id(("storage-crumb", index))
                    .px_1()
                    .rounded(px(4.))
                    .when(index == last, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(index != last, |d| {
                        d.text_color(p.muted)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(p.text))
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.measure_storage(path.clone(), cx)
                    })),
            );
        }
        let title = |label: &'static str| {
            div()
                .h(crate::tokens::button_height())
                .px(px(10.))
                .flex()
                .items_center()
                .text_size(TEXT_BODY)
                .font_weight(FontWeight::MEDIUM)
                .child(label)
        };
        // A list's row: its share of the largest one is a wash behind it.
        let row = |id: ElementId, share: f32| {
            div()
                .id(id)
                .group("storage-row")
                .relative()
                .h(px(44.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(RADIUS_CONTROL)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(2.))
                        .bottom(px(2.))
                        .w(relative(share.clamp(0., 1.)))
                        .min_w(px(2.))
                        .rounded(RADIUS_CONTROL)
                        .bg(p.accent.opacity(0.10)),
                )
        };
        let amount = |bytes: u64| {
            div()
                .flex_shrink_0()
                .font_family(FONT_MONO)
                .text_size(TEXT_SMALL)
                .text_color(p.muted)
                .child(human(bytes))
        };
        let name_of = |path: &std::path::Path| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned())
        };
        let more = |id: &'static str, open: bool, rest: usize| {
            super::settings_view::control(
                id,
                if open { "Show fewer".to_string() } else { format!("Show {rest} more") },
                p,
                cx,
            )
            .h(button_height())
            .mt_1()
        };
        let nothing = |text: String| {
            div()
                .h(px(88.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(TEXT_SMALL)
                .text_color(p.muted)
                .child(text)
        };
        let waiting = matches!(
            report.stopped.as_deref(),
            Some("The index is still loading" | "This folder isn't in the index yet")
        );
        let empty = |what: &str| {
            if page.measuring || waiting {
                format!("Measuring {what}…")
            } else {
                match &report.stopped {
                    Some(reason) => reason.clone(),
                    None => format!("No {what} here"),
                }
            }
        };
        let folder_count = report.children.len().min(40);
        let shown = if page.all_folders { folder_count } else { folder_count.min(ROWS) };
        let largest = report.children.first().map_or(1, |(_, b)| (*b).max(1));
        let mut folders = div().flex().flex_col();
        for (index, (path, bytes)) in report.children.iter().take(shown).enumerate() {
            let target = path.clone();
            let open = path.clone();
            folders = folders.child(
                row(("storage-folder", index).into(), *bytes as f32 / largest as f32)
                    .child(img(self.atlas.get(crate::icons::Kind::Folder)).size(px(20.)))
                    .child(div().flex_1().min_w_0().truncate().text_size(TEXT_BODY).child(name_of(path)))
                    .child(amount(*bytes))
                    .on_click(cx.listener(move |this, _, _, cx| this.measure_storage(target.clone(), cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            this.close_storage();
                            this.scope_to(Some(open.clone()), window, cx);
                        }),
                    )
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new("Click to look inside · right-click to open")
                            .build(window, cx)
                    }),
            );
        }
        if folder_count == 0 {
            folders = folders.child(nothing(empty("folders")));
        }
        if !at_top && report.here > 0 {
            folders = folders.child(
                div()
                    .h(px(34.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(TEXT_SMALL)
                    .text_color(p.muted)
                    .child("Files directly in this folder")
                    .child(div().font_family(FONT_MONO).child(human(report.here))),
            );
        }
        if folder_count > ROWS {
            folders = folders.child(
                more("storage-all-folders", page.all_folders, folder_count - ROWS).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(page) = &mut this.storage_page {
                            page.all_folders = !page.all_folders;
                            cx.notify();
                        }
                    }),
                ),
            );
        }
        let file_count = report.largest.len();
        let shown = if page.all_files { file_count } else { file_count.min(ROWS) };
        let largest = report.largest.first().map_or(1, |(_, b)| (*b).max(1));
        let busy = self.files_pending != 0;
        let mut files = div().flex().flex_col();
        for (index, (path, bytes)) in report.largest.iter().take(shown).enumerate() {
            let name = name_of(path);
            let target = path.clone();
            let recycled = path.clone();
            // Where it is, from the folder being looked at.
            let folder = path.parent().map_or_else(String::new, |parent| {
                let parent = parent.to_string_lossy().trim_start_matches(r"\\?\").to_string();
                let scope = page.scope.to_string_lossy().trim_start_matches(r"\\?\").trim_end_matches('\\').to_string();
                match parent.get(scope.len()..) {
                    Some(rest) if parent[..scope.len()].eq_ignore_ascii_case(&scope) => {
                        let rest = rest.trim_matches('\\');
                        if rest.is_empty() { "In this folder".into() } else { rest.replace('\\', " › ") }
                    }
                    _ => parent,
                }
            });
            let icon = crate::icons::type_icon(path, false)
                .unwrap_or_else(|| self.atlas.get(crate::icons::kind(path, false)));
            files = files.child(
                row(("storage-file", index).into(), *bytes as f32 / largest as f32)
                    .child(img(icon).size(px(20.)).flex_shrink_0().object_fit(ObjectFit::Contain))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(TEXT_BODY).line_height(px(18.)).child(name.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(TEXT_CAPTION)
                                    .line_height(px(15.))
                                    .text_color(p.muted)
                                    .child(folder),
                            ),
                    )
                    .child(
                        div()
                            .id(("storage-recycle", index))
                            .role(Role::Button)
                            .aria_label(format!("Move {name} to the Recycle Bin"))
                            .invisible()
                            .group_hover("storage-row", |d| d.visible())
                            .size(px(26.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .text_color(p.muted)
                            .when(!busy, |d| d.hover(move |s| s.bg(p.text.opacity(0.1)).text_color(p.text)))
                            .child(Icon::empty().path("icons/trash.svg").size(px(15.)))
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new("Move to Recycle Bin").build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.recycle_large_file(recycled.clone(), window, cx);
                            })),
                    )
                    .child(amount(*bytes))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_storage();
                        this.show_in_folder(target.clone(), window, cx);
                    }))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new("Show in its folder").build(window, cx)
                    }),
            );
        }
        if file_count == 0 {
            files = files.child(nothing(empty("files")));
        }
        if file_count > ROWS {
            files = files.child(
                more("storage-all-files", page.all_files, file_count - ROWS).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(page) = &mut this.storage_page {
                            page.all_files = !page.all_files;
                            cx.notify();
                        }
                    }),
                ),
            );
        }
        // Side by side where they fit, one above the other in a narrow window.
        let column = |label: &'static str, list: Div| {
            div()
                .flex_1()
                .min_w(px(330.))
                .flex()
                .flex_col()
                .gap_1()
                .child(title(label))
                .child(
                    div()
                        .p(px(6.))
                        .rounded(RADIUS_CARD)
                        .border_1()
                        .border_color(p.text.opacity(0.1))
                        .bg(p.settings_card)
                        .child(list),
                )
        };
        let folders = div()
            .flex()
            .flex_col()
            .gap_1()
            .when(!at_top, |d| {
                let drive = page.drive.clone();
                let up = page
                    .scope
                    .parent()
                    .filter(|parent| parent.starts_with(&page.drive) && parent != &page.drive.as_path())
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or(drive);
                d.child(
                    div().px_1().flex().items_center().justify_between().child(crumbs).child(
                        super::settings_view::control("storage-back", "Back", p, cx)
                            .h(button_height())
                            .on_click(cx.listener(move |this, _, _, cx| this.measure_storage(up.clone(), cx))),
                    ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .child(column("Largest folders", folders))
                    .child(column("Largest files", files)),
            );
        let return_tip = format!("Back to {} (Alt+Left / Esc)", self.return_folder_label());
        let clear_bar = self.cleanup_bar(p, cx);
        let floating = clear_bar.is_some();
        let page_view = div()
            .id("storage-page")
            .track_focus(&self.page_focus)
            .role(Role::Region)
            .aria_label("Storage")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&page.scroll)
            .child(
                div()
                    .w_full()
                    .px_4()
                    .py_6()
                    .flex()
                    .items_start()
                    .justify_center()
                    .gap_3()
                    .child(
                        div()
                            .id("storage-return")
                            .role(Role::Button)
                            .aria_label("Back to previous folder")
                            .flex_shrink_0()
                            .size(px(32.))
                            .rounded(RADIUS_CONTROL)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .map(|d| crate::liquid::pressable(d, crate::liquid::Pane::Plain, p))
                            .tooltip(move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(return_tip.clone())
                                    .build(window, cx)
                            })
                            .child(
                                Icon::new(gpui_component_assets::IconName::ChevronLeft)
                                    .size(px(16.)),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_tool_pages(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(880.))
                            .flex()
                            .flex_col()
                            .gap_6()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(TEXT_PAGE)
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Storage"),
                                    )
                                    .child(picker),
                            )
                            .child(summary)
                            .child(folders)
                            .children(self.cleanup_section(p, cx))
                            .child(self.duplicates_section(p, cx)),
                    )
                    .child(div().w(px(32.)).flex_shrink_0()),
            )
            // Room for the last row above the floating bar.
            .when(floating, |d| d.child(div().h(px(72.)).flex_shrink_0()));
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .child(page_view)
            .children(clear_bar)
            .into_any_element()
    }
}

/// The PC's drives with something in them: fixed, removable and network.
fn drives() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|root| {
            let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
            // 2 removable, 3 fixed, 4 network.
            matches!(unsafe { GetDriveTypeW(wide.as_ptr()) }, 2..=4)
        })
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{cache_key, human};
    use std::path::Path;

    #[test]
    fn human_matches_windows_explorer_binary_sizes() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1023), "1023 B");
        assert_eq!(human(1024), "1.00 KB");
        assert_eq!(human(500_000), "488 KB");
        assert_eq!(human(1_072_693_248), "0.99 GB");
        assert_eq!(human(1_073_741_824), "1.00 GB");
        assert_eq!(human(5_368_709_120), "5.00 GB");
        assert_eq!(human(91_176_579_072), "84.9 GB");
        assert_eq!(human(510_844_203_008), "475 GB");
        assert_eq!(human(2u64 << 40), "2.00 TB");
    }

    #[test]
    fn cache_key_normalizes_case_slashes_and_verbatim_prefix() {
        assert_eq!(cache_key(Path::new(r"C:\")), cache_key(Path::new(r"\\?\c:\")));
        assert_eq!(
            cache_key(Path::new(r"C:\Users\Demo\")),
            cache_key(Path::new(r"c:\users\demo"))
        );
    }
}
