use crate::backend::{Backend, Command, Request, Row, Update};
use crate::{
    icons::Atlas,
    media,
    settings::{Appearance, Settings, Store, View},
};
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui_component::{
    Disableable, Icon, Root, Sizable,
    button::{Button, ButtonVariants},
    input::{InlineToken, Input, InputContent, InputEvent, InputState},
    table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
};
use seek_engine::Status;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use std::{path::PathBuf, sync::atomic::Ordering};
#[path = "agents_view.rs"]
mod agents_view;
#[path = "batch_rename_view.rs"]
mod batch_rename_view;
#[path = "columns.rs"]
mod columns;
#[path = "command_palette.rs"]
mod command_palette;
#[path = "daily.rs"]
mod daily;
#[path = "doc_pane.rs"]
mod doc_pane;
#[path = "drag_preview.rs"]
mod drag_preview;
#[path = "drag_split.rs"]
mod drag_split;
#[path = "enlarged_preview.rs"]
mod enlarged_preview;
#[path = "glass_view.rs"]
mod glass_view;
#[path = "shelf.rs"]
mod shelf;
#[path = "layout_editor.rs"]
mod layout_editor;
#[path = "info_resize.rs"]
mod info_resize;
#[path = "icon_view_options.rs"]
mod icon_view_options;
#[path = "image_tools_view.rs"]
mod image_tools_view;
#[path = "pdf_tools_view.rs"]
mod pdf_tools_view;
#[path = "inspector_view.rs"]
mod inspector_view;
#[path = "interface.rs"]
mod interface;
#[path = "operation_history_view.rs"]
mod operation_history_view;
#[path = "organize_view.rs"]
mod organize_view;
#[path = "live_folders.rs"]
mod live_folders;
#[path = "panes.rs"]
mod panes;
#[path = "picture_edit_view.rs"]
mod picture_edit_view;
#[path = "video_edit_view.rs"]
mod video_edit_view;
#[path = "permanent_delete.rs"]
mod permanent_delete;
#[path = "unlock_view.rs"]
mod unlock_view;
#[path = "places_view.rs"]
mod places_view;
#[path = "preview_controls.rs"]
mod preview_controls;
#[path = "rename_advanced_view.rs"]
mod rename_advanced_view;
#[path = "related.rs"]
mod related;
#[path = "saved_commands_view.rs"]
mod saved_commands_view;
#[path = "search_help.rs"]
mod search_help;
#[path = "search_view.rs"]
mod search_view;
#[path = "settings_view.rs"]
mod settings_view;
#[path = "sidebar_view.rs"]
mod sidebar_view;
#[path = "selection_actions.rs"]
mod selection_actions;
#[path = "ask_view.rs"]
mod ask_view;
#[path = "tab_groups.rs"]
mod tab_groups;
#[path = "transfer_view.rs"]
mod transfer_view;
#[path = "storage_chart.rs"]
mod storage_chart;
#[path = "network_view.rs"]
mod network_view;
#[path = "storage_view.rs"]
mod storage_view;
#[path = "this_pc_view.rs"]
mod this_pc_view;
#[path = "cleanup_view.rs"]
mod cleanup_view;
#[path = "duplicates_view.rs"]
mod duplicates_view;
#[path = "similar_view.rs"]
mod similar_view;
#[path = "tabs.rs"]
mod tabs;
#[path = "pick.rs"]
pub(crate) mod pick;
#[path = "worktrees_view.rs"]
mod worktrees_view;
#[path = "text_reader.rs"]
mod text_reader;
#[path = "updating.rs"]
mod updating;
/// The glass and background sliders, in this order: window opacity,
/// sidebar opacity, opacity behind files, opacity in empty folders, hue,
/// saturation, darkness.
pub(crate) const SLIDERS: usize = 10;
pub(crate) const SLIDER_LABELS: [&str; SLIDERS] = [
    "Window opacity",
    "Sidebar opacity",
    "Behind files",
    "In empty folders",
    "Hue",
    "Saturation",
    "Darkness",
    "Drag hover",
    "Intensity",
    "Glass effect",
];
fn slider_range(index: usize) -> (f32, f32) {
    match index {
        2 => (0., 30.),
        3 => (0., 80.),
        4 => (0., 359.),
        6 => (0., 30.),
        7 => (200., 2000.),
        _ => (0., 100.),
    }
}
fn slider_value(s: &crate::settings::Settings, index: usize) -> u16 {
    match index {
        0 => s.glass_opacity as u16,
        1 => s.sidebar_opacity as u16,
        2 => s.background_opacity as u16,
        3 => s.background_empty_opacity as u16,
        4 => s.shell_hue,
        5 => s.shell_saturation as u16,
        7 => s.drag_hover_ms,
        8 => s.palette_intensity as u16,
        9 => s.glass_strength as u16,
        _ => s.shell_lightness as u16,
    }
}
fn set_slider(s: &mut crate::settings::Settings, index: usize, value: u16) {
    let byte = value.min(255) as u8;
    match index {
        0 => s.glass_opacity = byte,
        1 => s.sidebar_opacity = byte,
        2 => s.background_opacity = byte.min(30),
        3 => s.background_empty_opacity = byte.min(80),
        4 => s.shell_hue = value.min(359),
        5 => s.shell_saturation = byte.min(100),
        // Steps of 50 ms, so the slider lands on round numbers.
        7 => s.drag_hover_ms = (value.clamp(200, 2000) + 25) / 50 * 50,
        8 => s.palette_intensity = byte.min(100),
        9 => s.glass_strength = byte.min(100),
        _ => s.shell_lightness = byte.min(30),
    }
}
gpui::actions!(
    seek,
    [
        NewTab,
        ReopenTab,
        CloseTab,
        NextTab,
        PreviousTab,
        ExpandFolder,
        CollapseFolder,
        CopyFiles,
        CutFiles,
        PasteFiles,
        CopyPath,
        RenameFile,
        PanImageLeft,
        PanImageRight,
        PanImageUp,
        PanImageDown,
        UndoFile,
        RedoFile,
        RecycleFiles,
        DeletePermanently,
        SplitRight,
        SplitDown,
        ClosePane,
        NextPane,
        PreviousPane,
        CopyToOtherPane,
        MoveToOtherPane,
        NewFolder,
        ToggleSidebar,
        ShowInFolder
    ]
);

fn keep_scroll_anchor(
    handle: &UniformListScrollHandle,
    old: usize,
    new: usize,
    row_height: Pixels,
) {
    let state = handle.0.borrow();
    if state.deferred_scroll_to_item.is_none() && old != new {
        let mut offset = state.base_handle.offset();
        offset.y += row_height * (old as f32 - new as f32);
        state.base_handle.set_offset(offset);
    }
}
impl Seek {
    /// The grid line holding row `index`: in Photos each month starts a line.
    pub(crate) fn grid_line(&self, index: usize) -> usize {
        match &self.photo_lines {
            Some((_, lines)) if self.view == View::Photos => lines.line_of(index),
            _ => index / self.grid_columns.max(1),
        }
    }
    /// The row above or below `index` in the grid on screen.
    fn grid_vertical(&self, index: usize, down: bool) -> Option<usize> {
        match &self.photo_lines {
            Some((_, lines)) if self.view == View::Photos => {
                let line = lines.line_of(index);
                let column = index - lines.rows(line).start;
                let next = if down { line + 1 } else { line.checked_sub(1)? };
                let rows = lines.rows(next);
                (!rows.is_empty()).then(|| (rows.start + column).min(rows.end - 1))
            }
            _ => None,
        }
    }
    /// The first row of grid line `line`.
    fn grid_line_start(&self, line: usize) -> usize {
        match &self.photo_lines {
            Some((_, lines)) if self.view == View::Photos => lines.rows(line).start,
            _ => line * self.grid_columns,
        }
    }
}

fn scroll_top(handle: &UniformListScrollHandle, row_height: Pixels) -> usize {
    let state = handle.0.borrow();
    // (half a pixel of slack: a list scrolled to a row reads a hair short of
    // it, which floored to the row before)
    (((-state.base_handle.offset().y + px(0.5)) / row_height.max(px(1.))).max(0.)).floor() as usize
}
pub struct Startup {
    pub session: Result<Option<crate::pane_layout::Session>, String>,
    /// The restored folder's rows, read while the window was being made.
    pub initial_rows: async_channel::Receiver<(PathBuf, Vec<Row>)>,
    pub backend: Backend,
    pub updates: async_channel::Receiver<Update>,
    pub remembered: crate::window_state::Remembered,
    pub preferences: Settings,
    pub store: Store,
    pub atlas: Atlas,
    pub shell_atlas_rx: async_channel::Receiver<Atlas>,
    pub media: media::Worker,
    pub media_updates: async_channel::Receiver<media::Reply>,
    /// Folders to open in a new tab ("Open in Seek" from Explorer).
    pub open_requests: async_channel::Receiver<PathBuf>,
    /// Other apps' Open and Save dialogs (their pipe, and whether Seek was
    /// started for it).
    pub pick_requests: async_channel::Receiver<(String, bool)>,
}

struct Rows {
    /// The user sorted by a column header since the folder opened.
    sort_touched: bool,
    empty_message: String,
    columns: Vec<Column>,
    layout_key: Option<(u32, bool, bool)>,
    rows: Arc<Vec<Row>>,
    sort: Option<(usize, ColumnSort)>,
    query: String,
    content: bool,
    preferences: Settings,
    atlas: Atlas,
    cache: Arc<Mutex<media::Cache>>,
    media: media::Worker,
    visible: Arc<Mutex<std::collections::HashSet<media::Key>>>,
    extra: Arc<Mutex<std::collections::HashSet<media::Key>>>,
    base_rows: Arc<Vec<Row>>,
    children: std::collections::HashMap<PathBuf, Vec<Row>>,
    expanded: std::collections::HashSet<PathBuf>,
    depths: Vec<usize>,
    selection: Option<PathBuf>,
    selected_many: std::collections::HashSet<PathBuf>,
    selection_anchor: Option<PathBuf>,
    drag_paths: Arc<Vec<PathBuf>>,
    /// A press on a multi-selected row, collapsed to that row on release
    /// unless the press became a drag.
    pending_collapse: Option<usize>,
    owner: WeakEntity<Seek>,
    visible_range: std::ops::Range<usize>,
    /// Last folder toggled in List view for smooth child row cascade animation.
    tree_motion: Option<(PathBuf, bool, u64)>,
    /// Folder currently playing its collapse exit animation before removing children.
    tree_collapsing: Option<(PathBuf, u64)>,
    tree_motion_gen: u64,
    /// How each row stands against the other pane, while comparing.
    compare: Arc<crate::compare::Marks>,
    /// Git status of the folder's files (git_status.rs).
    git: Arc<crate::git_status::Marks>,
    /// Photos view: only pictures and videos, newest first.
    photos: bool,
    /// Icons view of a folder: its own items only, not the list's opened tree.
    flat: bool,
    /// Photos view: only this year, or this month of it.
    pub(super) photo_period: Option<(i32, Option<u32>)>,
    /// While another app's Open or Save dialog is open here: its chosen
    /// file type ("*.txt;*.md"); other files are hidden, folders stay.
    pub(super) pick_types: Option<String>,
}
impl Rows {
    fn refresh_media(&self) {
        let keys = self
            .rows
            .iter()
            .skip(self.visible_range.start)
            .take(self.visible_range.len())
            .filter(|row| {
                interface::needs_shell(row)
                    && interface::thumbnail_allowed(row, &self.preferences)
                    && row.file.kind & 3 != seek_engine::walk::KIND_DIR
            })
            .map(|row| media::Key::new(row, 32, false))
            .collect();
        *self.visible.lock().unwrap() = keys;
        interface::request_media(&self.media, &self.visible, &self.extra, &self.cache);
    }
    /// Whether this right-click shows Windows' menu: the setting, flipped
    /// while Shift is held.
    fn windows_menu(&self, window: &Window) -> bool {
        self.preferences.windows_context_menu != window.modifiers().shift
    }
    /// The files a row's menu acts on: the selection if the row is in it.
    fn menu_selection(&self, i: usize) -> Vec<PathBuf> {
        let Some(row) = self.rows.get(i) else {
            return vec![];
        };
        if self.selected_many.contains(&row.file.path) {
            self.rows
                .iter()
                .filter(|row| self.selected_many.contains(&row.file.path))
                .map(|row| row.file.path.clone())
                .collect()
        } else {
            vec![row.file.path.clone()]
        }
    }
    fn sorted(&mut self) {
        let _profile = crate::metrics::span("sort_rows");
        // The Icons view shows a folder's own items, never an opened tree.
        let flat = std::collections::HashSet::new();
        let (rows, depths) = crate::tree::flatten(
            &self.base_rows,
            &mut self.children,
            if self.flat { &flat } else { &self.expanded },
            self.sort,
        );
        if self.photos {
            let mut media: Vec<Row> = self
                .base_rows
                .iter()
                .filter(|row| is_photo(row))
                .cloned()
                .collect();
            media.sort_by(|a, b| b.file.mtime.cmp(&a.file.mtime).then_with(|| a.name.cmp(&b.name)));
            if let Some(period) = self.photo_period {
                media.retain(|row| crate::photo_months::within(row.file.mtime, period));
            }
            self.depths = vec![0; media.len()];
            self.rows = Arc::new(media);
            return;
        }
        if let Some(spec) = &self.pick_types {
            let (rows, depths): (Vec<Row>, Vec<usize>) = rows
                .into_iter()
                .zip(depths)
                .filter(|(row, _)| {
                    row.file.kind & 3 == seek_engine::walk::KIND_DIR
                        || seek_dialog::proto::matches(spec, &row.name)
                })
                .unzip();
            self.rows = Arc::new(rows);
            self.depths = depths;
            return;
        }
        self.rows = Arc::new(rows);
        self.depths = depths;
    }
}
/// A picture or video: what the Photos view shows.
pub(super) fn is_photo(row: &Row) -> bool {
    row.file.kind & 3 != seek_engine::walk::KIND_DIR
        && matches!(
            crate::icons::kind(&row.file.path, false),
            crate::icons::Kind::Image | crate::icons::Kind::Video
        )
}
/// A small tag beside a name while panes are compared.
fn compare_badge(mark: crate::compare::Mark, p: crate::appearance::Palette) -> AnyElement {
    use crate::compare::Mark;
    let (text, fill) = match mark {
        Mark::OnlyHere => (p.accent, p.accent.opacity(0.16)),
        Mark::Newer => (p.text, p.accent.opacity(0.10)),
        Mark::Older | Mark::Differs => (p.muted, p.text.opacity(0.06)),
    };
    div()
        .flex_none()
        .px(px(6.))
        .h(px(18.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(fill)
        .text_color(text)
        .text_size(px(11.))
        .line_height(px(18.))
        .child(mark.label())
        .into_any_element()
}

/// A row's Git state as the colour of its name, as code editors show it:
/// amber changed, sage new or staged, coral in conflict; a folder holding
/// changes is a quieter amber, so the files themselves stand out.
fn git_mark(git: &crate::git_status::Marks, row: &Row, p: crate::appearance::Palette) -> Option<Hsla> {
    use crate::git_status::Mark;
    let folder = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
    match git.mark(&row.file.path) {
        Some(Mark::Changed) => Some(git_shade(GIT_CHANGED, p, 0.18)),
        Some(Mark::Staged | Mark::New) => Some(git_shade(GIT_ADDED, p, 0.18)),
        Some(Mark::Conflict) => Some(git_shade(GIT_CONFLICT, p, 0.12)),
        None if folder => git.inside(&row.file.path).map(|_| git_shade(GIT_CHANGED, p, 0.45)),
        None => None,
    }
}

/// Git colours for (light, dark) themes: softer than the stock kind tints,
/// readable on both, and told apart by lightness as well as hue.
const GIT_CHANGED: (u32, u32) = (0xa4600c, 0xe6ae62);
const GIT_ADDED: (u32, u32) = (0x2b7a4b, 0x8ccba2);
const GIT_CONFLICT: (u32, u32) = (0xb3343d, 0xf08c8a);

/// A Git colour drawn a share of the way toward the palette's own text
/// colour, so it carries each preset's warmth or coolness.
fn git_shade(base: (u32, u32), p: crate::appearance::Palette, toward_text: f32) -> Hsla {
    let dark = p.text.l > 0.5;
    let base = gpui::Rgba::from(Hsla::from(rgb(if dark { base.1 } else { base.0 })));
    let text = gpui::Rgba::from(p.text);
    let t = toward_text.clamp(0., 1.);
    let mix = |a: f32, b: f32| a + (b - a) * t;
    Hsla::from(gpui::Rgba {
        r: mix(base.r, text.r),
        g: mix(base.g, text.g),
        b: mix(base.b, text.b),
        a: 1.,
    })
}

/// Rows a benchmark trace records: enough to check order, never 100,000.
#[cfg(feature = "benchmarks")]
const TRACE_ROWS: usize = 2_000;
/// Most folders measured for one listing, and how long all of them may take.
const FOLDER_SIZE_LIMIT: usize = 2_000;
const FOLDER_SIZE_BUDGET: std::time::Duration = std::time::Duration::from_millis(1_500);
/// A measured total is reused this long before the folder is measured again.
const FOLDER_SIZE_FRESH: std::time::Duration = std::time::Duration::from_secs(30);

/// Fills folder rows' Size from measured totals (and their sort key).
fn apply_folder_sizes(
    rows: &mut [Row],
    sizes: &std::collections::HashMap<PathBuf, (u64, Instant)>,
) -> bool {
    let mut changed = false;
    for row in rows {
        if row.file.kind & 3 == seek_engine::walk::KIND_DIR
            && let Some((bytes, _)) = sizes.get(&row.file.path)
            && (row.file.size != *bytes || row.size == "—")
        {
            row.file.size = *bytes;
            row.size = crate::backend::size_text(*bytes);
            changed = true;
        }
    }
    changed
}

impl Seek {
    /// A folder's total size from the index: known from its listing, or
    /// measured now in the background (the panel redraws when it is in).
    pub(super) fn folder_total(&mut self, path: &std::path::Path, cx: &mut Context<Self>) -> Option<u64> {
        if let Some((bytes, _)) = self.folder_sizes.get(path) {
            return Some(*bytes);
        }
        if self.folder_total_pending.as_deref() == Some(path) {
            return None;
        }
        let engine = crate::backend::ENGINE.get()?;
        self.folder_total_pending = Some(path.to_path_buf());
        let target = path.to_path_buf();
        let measured = cx.background_spawn(async move {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            engine.subtree_bytes(&target, deadline, &cancel)
        });
        let path = path.to_path_buf();
        self.folder_total_task = cx.spawn(async move |this, cx| {
            let bytes = measured.await;
            let _ = this.update(cx, |this, cx| {
                this.folder_sizes.insert(path, (bytes, Instant::now()));
                this.folder_total_pending = None;
                cx.notify();
            });
        });
        None
    }
    /// Reads the folder's Git status off the UI thread and marks its rows.
    /// A folder outside any repository costs one look for `.git` up the path.
    fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let folder = self.scope.clone().filter(|_| self.largest.is_none());
        let Some(folder) = folder else {
            if !self.table.read(cx).delegate().git.is_empty() {
                self.table.update(cx, |table, cx| {
                    table.delegate_mut().git = Default::default();
                    table.refresh(cx);
                });
            }
            self.git_checked = None;
            return;
        };
        // Changes in a folder arrive in bursts: one read in a second and a half is enough.
        if let Some((last, at)) = &self.git_checked
            && *last == folder
            && at.elapsed() < std::time::Duration::from_millis(1500)
        {
            return;
        }
        self.git_checked = Some((folder.clone(), Instant::now()));
        let read = cx.background_spawn({
            let folder = folder.clone();
            async move { crate::git_status::read(&folder) }
        });
        self.git_task = cx.spawn(async move |this, cx| {
            let marks = read.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                if this.scope.as_ref() != Some(&folder) {
                    return;
                }
                this.table.update(cx, |table, cx| {
                    let data = table.delegate_mut();
                    if marks.is_empty() && data.git.is_empty() {
                        return;
                    }
                    data.git = Arc::new(marks);
                    table.refresh(cx);
                });
                cx.notify();
            });
        });
    }
    /// Measures the listed folders from the index, off the UI thread, and
    /// fills their sizes in when done. Index totals count what is indexed:
    /// excluded and inaccessible places are not in them.
    fn measure_folders(&mut self, cx: &mut Context<Self>) {
        if !self.preferences.folder_sizes || self.scope.is_none() {
            return;
        }
        let Some(engine) = crate::backend::ENGINE.get() else {
            return;
        };
        let now = Instant::now();
        let wanted: Vec<PathBuf> = self
            .table
            .read(cx)
            .delegate()
            .base_rows
            .iter()
            .filter(|row| row.file.kind & 3 == seek_engine::walk::KIND_DIR)
            .filter(|row| {
                self.folder_sizes
                    .get(&row.file.path)
                    .is_none_or(|(_, at)| now.duration_since(*at) > FOLDER_SIZE_FRESH)
            })
            .take(FOLDER_SIZE_LIMIT)
            .map(|row| row.file.path.clone())
            .collect();
        if wanted.is_empty() {
            return;
        }
        let measured = cx.background_spawn(async move {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let deadline = Instant::now() + FOLDER_SIZE_BUDGET;
            let mut out = Vec::with_capacity(wanted.len());
            for path in wanted {
                if Instant::now() >= deadline {
                    break;
                }
                let bytes = engine.subtree_bytes(&path, deadline, &cancel);
                out.push((path, bytes));
            }
            out
        });
        self.folder_size_task = cx.spawn(async move |this, cx| {
            let measured = measured.await;
            let _ = this.update(cx, |this, cx| {
                let at = Instant::now();
                for (path, bytes) in measured {
                    this.folder_sizes.insert(path, (bytes, at));
                }
                // A long session visits many folders: keep the cache bounded.
                if this.folder_sizes.len() > 50_000 {
                    this.folder_sizes
                        .retain(|_, (_, when)| at.duration_since(*when) < FOLDER_SIZE_FRESH);
                }
                let sizes = &this.folder_sizes;
                this.table.update(cx, |table, cx| {
                    let data = table.delegate_mut();
                    let mut rows = (*data.base_rows).clone();
                    if apply_folder_sizes(&mut rows, sizes) {
                        data.base_rows = Arc::new(rows);
                        data.sorted();
                        table.refresh(cx);
                    }
                });
            });
        });
    }
}

/// A row highlight painted on whole device pixels: an optional fill and an
/// optional one-device-pixel ring, rounded and closed only on the free ends.
/// A row on its own is lit from above; joined rows are one even pane.
fn crisp_highlight(
    fill: Option<Hsla>,
    ring: Option<Hsla>,
    round_top: bool,
    round_bottom: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let scale = window.scale_factor();
            let snapped = snap_to_device(bounds, scale);
            let r = crate::tokens::RADIUS_ROW;
            let corners = Corners {
                top_left: if round_top { r } else { px(0.) },
                top_right: if round_top { r } else { px(0.) },
                bottom_left: if round_bottom { r } else { px(0.) },
                bottom_right: if round_bottom { r } else { px(0.) },
            };
            let hairline = px(1. / scale);
            let edge = |open: bool| if ring.is_some() && open { hairline } else { px(0.) };
            let fill = fill.unwrap_or(transparent_black());
            let light = if round_top && round_bottom { 0.22 } else { 0. };
            window.paint_quad(quad(
                snapped,
                corners,
                linear_gradient(
                    180.,
                    linear_color_stop(Hsla { a: fill.a * (1. + light), ..fill }, 0.),
                    linear_color_stop(Hsla { a: fill.a * (1. - light), ..fill }, 1.),
                ),
                Edges { top: edge(round_top), right: edge(true), bottom: edge(round_bottom), left: edge(true) },
                ring.unwrap_or(transparent_black()),
                BorderStyle::Solid,
            ));
        },
    )
    .absolute()
    .size_full()
}

/// Rounds a box's edges (not its size) to the device pixel grid, so top and
/// bottom borders render with the same weight wherever the box lands.
fn snap_to_device(bounds: Bounds<Pixels>, scale: f32) -> Bounds<Pixels> {
    let edge = |v: Pixels| px((f32::from(v) * scale).round() / scale);
    let left = edge(bounds.left());
    let top = edge(bounds.top());
    let right = edge(bounds.right());
    let bottom = edge(bounds.bottom());
    Bounds::from_corners(point(left, top), point(right, bottom))
}

impl TableDelegate for Rows {
    /// Rows draw their own rounded highlight; the table's square
    /// right-click outline would sit over it.
    fn draws_row_states(&self) -> bool {
        true
    }

    /// Two blank rows under the last item, as Finder leaves: a full folder
    /// (Downloads) still has empty space to right-click for New, Paste,
    /// View and Sort, or to drop onto.
    fn trailing_rows(&self) -> usize {
        2
    }

    fn render_tr(
        &mut self,
        i: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let Some(row) = self.rows.get(i) else {
            return div().id(("empty-row", i));
        };
        let p = crate::appearance::palette(&self.preferences, cx);
        let chosen = self.selected_many.contains(&row.file.path);
        let caret = self.selection.as_ref() == Some(&row.file.path);
        // Selected neighbours join into one block: the highlight runs into
        // the next selected row with square corners where they meet.
        let joined = |at: Option<usize>| {
            chosen
                && at
                    .and_then(|at| self.rows.get(at))
                    .is_some_and(|r| self.selected_many.contains(&r.file.path))
        };
        let join_up = joined(i.checked_sub(1));
        let join_down = joined(Some(i + 1));
        let owner = self.owner.clone();
        let folder = row.file.path.clone();
        let paths = if self.selected_many.contains(&folder) {
            self.drag_paths.clone()
        } else {
            Arc::new(vec![folder.clone()])
        };
        let drag = daily::FilesDrag {
            label: if paths.len() > 1 {
                format!("{} items", paths.len())
            } else {
                row.name.clone()
            },
            paths,
        };
        div()
            .id(("file-row", i))
            .group("file-row")
            .aria_label(format!(
                "{}{}",
                row.name,
                if chosen { " selected" } else { "" }
            ))
            .relative()
            .child(
                // An inset, rounded highlight rather than a full-width bar.
                div()
                    .absolute()
                    .top(px(if join_up { 0. } else { 1. }))
                    // Over the row's 1px bottom border, to meet the next row.
                    .bottom(px(if join_down { -1. } else { 1. }))
                    .left(px(4.))
                    .right(px(4.))
                    .when(!join_up, |d| d.rounded_t(crate::tokens::RADIUS_ROW))
                    .when(!join_down, |d| d.rounded_b(crate::tokens::RADIUS_ROW))
                    .when(!chosen, |d| {
                        d.group_hover("file-row", move |s| s.bg(p.hover))
                    })
                    // The fill and the caret's ring are painted on whole
                    // device pixels: at 125% or 150% scaling, and after a
                    // trackpad scroll leaves the list at a fractional offset,
                    // a plain 1px border lands between pixels and one edge
                    // smears into a thicker, brighter line than the other.
                    .when(chosen || caret, |d| {
                        d.child(crisp_highlight(
                            chosen.then(|| crate::liquid::chosen_colors(p).0),
                            if chosen {
                                Some(crate::liquid::chosen_colors(p).1)
                            } else {
                                caret.then(|| p.muted.opacity(0.45))
                            },
                            !join_up,
                            !join_down,
                        ))
                    }),
            )
            .on_drag(drag, |drag, offset, _, cx| {
                drag_preview::near_cursor(drag.clone(), offset, cx)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                    let current = table.selected_row();
                    let data = table.delegate_mut();
                    let keep = data.rows.get(i).is_some_and(|row| {
                        crate::selection::press_keeps_selection(
                            &data.selected_many,
                            &row.file.path,
                            event.modifiers.shift,
                            event.modifiers.control,
                        )
                    });
                    data.pending_collapse = keep.then_some(i);
                    if !keep {
                        crate::selection::change(
                            &data.rows,
                            &mut data.selected_many,
                            &mut data.selection_anchor,
                            current,
                            i,
                            crate::selection::Input {
                                shift: event.modifiers.shift,
                                control: event.modifiers.control,
                                keyboard: false,
                            },
                        );
                    }
                    table.set_selected_row(i, cx);
                    table.focus_handle(cx).focus(window, cx);
                    // Keep the clicked row as the caret, not the first selected row.
                    // The native click still supplies double-click/open behavior.
                    let data = table.delegate_mut();
                    data.drag_paths =
                        Arc::new(crate::selection::ordered(&data.rows, &data.selected_many));
                    cx.notify();
                }),
            )
            // As in Explorer, right-clicking an item outside the selection
            // selects it, so the menu and the highlight are about the same
            // item; inside the selection, the selection stays.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |table, _: &MouseDownEvent, window, cx| {
                    let current = table.selected_row();
                    let data = table.delegate_mut();
                    let Some(path) = data.rows.get(i).map(|r| r.file.path.clone()) else {
                        return;
                    };
                    if data.selected_many.contains(&path) {
                        return;
                    }
                    crate::selection::change(
                        &data.rows,
                        &mut data.selected_many,
                        &mut data.selection_anchor,
                        current,
                        i,
                        crate::selection::Input { shift: false, control: false, keyboard: false },
                    );
                    data.drag_paths = Arc::new(crate::selection::ordered(&data.rows, &data.selected_many));
                    table.set_selected_row(i, cx);
                    // Selecting clears the table's right-clicked row; without
                    // it the empty-space handler opened the folder's menu
                    // for a right-click on a file.
                    table.set_right_clicked_row(Some(i), cx);
                    table.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |table, event: &MouseUpEvent, _, cx| {
                    let data = table.delegate_mut();
                    if data.pending_collapse.take() != Some(i) || cx.has_active_drag() {
                        return;
                    }
                    crate::selection::change(
                        &data.rows,
                        &mut data.selected_many,
                        &mut data.selection_anchor,
                        Some(i),
                        i,
                        crate::selection::Input {
                            shift: event.modifiers.shift,
                            control: event.modifiers.control,
                            keyboard: false,
                        },
                    );
                    data.drag_paths =
                        Arc::new(crate::selection::ordered(&data.rows, &data.selected_many));
                    cx.notify();
                }),
            )
            .when(row.file.kind & 3 == seek_engine::walk::KIND_DIR, |row| {
                let feedback = folder.clone();
                let hover_path = folder.clone();
                let hover_owner = owner.clone();
                row.drag_over::<daily::FilesDrag>(move |style, drag, _, _| {
                    if daily::drop_allowed(&drag.paths, &feedback) {
                        style.bg(p.accent.opacity(0.22))
                    } else {
                        style
                    }
                })
                .on_drag_move(move |event: &DragMoveEvent<daily::FilesDrag>, window, cx| {
                    let _ = hover_owner.update(cx, |this, cx| {
                        this.hover_drop_folder(hover_path.clone(), event, window, cx)
                    });
                })
                .on_drop({
                    let owner = owner.clone();
                    let folder = folder.clone();
                    move |drag: &daily::FilesDrag, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.drop_files(drag, folder.clone(), window, cx)
                        });
                    }
                })
                // Files from another app dropped on a folder go into it.
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(p.accent.opacity(0.22)))
                .on_drop(move |paths: &ExternalPaths, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.drop_external(paths, Some(folder.clone()), window, cx)
                    });
                })
            })
    }
    fn context_menu(
        &mut self,
        i: usize,
        menu: gpui_component::menu::PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> gpui_component::menu::PopupMenu {
        if self.windows_menu(window) {
            let paths = self.menu_selection(i);
            if !paths.is_empty() {
                crate::shell_menu::show(
                    crate::shell_menu::Target::Items(paths),
                    window.modifiers().shift,
                );
            }
            // Windows' menu is shown instead; no Seek menu opens behind it.
            return menu.handled();
        }
        daily::actions_menu_selection(
            daily::menu_style(menu, window),
            self.owner.clone(),
            self.rows.get(i).map(|row| row.file.path.clone()),
            self.rows
                .get(i)
                .is_some_and(|row| row.file.kind & 3 == seek_engine::walk::KIND_DIR),
            Some(self.menu_selection(i)),
            window,
            cx,
        )
    }
    fn background_menu(
        &mut self,
        menu: gpui_component::menu::PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> gpui_component::menu::PopupMenu {
        // Seek itself is not borrowed while the table builds this menu.
        let Some(state) = self
            .owner
            .upgrade()
            .map(|seek| seek.read(cx).background_state(self.sort, cx))
        else {
            return menu;
        };
        daily::background_menu(daily::menu_style(menu, window), self.owner.clone(), state, window, cx)
    }
    fn columns_count(&self, _: &App) -> usize {
        self.columns.len() - usize::from(self.query.trim().is_empty() && !self.content)
    }
    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }
    fn column(&self, i: usize, _: &App) -> Column {
        if self.content && i == 1 {
            Column::new("match", "Matching line").width(self.columns[i].width)
        } else {
            self.columns[i].clone()
        }
    }
    fn perform_sort(
        &mut self,
        column: usize,
        direction: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.sort = (direction != ColumnSort::Default).then_some((column, direction));
        // Keep delegate columns in sync so subsequent `table.refresh(cx)` calls
        // (e.g., folder size updates or file changes) preserve the sort arrow
        // and next-click toggle state instead of resetting back to Default.
        for (i, c) in self.columns.iter_mut().enumerate() {
            c.sort = Some(
                self.sort
                    .filter(|(col, _)| *col == i)
                    .map_or(ColumnSort::Default, |(_, dir)| dir),
            );
        }
        self.sort_touched = true;
        self.sorted();
        self.refresh_media();
        let selected = self
            .selection
            .as_ref()
            .and_then(|path| self.rows.iter().position(|row| &row.file.path == path));
        let table = cx.entity();
        cx.defer(move |cx| {
            table.update(cx, |table, cx| {
                if let Some(i) = selected {
                    table.set_selected_row(i, cx);
                }
                cx.notify();
            })
        });
        #[cfg(feature = "benchmarks")]
        crate::metrics::interaction(
            "sort",
            serde_json::json!({"column": column, "direction": format!("{direction:?}"), "rows": self.rows.iter().map(|row| &row.name).collect::<Vec<_>>() }),
        );
        cx.notify();
    }
    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .text_size(px(13.))
            .line_height(px(18.))
            .child(self.column(column, cx).name.clone())
    }
    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let _profile = crate::metrics::span("render_cell");
        let p = crate::appearance::palette(&self.preferences, cx);
        let selected = self.selected_many.contains(&self.rows[row].file.path);
        let depth = self.depths.get(row).copied().unwrap_or(0);
        let row = &self.rows[row];
        if column == 0 {
            let toggle_anim = self
                .tree_motion
                .as_ref()
                .filter(|(p, _, _)| p == &row.file.path)
                .map(|(_, _, g)| *g);
            let child_anim = self
                .tree_motion
                .as_ref()
                .filter(|(p, expanded, _)| {
                    *expanded && row.file.path != *p && row.file.path.starts_with(p)
                })
                .map(|(_, _, g)| *g);
            let collapse_anim = self
                .tree_collapsing
                .as_ref()
                .filter(|(p, _)| row.file.path != *p && row.file.path.starts_with(p))
                .map(|(_, g)| *g);
            let git = git_mark(&self.git, row, p);
            let cell = div()
                .h_full()
                .min_w_0()
                .flex()
                .items_center()
                .line_height(px(20.))
                .gap_2()
                .text_color(p.text)
                .child(interface::disclosure(
                    row,
                    depth,
                    self.expanded.contains(&row.file.path)
                        && self
                            .tree_collapsing
                            .as_ref()
                            .is_none_or(|(p, _)| p != &row.file.path),
                    toggle_anim,
                    self.owner.clone(),
                ))
                .child(interface::file_image(
                    row,
                    16.,
                    &self.atlas,
                    &self.cache,
                    interface::thumbnail_allowed(row, &self.preferences),
                ))
                // A long name ends in an ellipsis, a gap short of the next
                // column, instead of being cut mid-letter against it.
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .pr_2()
                        .when_some(git, |name, color| name.text_color(color))
                        .child(StyledText::new(row.name.clone()).with_highlights(
                            row.highlights.iter().cloned().map(|range| {
                                (
                                    range,
                                    HighlightStyle {
                                        font_weight: Some(FontWeight::SEMIBOLD),
                                        ..Default::default()
                                    },
                                )
                            }),
                        )),
                )
                .children(interface::cloud_badge(row, p))
                .children(self.compare.get(&row.file.path).map(|mark| compare_badge(*mark, p)));
            if let Some(generation) = collapse_anim {
                cell.with_animation(
                    SharedString::from(format!(
                        "tree-collapse-{generation}-{}",
                        row.file.path.display()
                    )),
                    crate::motion::exit(),
                    |d, t| d.opacity(1. - t).mt(px(-6. * t)),
                )
                .into_any_element()
            } else if let Some(generation) = child_anim {
                cell.with_animation(
                    SharedString::from(format!(
                        "tree-child-{generation}-{}",
                        row.file.path.display()
                    )),
                    crate::motion::enter(),
                    |d, t| d.opacity(0.25 + 0.75 * t).mt(px((1. - t) * -4.)),
                )
                .into_any_element()
            } else {
                cell.into_any_element()
            }
        } else {
            div()
                .id(SharedString::from(format!(
                    "cell-{column}-{}",
                    row.file.path.display()
                )))
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .line_height(px(20.))
                .truncate()
                .when(self.content && column == 1, |d| {
                    d.role(Role::Label)
                        .aria_label(row.snippet.clone().unwrap_or_default())
                })
                .text_color(if selected { p.text } else { p.muted })
                // Dates and sizes are data: Geist Mono keeps their digits aligned.
                .when((column == 1 && !self.content) || column == 2, |d| {
                    d.font_family(crate::tokens::FONT_MONO)
                        .text_size(crate::tokens::TEXT_SMALL)
                })
                .child(match column {
                    1 => row
                        .snippet
                        .as_ref()
                        .map(|text| {
                            let first = text.lines().next().unwrap_or_default();
                            let additional = text.lines().count().saturating_sub(1);
                            if additional == 0 {
                                first.to_owned()
                            } else {
                                format!("{first} (+{additional} lines in information panel)")
                            }
                        })
                        .unwrap_or_else(|| row.modified.to_string()),
                    2 => row.size.clone(),
                    3 => row.kind.to_string(),
                    _ => row.folder.to_string(),
                })
                .into_any_element()
        }
    }
    fn visible_rows_changed(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        #[cfg(feature = "benchmarks")]
        crate::metrics::interaction(
            "visible_rows",
            serde_json::json!({"start":range.start,"end":range.end}),
        );
        self.visible_range = range;
        self.refresh_media();
    }
    fn render_empty(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(self.empty_message.clone())
    }
}

type AppliedView = (
    String,
    Option<PathBuf>,
    bool,
    Vec<PathBuf>,
    Option<bool>,
    bool,
);
impl Rows {
    #[allow(clippy::too_many_arguments)]
    fn new(
        empty_message: &str,
        preferences: &Settings,
        atlas: &Atlas,
        cache: &Arc<Mutex<media::Cache>>,
        media: &media::Worker,
        visible: &Arc<Mutex<std::collections::HashSet<media::Key>>>,
        extra: &Arc<Mutex<std::collections::HashSet<media::Key>>>,
        owner: WeakEntity<Seek>,
    ) -> Self {
        Rows {
            empty_message: empty_message.into(),
            layout_key: None,
            columns: vec![
                Column::new("name", "Name").width(px(250.)).sortable(),
                Column::new("modified", "Date Modified")
                    .width(px(145.))
                    .sortable(),
                Column::new("size", "Size").width(px(80.)).sortable(),
                Column::new("kind", "Type").width(px(130.)).sortable(),
                Column::new("folder", "Folder").width(px(250.)).sortable(),
            ],
            rows: Arc::new(vec![]),
            sort: None,
            query: String::new(),
            content: false,
            preferences: preferences.clone(),
            atlas: atlas.clone(),
            cache: cache.clone(),
            media: media.clone(),
            visible: visible.clone(),
            extra: extra.clone(),
            base_rows: Arc::new(vec![]),
            children: Default::default(),
            expanded: Default::default(),
            depths: vec![],
            selection: None,
            selected_many: Default::default(),
            selection_anchor: None,
            drag_paths: Arc::new(vec![]),
            pending_collapse: None,
            owner,
            visible_range: 0..0,
            tree_motion: None,
            tree_collapsing: None,
            tree_motion_gen: 0,
            compare: Default::default(),
            git: Default::default(),
            photos: false,
            flat: false,
            photo_period: None,
            pick_types: None,
            sort_touched: false,
        }
    }
}
/// One results table and its cached list view. Every pane owns one.
fn results_table(
    rows: Rows,
    window: &mut Window,
    cx: &mut Context<Seek>,
) -> (Entity<TableState<Rows>>, Entity<ResultPane>) {
    let table = cx.new(|cx| {
        TableState::new(rows, window, cx)
            .loop_selection(false)
            .col_selectable(false)
    });
    let result_pane = cx.new(|cx| ResultPane {
        table: table.clone(),
        _observe: cx.observe(&table, |_, _, cx| cx.notify()),
    });
    (table, result_pane)
}
// Reuse unchanged table paint only when no accessibility tree is being built.
// GPUI's cached prepaint does not replay accessibility nodes. Active assistive
// technology always gets the normal, fully rendered table.
struct ResultPane {
    table: Entity<TableState<Rows>>,
    _observe: Subscription,
}
impl Render for ResultPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            DataTable::new(&self.table)
                .focus_indicator(false)
                .stripe(false)
                .bordered(false)
                .small(),
        )
    }
}
type NormalResults = (String, Option<(usize, ColumnSort)>, View);
pub struct Seek {
    pane_identity: crate::pane_layout::PaneId,
    /// Split layout; a single `Pane` leaf when the view is not split.
    layout: crate::pane_layout::Node,
    /// Panes other than the focused one, which lives in the fields below.
    panes: Vec<panes::Slot>,
    pane_motion: Option<(crate::pane_layout::PaneId, Instant)>,
    /// The focused pane fills the pane area; the others stay as they are.
    zoomed: bool,
    /// When zoom last changed, whether it zoomed in, and its generation.
    zoom_motion: Option<(Instant, bool, u64)>,
    layout_dirty: bool,
    /// Tab insertion slot under the pointer while a tab is dragged.
    tab_drop: Option<(crate::pane_layout::PaneId, usize)>,
    /// Where the dragged tab's landing gap was before, closing as the new
    /// one opens; a count to key their animations; when it moved.
    tab_drop_from: Option<(crate::pane_layout::PaneId, usize)>,
    tab_drop_moves: usize,
    tab_drop_at: Instant,
    /// The tab being dragged, shown faded while it is carried.
    tab_dragged: Option<usize>,
    /// Keys the carried tab's slot closing, once per drag.
    tab_lift: usize,
    /// Where each tab was last drawn (by tab id), for the open tab's
    /// highlight to slide from the tab it leaves.
    tab_rects: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<usize, Bounds<Pixels>>>>,
    tab_slide_from: Option<Bounds<Pixels>>,
    tab_shown: Option<usize>,
    split_preview: Option<drag_split::SplitPreview>,
    /// The document pane holding focus during this layout pass, if any.
    focused_doc_now: Option<crate::pane_layout::PaneId>,
    /// Segmented controls sliding from an option: (from, generation).
    segment_motion: std::collections::HashMap<&'static str, (usize, u64)>,
    /// Icons view options popover (Ctrl+J) and the resize it animates.
    icon_options_open: bool,
    icon_options_motion: u64,
    icon_size_slider: Entity<gpui_component::slider::SliderState>,
    icon_spacing_slider: Entity<gpui_component::slider::SliderState>,
    /// (pane id, size before, generation) while a size change animates.
    icon_resize: Option<(u64, u16, u64)>,
    icon_resize_generation: u64,
    icon_resize_clear: Task<()>,
    split_motion: u64,
    columns: columns::State,
    sidebar_state: sidebar_view::State,
    /// Document panes (3.5) and which reader is in the shared reader fields.
    doc_panes: Vec<doc_pane::DocPane>,
    reader_slot: doc_pane::ReaderTarget,
    close_document: Option<crate::pane_layout::PaneId>,
    /// Column-view widths for the focused tab.
    column_widths: Vec<f32>,
    /// Related folders of the focused tab (3.6).
    related: Vec<related::Related>,
    related_visible: bool,
    related_edit: Option<related::ChipEdit>,
    tab_group_edit: Option<tab_groups::NameEdit>,
    session_store: Option<crate::pane_session::Store>,
    tabs: Vec<tabs::Tab>,
    active_tab: usize,
    /// Folder totals from the index, with when they were measured.
    folder_sizes: std::collections::HashMap<PathBuf, (u64, Instant)>,
    folder_size_task: Task<()>,
    git_task: Task<()>,
    /// The folder Git status was last read for, and when.
    git_checked: Option<(PathBuf, Instant)>,
    /// The folder whose total the information panel is waiting for.
    folder_total_pending: Option<PathBuf>,
    /// Another app's Open or Save dialog, shown here (pick.rs).
    pick: Option<pick::Session>,
    /// Photos' timeline: where its marker last rested (a fraction of the
    /// timeline's height), where the current slide started and its generation.
    photo_rail_pill: std::cell::Cell<(f32, f32, usize)>,
    /// The timeline's bounds as last laid out (pointer to month) and the
    /// month under the pointer.
    photo_scrub_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    photo_scrub_hover: std::cell::Cell<Option<usize>>,
    /// The Photos grid's lines, by (months, columns, rows).
    photo_lines: Option<((usize, usize, usize), Arc<crate::photo_months::Lines>)>,
    /// A two-finger touchpad swipe in progress (back and forward).
    swipe: crate::swipe::Swipe,
    swipe_fade: Task<()>,
    /// Each timeline month's first row.
    photo_scrub_firsts: std::cell::RefCell<std::rc::Rc<[usize]>>,
    /// The month last picked in Photos' rail (its first row), and whether
    /// the list has been at its end since.
    photo_rail_choice: std::cell::Cell<Option<usize>>,
    photo_rail_choice_left: std::cell::Cell<bool>,
    folder_total_task: Task<()>,
    /// Panes compare their folders; the rows last compared, by identity.
    compare_panes: bool,
    /// Split panes browse together: opening a subfolder or going up in the
    /// focused pane does the same in the other one.
    pub(super) browse_together: bool,
    /// Files gathered on the shelf, for one move or copy.
    pub(super) shelf: Vec<PathBuf>,
    /// Files (not a tab, a place or a divider) are being dragged.
    file_drag: bool,
    /// The shelf's last shown state (a drop zone during a drag, a card with
    /// items, or nothing) and when it changed, so it eases in and out.
    shelf_shown: std::cell::Cell<shelf::Shown>,
    compared: Option<(usize, usize, crate::pane_layout::PaneId, crate::pane_layout::PaneId)>,
    next_tab_id: usize,
    restoring_input: Option<String>,
    pending_tab_restore: Option<tabs::Tab>,
    /// (target_path, expected_parent) to select and scroll into view once its
    /// parent folder loads (11.7).
    pending_reveal_path: Option<(PathBuf, PathBuf)>,
    tab_motion: u64,
    closing_tab: Option<tabs::Closing>,
    /// Tabs closed in this pane, the latest last.
    closed_tabs: Vec<tabs::Tab>,
    motion_enabled: bool,
    tab_motion_started: std::time::Instant,
    backend: Backend,
    input: Entity<InputState>,
    table: Entity<TableState<Rows>>,
    result_pane: Entity<ResultPane>,
    status: Status,
    scope: Option<PathBuf>,
    favorites: Vec<(String, PathBuf)>,
    roots: Vec<PathBuf>,
    places: places_view::State,
    command_form: saved_commands_view::Form,
    command_run: Option<saved_commands_view::RunState>,
    command_run_revision: u64,
    command_run_focus: FocusHandle,
    /// A files drag resting on another tab switches to it after the delay.
    tab_hover: Option<usize>,
    tab_hover_task: Task<()>,
    /// Image tools confirm dialog (8.3).
    image_job: Option<image_tools_view::ImageJob>,
    image_job_focus: FocusHandle,
    pdf_job: Option<pdf_tools_view::PdfJob>,
    ask: Option<ask_view::Ask>,
    ask_again: Option<SharedString>,
    /// The agents that can answer; `None` until looked for.
    helpers: Option<Vec<crate::agent_ask::Helper>>,
    /// Inline picture editor in Quick Look or a picture Document pane (11.9).
    picture_edit: Option<picture_edit_view::State>,
    /// Inline video preview & editor in Quick Look or a video Document pane.
    video_edit: Option<video_edit_view::State>,
    /// Small LRU cache (max 3 entries) of decoded video Frame-0 + filmstrip for 0ms reopen.
    video_cache: Vec<video_edit_view::CachedVideo>,
    /// Path currently being prewarmed into `video_cache` in the background.
    video_prewarm_path: Option<PathBuf>,
    /// Cancel signal for the active background video prewarm, if any.
    video_prewarm_cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// True once the active prewarm has passed its brief debounce and spawned work.
    video_prewarm_started: Arc<std::sync::atomic::AtomicBool>,
    /// Monotonic token distinguishing successive background video prewarms.
    video_prewarm_gen: u64,
    /// Bounded list of video paths whose silent prewarm failed, preventing
    /// repeated `ffprobe`/`ffmpeg` spawns on every render.
    video_prewarm_failed: Vec<PathBuf>,
    drag_hover: Option<PathBuf>,
    drag_hover_task: Task<()>,
    show_hidden: bool,
    sidebar: bool,
    sidebar_from: f32,
    sidebar_width: Arc<std::sync::atomic::AtomicU32>,
    sidebar_motion: u64,
    message: Option<String>,
    history: Vec<(String, Option<PathBuf>)>,
    history_position: usize,
    subscriptions: Vec<Subscription>,
    command_palette: Option<command_palette::State>,
    settings: bool,
    settings_tab: usize,
    settings_focus: FocusHandle,
    /// Holds focus on the Storage and Worktrees pages, where no control
    /// takes it, so Ctrl+K and other shortcuts still reach Seek.
    page_focus: FocusHandle,
    settings_search: Entity<InputState>,
    opacity_sliders: [Entity<gpui_component::slider::SliderState>; SLIDERS],
    opacity_focus: [FocusHandle; SLIDERS],
    settings_open_motion: u64,
    settings_page_motion: u64,
    helper: crate::backend::HelperState,
    preferences: Settings,
    store: Store,
    atlas: Atlas,
    media: media::Worker,
    cache: Arc<Mutex<media::Cache>>,
    visible: Arc<Mutex<std::collections::HashSet<media::Key>>>,
    extra: Arc<Mutex<std::collections::HashSet<media::Key>>>,
    view: View,
    view_motion: u64,
    panel: bool,
    info_motion: usize,
    info_closing: bool,
    info_from: f32,
    info_progress: Arc<std::sync::atomic::AtomicU32>,
    info_close_task: Task<()>,
    preview_enlarged: bool,
    quick_look_row: Option<Row>,
    /// Where focus goes when Quick Look closes (a document pane), if not the list.
    quick_look_return: Option<FocusHandle>,
    /// Hidden sidebar Locations are listed for now.
    show_hidden_locations: bool,
    /// Inline reorder / hide-show edit mode on sidebar Locations (11.8).
    editing_locations: bool,
    /// Storage overview (Phase 9.1), shown in place of the file list.
    storage_page: Option<storage_view::StoragePage>,
    this_pc: Option<this_pc_view::ThisPcPage>,
    /// Cached Storage measurements by normalized path so opening Storage
    /// renders "By kind" and folder sizes immediately without a 1s blank wait.
    storage_cache: std::collections::HashMap<String, seek_engine::live::storage::Storage>,
    storage_warm_started: bool,
    cleanup: cleanup_view::Cleanup,
    duplicates: duplicates_view::Duplicates,
    similar: similar_view::Similar,
    /// Git worktrees (Phase 9.4), shown in place of the file list.
    worktrees_page: Option<worktrees_view::WorktreesPage>,
    worktrees_warm_started: bool,
    /// Settings > Agents (Phase 10.5).
    agents: agents_view::AgentsPage,
    quick_look_motion: usize,
    quick_look_zoom: Option<f32>,
    quick_look_pan_offset: Point<Pixels>,
    quick_look_pan_limits: std::cell::Cell<Point<Pixels>>,
    quick_look_viewport: std::rc::Rc<std::cell::Cell<Option<(f32, f32)>>>,
    quick_look_pan: Option<Point<Pixels>>,
    quick_look_closing: bool,
    quick_look_close_task: Task<()>,
    preview_focus: FocusHandle,
    all_offset: usize,
    all_total: Option<usize>,
    preview_watchdog: Task<()>,
    entered: Instant,
    background: Option<Arc<RenderImage>>,
    background_request: Option<(PathBuf, crate::background::Effect)>,
    /// The glass grain tile, made once.
    grain: Arc<RenderImage>,
    background_task: Task<()>,
    info_resizing: bool,
    inspector: inspector_view::State,
    /// Per-file Formatted/Raw override for JSON & XML in the info panel.
    info_pretty: Option<(PathBuf, bool)>,
    /// Per-file `.env` reveal state in the info panel (auto-resets on file change).
    info_env_reveal: Option<(PathBuf, bool, std::collections::HashSet<usize>)>,
    /// Read-only selectable code/text preview editor in the info panel (11.4).
    info_editor: Option<text_reader::InfoEditor>,
    /// Fast cached text preview for the info panel so switching files and clicking
    /// `.env` Reveal never flickers "Loading text preview...".
    info_text_cache: Option<(PathBuf, u32, u64, String)>,
    /// Persistent scroll handle for the info panel so scrolling never bounces.
    info_scroll: ScrollHandle,
    share: Option<crate::native_share::Session>,
    text_reader: text_reader::State,
    documents: crate::document_preview::Worker,
    document_key: Option<crate::document_preview::Key>,
    document_pages: Option<u32>,
    document: Option<Result<crate::document_preview::Preview, String>>,
    document_images_to_drop: Vec<Arc<RenderImage>>,
    /// Images queued last frame, freed once every cached view has redrawn.
    images_freed_after_refresh: Vec<Arc<RenderImage>>,
    /// The Photos view's months, for the rows they were counted from.
    photo_months: Option<(usize, Arc<Vec<crate::photo_months::Month>>)>,
    /// Quit Seek was chosen: close for real even when kept running.
    quitting: bool,
    /// The folder another app or Explorer last opened here, and when.
    opened_for_app: Option<(PathBuf, std::time::Instant)>,
    sort_open: bool,
    /// Browse-mode column sort saved while a search query is active, so search
    /// results always start in relevance order and clearing restores browsing order.
    browse_sort: Option<(usize, ColumnSort)>,
    grid_scroll: UniformListScrollHandle,
    grid_columns: usize,
    /// The Icons view's lines, as last drawn.
    /// The folder pointed at, and the one just left, closing again.
    custom_locations: bool,
    locations_input: Entity<InputState>,
    exclusions_input: Entity<InputState>,
    cache_epoch: u64,
    applied_view: Option<AppliedView>,
    files: crate::file_ops::Worker,
    /// Who sent each operation still in the file worker, oldest first: an
    /// agent's job id, or `None` for the person's own (Phase 10).
    op_owners: std::collections::VecDeque<Option<String>>,
    /// Pending quiet confirmation toast paired with each queued file op (11.6).
    op_toasts: std::collections::VecDeque<Option<daily::OpToast>>,
    /// The agent job the next `run_file_op` belongs to.
    next_op_owner: Option<String>,
    /// An agent's undo waiting for the worker to be idle and the undo
    /// history to be loaded, and whether the history was reloaded for it.
    pending_agent_undo: Option<String>,
    agent_undo_refreshed: bool,
    operation_history: Result<crate::operation_journal::Snapshot, String>,
    history_open: bool,
    history_loading: bool,
    files_pending: usize,
    transfer: Option<transfer_view::Running>,
    history_focus: FocusHandle,
    history_previous: Option<FocusHandle>,
    edit: Option<daily::Edit>,
    permanent_delete: Option<permanent_delete::Confirmation>,
    unlock: Option<unlock_view::Unlock>,
    /// The items each queued file operation works on, in order, so a
    /// failure can offer to show what holds them open.
    op_paths: std::collections::VecDeque<Vec<PathBuf>>,
    /// What each queued operation is doing ("Copying"), for its progress.
    op_verbs: std::collections::VecDeque<&'static str>,
    organize: Option<organize_view::Review>,
    organizing: bool,
    toast: Option<organize_view::Toast>,
    toast_generation: u64,
    largest: Option<bool>,
    normal_results: Option<NormalResults>,
    suggestions: Option<Entity<gpui_component::menu::PopupMenu>>,
    suggestion_dismiss: Option<Subscription>,
    suggestion_origin: Point<Pixels>,
    suggestion_width: Pixels,
    suggestions_at_search: bool,
    content_mode: bool,
    live_folders: live_folders::LiveFolders,
    content_failures: Vec<crate::content::Failure>,
    content_locations_input: Entity<InputState>,
    /// Active Tab-completion cycle for the location/search bar:
    /// `(last_applied_value, all_candidates, current_index)`.
    tab_complete_cycle: Option<(String, Vec<String>, usize)>,
    tree_collapse_task: Task<()>,
    app_updates: crate::updater::State,
}
impl Seek {
    pub fn new(startup: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Startup {
            session,
            initial_rows,
            backend,
            updates,
            remembered,
            preferences,
            store,
            atlas,
            shell_atlas_rx,
            media,
            media_updates,
            open_requests,
            pick_requests,
        } = startup;
        cx.spawn_in(window, async move |this, cx| {
            while let Ok((pipe, started_for_it)) = pick_requests.recv().await {
                if this
                    .update_in(cx, |this, window, cx| this.begin_pick(pipe, started_for_it, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(target) = open_requests.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        // A file ("Show in Seek"): its folder, showing it.
                        if target.is_file()
                            && let Some(folder) = target.parent()
                        {
                            // Its folder is often open already: the tab that
                            // Windows' own request for it has just opened.
                            if !this.scope.as_deref().is_some_and(|s| paths_same_ci(s, folder)) {
                                this.new_tab(Some(folder.to_path_buf()), window, cx);
                            }
                            this.show_in_folder(target, window, cx);
                        } else if this.folder_just_shown(&target) {
                            // An app showing a folder inside the one just
                            // opened for it.
                            this.show_in_folder(target, window, cx);
                        } else {
                            // The open tab already showing just this folder will do.
                            let shown = this.scope.as_deref().is_some_and(|s| paths_same_ci(s, &target))
                                && this.input.read(cx).value().trim().is_empty()
                                && !this.on_page();
                            if !shown {
                                this.new_tab(Some(target.clone()), window, cx);
                            }
                            this.opened_for_app = Some((target, std::time::Instant::now()));
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        crate::metrics::phase("shell_constructing");
        let owner = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| {
                    if this.text_reader_blocks_navigation(cx) || this.documents_block_close(cx) {
                        return false;
                    }
                    this.remember_session(cx);
                    // Closing the window while another app waits on its
                    // dialog cancels the dialog.
                    if this.pick.is_some() && !this.quitting {
                        this.cancel_pick(window, cx);
                        return false;
                    }
                    if cx.windows().len() <= 1 {
                        crate::instance::hide_for_exit(window);
                    }
                    true
                })
                .unwrap_or(true)
        });
        // Agents (Phase 10): the pipe for `seek.exe --mcp`; their changes
        // arrive here and run through the same file worker as the person's.
        *crate::mcp::owner::POLICY.write().unwrap() = crate::mcp::owner::Policy {
            can_change: preferences.agents_can_change,
            folders: preferences.agent_folders.clone(),
        };
        if let Some(agent_requests) = crate::mcp::owner::start(store.directory.as_ref().clone()) {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(request) = agent_requests.recv().await {
                    let alive = this.update_in(cx, |this, window, cx| this.run_agent_request(request, window, cx));
                    if alive.is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        let (documents, document_replies) = crate::document_preview::Worker::start();
        let (files, file_replies) =
            crate::file_ops::Worker::start_with_history(store.directory.join("operations.jsonl"));
        let command_form = saved_commands_view::Form::new(window, cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .placeholder("Search files and folders")
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let cache = Arc::new(Mutex::new(media::Cache::default()));
        let visible = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let extra = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let settings_search = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .placeholder("Find a setting")
        });
        let icon_slider = |min: f32, max: f32, value: f32, cx: &mut Context<Self>| {
            cx.new(|_| {
                gpui_component::slider::SliderState::new()
                    // Max first: the default max (100) is below some minimums.
                    .max(max)
                    .min(min)
                    .step(4.)
                    .default_value(value)
            })
        };
        let icon_size_slider = icon_slider(
            crate::icon_view::SIZE_MIN as f32,
            crate::icon_view::SIZE_MAX as f32,
            96.,
            cx,
        );
        let icon_spacing_slider =
            icon_slider(0., crate::icon_view::SPACING_MAX as f32, 8., cx);
        let opacity_sliders = std::array::from_fn::<_, SLIDERS, _>(|index| {
            let (min, max) = slider_range(index);
            (min, max, slider_value(&preferences, index) as f32)
        })
        .map(|(min, max, value)| {
            cx.new(|_| {
                gpui_component::slider::SliderState::new()
                    // Max first: the default max (100) is below some minimums.
                    .max(max)
                    .min(min)
                    .step(1.)
                    .default_value(value)
            })
        });
        let custom_locations = !preferences.indexed_locations.is_empty();
        let path_text = |paths: &[PathBuf]| {
            paths
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join("; ")
        };
        let locations_input = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .default_value(path_text(&preferences.indexed_locations))
                .placeholder("Full folder paths")
        });
        let exclusions_input = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .default_value(path_text(&preferences.exclusions))
                .placeholder("C:\\path; C:\\other")
        });
        let owner = cx.entity().downgrade();
        let content_locations_input = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .default_value(path_text(&preferences.content_locations))
                .placeholder("Full folder paths, separated by semicolons")
        });
        let (table, result_pane) = results_table(
            Rows::new(
                "Indexing files...",
                &preferences,
                &atlas,
                &cache,
                &media,
                &visible,
                &extra,
                owner,
            ),
            window,
            cx,
        );
        let mut subscriptions = vec![
            cx.subscribe_in(&settings_search, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = this.settings_search.read(cx).value().to_lowercase();
                    if !query.trim().is_empty()
                        && let Some((index, _, _, _)) =
                            settings_view::SETTINGS_PAGES
                                .iter()
                                .find(|(_, label, _, keywords)| {
                                    format!("{label} {keywords}")
                                        .to_lowercase()
                                        .contains(query.trim())
                                })
                    {
                        if this.settings_tab != *index {
                            this.settings_page_motion = this.settings_page_motion.wrapping_add(1);
                        }
                        this.settings_tab = *index;
                    }
                    cx.notify();
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.preferences.theme == Appearance::System {
                    crate::appearance::apply(&this.preferences, Some(window), cx);
                    cx.notify();
                }
            }),
            cx.observe_window_visibility(window, |this, visibility, _, _| {
                let hidden = !visibility.is_visible();
                let was = this.backend.hidden.swap(hidden, std::sync::atomic::Ordering::Relaxed);
                // Bring the view up to date with what changed while hidden,
                // or release idle search scratch buffers when hidden/minimized.
                if was && !hidden {
                    let _ = this.backend.tx.send(crate::backend::Command::IndexChanged);
                } else if !was && hidden {
                    let _ = this.backend.tx.send(crate::backend::Command::TrimCache);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.quick_look_pan.take().is_some() {
                    cx.notify();
                }
                if window.is_window_active() {
                    if crate::appearance::refresh_system_glass() {
                        crate::appearance::apply(&this.preferences, Some(window), cx);
                    }
                    this.motion_enabled = crate::instance::motion_enabled();
                    this.table.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }
            }),
            cx.observe_window_bounds(window, move |this, window, cx| {
                this.table.update(cx, |_, cx| cx.notify());
                if !this.suggestions_at_search {
                    this.suggestions = None;
                }
                cx.notify();
                *remembered.lock().unwrap() = window.window_bounds();
            }),
            cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let _profile = crate::metrics::span("input_change");
                    if this
                        .restoring_input
                        .take()
                        .is_some_and(|text| text == this.input.read(cx).value().as_str())
                    {
                        return;
                    }
                    let next_text = this.input.read(cx).value().to_string();
                    let was_searching = !this.table.read(cx).delegate().query.trim().is_empty();
                    let now_searching = !next_text.trim().is_empty();
                    if !was_searching && now_searching {
                        this.browse_sort = this.table.read(cx).delegate().sort;
                        if this.browse_sort.is_some() {
                            this.set_table_sort(None, cx);
                        }
                    } else if was_searching && !now_searching
                        && let Some(prev) = this.browse_sort.take()
                    {
                        this.set_table_sort(Some(prev), cx);
                    }
                    this.all_offset = 0;
                    this.all_total = None;
                    this.pending_tab_restore = None;
                    if now_searching {
                        this.largest = None;
                    }
                    this.table.update(cx, |table, _| {
                        let data = table.delegate_mut();
                        data.query = next_text;
                        data.expanded.clear();
                        data.children.clear();
                    });
                    this.decorate_filters(window, cx);
                    this.refresh_suggestions(window, cx);
                    this.submit(cx);
                } else if let InputEvent::PressEnter { secondary, .. } = event {
                    this.search_enter(*secondary, window, cx);
                }
                let _ = window;
            }),
            cx.subscribe_in(&table, window, Self::results_event),
        ];
        subscriptions.push(cx.observe(&icon_size_slider, |this, slider, cx| {
            let value = slider.read(cx).value().end().round() as u16;
            this.set_icon_view(|o| o.size = value, cx);
        }));
        subscriptions.push(cx.observe(&icon_spacing_slider, |this, slider, cx| {
            let value = slider.read(cx).value().end().round() as u16;
            this.set_icon_view(|o| o.spacing = value, cx);
        }));
        for (index, slider) in opacity_sliders.iter().enumerate() {
            subscriptions.push(cx.observe(slider, move |this, slider, cx| {
                let value = slider.read(cx).value().end().round() as u16;
                if slider_value(&this.preferences, index) == value {
                    return;
                }
                set_slider(&mut this.preferences, index, value);
                this.store.save(&this.preferences);
                this.table.update(cx, |table, cx| {
                    table.delegate_mut().preferences = this.preferences.clone();
                    cx.notify();
                });
                cx.notify();
            }));
        }
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this
                    .update_in(cx, |this, window, cx| this.apply(update, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(atlas) = shell_atlas_rx.recv().await {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.atlas = atlas.clone();
                    this.table.update(cx, |table, cx| {
                        table.delegate_mut().atlas = atlas;
                        cx.notify();
                    });
                    cx.notify();
                });
            }
        })
        .detach();
        cx.spawn_in(window, async move |this,cx| {
            while let Ok(reply)=document_replies.recv().await {
                if this.update_in(cx,|this,_,cx| {
                    if !this.documents.accepts(&reply) {return;}
                    this.preview_watchdog=Task::ready(());
                    #[cfg(feature="benchmarks")]
                    crate::metrics::interaction("document_preview",serde_json::json!({"name":reply.key.file.path.file_name().map(|n|n.to_string_lossy()),"page":reply.key.page,"elapsed_ms":reply.elapsed_ms,"success":reply.result.is_ok(),"source":reply.result.as_ref().ok().map(|p|&p.info.source),"pages":reply.result.as_ref().ok().map(|p|p.info.pages),"dimensions":reply.result.as_ref().ok().map(|p|(p.info.width,p.info.height)),"sheet_rows":reply.result.as_ref().ok().and_then(|p|p.info.sheet.as_ref().map(|s|s.rows.len()))}));
                    if let Some(Ok(old))=this.document.take() && let Some(image)=old.image {this.document_images_to_drop.push(image);}
                    if let Ok(preview)=&reply.result {this.document_pages=(preview.info.pages>0).then_some(preview.info.pages);}
                    this.document=Some(reply.result);cx.notify();
                }).is_err(){break;}
            }
        }).detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(reply) = media_updates.recv().await {
                if this
                    .update_in(cx, |this, _, cx| {
                        if !this.media.accepts(&reply.key, reply.epoch) {
                            return;
                        }
                        #[cfg(feature = "benchmarks")]
                        crate::metrics::interaction("preview_ready", serde_json::json!({"name":reply.key.path.file_name().map(|n|n.to_string_lossy()),"edge":reply.key.edge,"details":reply.key.details,"image":matches!(&reply.value,media::Value::Image(Some(_)))}));
                        let removed = this.cache.lock().unwrap().insert(reply.key, reply.value);
                        #[cfg(feature="benchmarks")]
                        crate::metrics::interaction("preview_cache",serde_json::json!({"stats":this.cache.lock().unwrap().stats()}));
                        // Freed after the lists redraw; see Seek::render.
                        this.document_images_to_drop.extend(removed);
                        this.table.update(cx, |_, cx| cx.notify());
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(mut reply) = file_replies.recv().await {
                // Coalesce already available callbacks into one table update;
                // large selections must not sort/repaint once per deleted file.
                while !reply.finished {
                    let Ok(next) = file_replies.try_recv() else { break; };
                    reply.removed.extend(next.removed);
                    reply.refresh.extend(next.refresh);
                    if next.result.is_err() { reply.result = next.result; }
                    if next.progress.is_some()
                        && !matches!((&reply.progress, &next.progress), (Some(crate::file_progress::Progress::Transfer(_)), Some(crate::file_progress::Progress::Points(..))))
                    { reply.progress = next.progress; }
                    if next.history.is_some() { reply.history = next.history; }
                    reply.finished = next.finished;
                }
                reply.removed.sort();reply.removed.dedup();
                reply.refresh.sort();reply.refresh.dedup();
                if this
                    .update_in(cx, |this, window, cx| {
                        #[cfg(feature="benchmarks")]
                        crate::metrics::interaction("file_operation",serde_json::json!({"success":reply.result.is_ok(),"error":reply.result.as_ref().err(),"refresh_count":reply.refresh.len()}));
                        if !reply.removed.is_empty() {
                            this.remove_confirmed_files(&reply.removed,cx);
                            this.columns.invalidate(&reply.removed);
                            this.refresh_inactive_panes(&[],&reply.removed,cx);
                            let _=this.backend.tx.send(Command::FilesRemoved(reply.removed));
                            this.submit(cx); // Cancel earlier replies before stale indexed rows can return.
                        }
                        this.operation_progressed(reply.progress.take(), window, cx);
                        if let Some(history)=reply.history {this.operation_history=history;this.history_loading=false;}
                        if reply.finished {
                            if this.edit.as_ref().is_some_and(|edit|edit.pending){
                                if let Some(error)=reply.result.as_ref().err(){
                                    if let Some(edit)=&mut this.edit {edit.pending=false;edit.error=Some(error.clone());edit.input.update(cx,|input,cx|input.focus(window,cx));}
                                }else{this.table.read(cx).focus_handle(cx).focus(window,cx);this.edit=None;}
                            }
                            this.files_pending=this.files_pending.saturating_sub(1);
                            this.transfer=None;
                            let owner = this.op_owners.pop_front().flatten();
                            let pending_toast = this.op_toasts.pop_front().flatten();
                            this.op_verbs.pop_front();
                            let op_paths = this.op_paths.pop_front().unwrap_or_default();
                            if let Some(job) = owner.as_ref() {
                                crate::mcp::owner::finish(job, reply.result.clone());
                            }
                            if this.files_pending==0 {this.try_agent_undo(window,cx);}
                            let op_ok = reply.result.is_ok();
                            // The status bar alone hid failures: the refresh that
                            // follows any file operation replaces its message
                            // within moments, so a refused delete looked like
                            // nothing happened.
                            if let Err(error) = &reply.result && owner.is_none() {
                                this.show_toast(error.clone(), false, window, cx);
                                this.offer_unlock(op_paths, window, cx);
                            }
                            this.message=reply.result.err();
                            this.finish_organize(window,cx);
                            if op_ok && owner.is_none() && let Some(toast) = pending_toast {
                                this.finish_op_toast(toast, window, cx);
                            }
                            this.columns.invalidate(&reply.refresh);
                            this.refresh_inactive_panes(&reply.refresh,&[],cx);
                            this.refresh_capacity(cx);
                            let _ = this.backend.tx.send(Command::RefreshParents(reply.refresh));
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        crate::metrics::phase("shell_constructed");
        let check_updates = preferences.check_updates_on_startup;
        let mut this = Self {
            pane_identity: crate::pane_layout::PaneId(1),
            layout: crate::pane_layout::Node::Pane {
                id: crate::pane_layout::PaneId(1),
            },
            panes: vec![],
            pane_motion: None,
            zoomed: false,
            zoom_motion: None,
            layout_dirty: false,
            tab_drop: None,
            tab_drop_from: None,
            tab_drop_moves: 0,
            tab_drop_at: Instant::now(),
            tab_dragged: None,
            tab_lift: 0,
            tab_rects: Default::default(),
            tab_slide_from: None,
            tab_shown: None,
            split_preview: None,
            focused_doc_now: None,
            segment_motion: Default::default(),
            icon_options_open: false,
            icon_options_motion: 0,
            icon_size_slider,
            icon_spacing_slider,
            icon_resize: None,
            icon_resize_generation: 0,
            icon_resize_clear: Task::ready(()),
            split_motion: 0,
            columns: Default::default(),
            sidebar_state: Default::default(),
            doc_panes: vec![],
            reader_slot: doc_pane::ReaderTarget::QuickLook,
            close_document: None,
            column_widths: vec![],
            related: vec![],
            related_visible: false,
            related_edit: None,
            tab_group_edit: None,
            session_store: None,
            tabs: vec![tabs::Tab::initial(preferences.default_view)],
            active_tab: 0,
            folder_sizes: Default::default(),
            folder_size_task: Task::ready(()),
            git_task: Task::ready(()),
            git_checked: None,
            folder_total_pending: None,
            pick: None,
            photo_rail_pill: std::cell::Cell::new((-1., -1., 0)),
            photo_scrub_bounds: Default::default(),
            photo_scrub_hover: std::cell::Cell::new(None),
            photo_lines: None,
            swipe: Default::default(),
            swipe_fade: Task::ready(()),
            photo_scrub_firsts: std::cell::RefCell::new(std::rc::Rc::from(Vec::new())),
            photo_rail_choice: std::cell::Cell::new(None),
            photo_rail_choice_left: std::cell::Cell::new(false),
            folder_total_task: Task::ready(()),
            compare_panes: false,
            browse_together: false,
            shelf: vec![],
            file_drag: false,
            shelf_shown: std::cell::Cell::new(shelf::Shown::default()),
            compared: None,
            next_tab_id: 3,
            restoring_input: None,
            pending_tab_restore: None,
            pending_reveal_path: None,
            tab_motion: 0,
            closing_tab: None,
            closed_tabs: vec![],
            motion_enabled: crate::instance::motion_enabled(),
            tab_motion_started: std::time::Instant::now(),
            backend,
            input,
            table,
            result_pane,
            status: Status {
                catching_up: true,
                ..Default::default()
            },
            scope: None,
            favorites: crate::backend::favorites(),
            roots: if preferences.indexed_locations.is_empty() {
                crate::backend::drives()
            } else {
                preferences.indexed_locations.clone()
            },
            places: places_view::State::new(),
            command_form,
            command_run: None,
            command_run_revision: 0,
            command_run_focus: cx.focus_handle(),
            tab_hover: None,
            tab_hover_task: Task::ready(()),
            image_job: None,
            pdf_job: None,
            ask: None,
            ask_again: None,
            helpers: None,
            image_job_focus: cx.focus_handle(),
            picture_edit: None,
            video_edit: None,
            video_cache: Vec::new(),
            video_prewarm_path: None,
            video_prewarm_cancel: None,
            video_prewarm_started: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            video_prewarm_gen: 0,
            video_prewarm_failed: Vec::new(),
            drag_hover: None,
            drag_hover_task: Task::ready(()),
            show_hidden: preferences.show_hidden,
            sidebar: true,
            sidebar_from: interface::SIDEBAR,
            sidebar_width: Arc::new(std::sync::atomic::AtomicU32::new(interface::SIDEBAR.to_bits())),
            sidebar_motion: 0,
            message: None,
            history: vec![(String::new(), None)],
            history_position: 0,
            subscriptions,
            command_palette: None,
            settings: false,
            settings_tab: 0,
            settings_focus: cx.focus_handle(),
            page_focus: cx.focus_handle(),
            settings_search,
            opacity_sliders,
            opacity_focus: std::array::from_fn(|_| cx.focus_handle()),
            settings_open_motion: 0,
            settings_page_motion: 0,
            helper: crate::backend::HelperState::default(),
            view: preferences.default_view,
            view_motion: 0,
            preferences,
            store,
            atlas,
            media,
            cache,
            visible,
            extra,
            panel: true,
            info_motion: 0,
            info_closing: false,
            info_from: 1.,
            info_progress: Arc::new(std::sync::atomic::AtomicU32::new(1f32.to_bits())),
            info_close_task: Task::ready(()),
            preview_enlarged: false,
            quick_look_row: None,
            quick_look_return: None,
            show_hidden_locations: false,
            editing_locations: false,
            storage_page: None,
            this_pc: None,
            storage_cache: Default::default(),
            storage_warm_started: false,
            cleanup: Default::default(),
            duplicates: Default::default(),
            similar: Default::default(),
            worktrees_page: None,
            worktrees_warm_started: false,
            agents: Default::default(),
            quick_look_motion: 0,
            quick_look_zoom: None,
            quick_look_pan_offset: Point::default(),
            quick_look_pan_limits: std::cell::Cell::new(Point::default()),
            quick_look_viewport: std::rc::Rc::new(std::cell::Cell::new(None)),
            quick_look_pan: None,
            quick_look_closing: false,
            quick_look_close_task: Task::ready(()),
            preview_focus: cx.focus_handle(),
            all_offset: 0,
            all_total: None,
            preview_watchdog: Task::ready(()),
            entered: Instant::now(),
            background: None,
            background_request: None,
            grain: crate::background::grain_tile(),
            background_task: Task::ready(()),
            info_resizing: false,
            inspector: inspector_view::State::new(),
            info_pretty: None,
            info_env_reveal: None,
            info_editor: None,
            info_text_cache: None,
            info_scroll: ScrollHandle::new(),
            share: None,
            text_reader: text_reader::State::new(),
            documents,
            document_key: None,
            document_pages: None,
            document: None,
            document_images_to_drop: vec![],
            images_freed_after_refresh: vec![],
            photo_months: None,
            quitting: false,
            opened_for_app: None,
            sort_open: false,
            browse_sort: None,
            grid_scroll: UniformListScrollHandle::new(),
            grid_columns: 4,
            custom_locations,
            locations_input,
            exclusions_input,
            cache_epoch: 0,
            applied_view: None,
            files,
            operation_history: Ok(crate::operation_journal::Snapshot::default()),
            history_open: false,
            history_loading: false,
            files_pending: 0,
            transfer: None,
            op_owners: Default::default(),
            op_toasts: Default::default(),
            next_op_owner: None,
            pending_agent_undo: None,
            agent_undo_refreshed: false,
            history_focus: cx.focus_handle(),
            history_previous: None,
            edit: None,
            permanent_delete: None,
            unlock: None,
            op_paths: Default::default(),
            op_verbs: Default::default(),
            organize: None,
            organizing: false,
            toast: None,
            toast_generation: 0,
            largest: None,
            normal_results: None,
            suggestions: None,
            suggestion_dismiss: None,
            suggestion_origin: Point::default(),
            suggestions_at_search: false,
            suggestion_width: px(420.),
            content_mode: false,
            live_folders: Default::default(),
            content_failures: vec![],
            content_locations_input,
            tab_complete_cycle: None,
            tree_collapse_task: Task::ready(()),
            app_updates: crate::updater::State::default(),
        };
        let mut restored_tabs = false;
        match session {
            Ok(saved) => {
                // With "Reopen windows as they were" off, Seek starts with
                // one pane; the layout is still remembered for turning it on.
                let restored = saved
                    .filter(|_| this.preferences.restore_layout)
                    .map(|saved| {
                        this.restore_saved_tabs(saved, initial_rows.try_recv().ok(), window, cx)
                    })
                    .transpose();
                match restored {
                    Ok(applied) => {
                        restored_tabs = applied.is_some();
                        this.session_store = Some(crate::pane_session::Store::new(
                            this.store.directory.as_ref().clone(),
                            cx,
                        ));
                    }
                    Err(error) => eprintln!("Pane session preserved without replacement: {error}"),
                }
            }
            Err(error) => eprintln!("Pane session preserved without replacement: {error}"),
        }
        if !restored_tabs {
            this.submit(cx);
        } else {
            // A large folder may still be read when the window is ready:
            // show its rows as soon as they are, unless the backend's came first.
            if this.table.read(cx).delegate().base_rows.is_empty() {
                cx.spawn(async move |this, cx| {
                    if let Ok((folder, rows)) = initial_rows.recv().await {
                        let _ = this.update(cx, |this, cx| this.show_initial_rows(folder, rows, cx));
                    }
                })
                .detach();
            }
            // Safety net for restored sessions: icons, thumbnails and late
            // listings stream in during the first seconds, which is when a
            // stale replayed list was seen. Redraw every view from scratch
            // once things have settled; it costs one frame.
            cx.spawn_in(window, async move |_, cx| {
                for secs in [2, 5] {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(secs))
                        .await;
                    if cx.update(|window, _| window.refresh()).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        this.refresh_background(cx);
        this.refresh_places(cx);
        #[cfg(debug_assertions)]
        if let Some(release) = crate::updater::preview() {
            this.app_updates.available = Some(release);
        }
        // Find the coding agents in the background now, so Settings > Agents
        // is complete the first time it opens.
        {
            let owner = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = owner.update(cx, |this, cx| this.prefetch_agents(cx));
            });
        }
        if check_updates {
            let owner = cx.entity().downgrade();
            window.on_next_frame(move |_, cx| {
                let _ = owner.update(cx, |this, cx| this.check_for_updates(cx));
            });
            // Seek often stays open for days: check again every six hours
            // while the setting is on and nothing is already found or staged.
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(std::time::Duration::from_secs(6 * 60 * 60)).await;
                    let Ok(()) = this.update(cx, |this, cx| {
                        if this.preferences.check_updates_on_startup
                            && this.app_updates.available.is_none()
                            && this.app_updates.staged.is_none()
                        {
                            this.check_for_updates(cx);
                        }
                    }) else {
                        return;
                    };
                }
            })
            .detach();
        }
        this.start_live_folders(cx);
        this
    }
    /// Whether `item` sits in the folder opened here moments ago: Windows
    /// opens an item's folder first, then names the item.
    fn folder_just_shown(&self, item: &std::path::Path) -> bool {
        self.opened_for_app.as_ref().is_some_and(|(folder, at)| {
            at.elapsed() < std::time::Duration::from_secs(8)
                && item.parent().is_some_and(|parent| paths_same_ci(parent, folder))
        })
    }
    /// Exit Seek.
    /// Closing the last window saves the index and exits (main.rs).
    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quitting = true;
        self.remember_session(cx);
        if cx.windows().len() <= 1 {
            crate::instance::hide_for_exit(window);
        }
        window.remove_window();
    }
    fn submit(&mut self, cx: &mut Context<Self>) {
        self.remember_session(cx);
        self.content_failures.clear();
        let text = self.input.read(cx).value().to_string();
        if crate::location::address(&text).is_some() {
            // Cancel any previous scan, but do not send this address to either
            // filename or document-content search while the user is typing.
            self.backend.generation.fetch_add(1, Ordering::Relaxed);
            self.message = Some("Press Enter to open this folder".into());
            self.table.update(cx, |table, cx| {
                let data = table.delegate_mut();
                data.rows = Arc::new(vec![]);
                data.base_rows = Arc::new(vec![]);
                // The address menu already says it (Open folder …), and a
                // line half under the menu read badly; the bar keeps it.
                data.empty_message = "".into();
                table.refresh(cx);
            });
            cx.notify();
            return;
        }
        self.message = self.content_mode.then(|| "Searching contents…".into());
        let (started, native_input) = crate::metrics::input_start();
        let generation = self.backend.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.backend.tx.send(Command::Search(Request {
            all_offset: self.all_offset,
            text: self.input.read(cx).value().to_string(),
            scope: self.scope.clone(),
            show_hidden: self.show_hidden,
            exclusions: self.preferences.exclusions.clone(),
            expanded: self
                .table
                .read(cx)
                .delegate()
                .expanded
                .iter()
                .cloned()
                .collect(),
            generation,
            started: Some(started),
            native_input,
            largest: self.largest,
            content: self.content_mode,
            content_locations: self.preferences.content_locations.clone(),
            remember_document_text: self.preferences.remember_document_text,
        }));
    }
    fn decorate_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.content_mode {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        if !text.ends_with(char::is_whitespace) {
            return;
        }
        let mut content = InputContent::new(text.clone());
        for (range, word) in seek_engine::query::query_words(&text) {
            let filter = word.as_str();
            if let Some((key, value)) = filter.split_once(':')
                && [
                    "ext", "type", "kind", "in", "size", "mtime", "path", "limit",
                ]
                .contains(&key)
                && !value.is_empty()
                && let Ok(next) = content.clone().with_token(
                    range.clone(),
                    InlineToken::new(filter.to_string(), text[range].to_string()).with_label(
                        if ["type", "kind", "ext"].contains(&key) {
                            crate::kinds::filter_label(filter)
                        } else {
                            format!("{key}: {value}")
                        },
                    ),
                )
            {
                content = next;
            }
        }
        self.input
            .update(cx, |input, cx| input.decorate_existing_text(content, cx));
        let _ = window;
    }
    /// The restored folder's rows from the start-up read, when they arrive
    /// after the window: shown if the view is still that folder and empty.
    fn show_initial_rows(&mut self, folder: PathBuf, rows: Vec<Row>, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if self.scope.as_ref() != Some(&folder)
            || !text.trim().is_empty()
            || self.content_mode
            || self.largest.is_some()
            || !self.table.read(cx).delegate().base_rows.is_empty()
        {
            return;
        }
        crate::metrics::interaction("restored_rows", serde_json::json!({"rows": rows.len()}));
        crate::launch::warm(rows.iter().map(|r| r.file.path.as_path()));
        let message = if rows.is_empty() {
            crate::browse::nothing_in(&folder)
        } else {
            "Folder contents"
        };
        self.table.update(cx, |table, cx| {
            let data = table.delegate_mut();
            data.base_rows = Arc::new(rows);
            data.empty_message = message.into();
            data.query = text.clone();
            data.content = false;
            data.sorted();
            table.refresh(cx);
        });
        self.applied_view = Some((
            text,
            self.scope.clone(),
            self.show_hidden,
            self.preferences.exclusions.clone(),
            self.largest,
            self.content_mode,
        ));
        self.restore_tab_viewport(cx);
        self.measure_folders(cx);
        self.refresh_git(cx);
        cx.notify();
    }
    fn apply(&mut self, update: Update, _window: &mut Window, cx: &mut Context<Self>) {
        let _profile = crate::metrics::span("apply_results");
        if update.generation != self.backend.generation.load(Ordering::Relaxed) {
            return;
        }
        // Rows for another folder, query or mode never replace this view's.
        if let Some(view) = &update.view
            && !view.matches(
                self.scope.as_deref(),
                self.input.read(cx).value().as_str(),
                self.content_mode,
            )
        {
            crate::metrics::interaction(
                "rejected_rows",
                serde_json::json!({"for": view.scope, "shown": self.scope, "rows": update.rows.len()}),
            );
            return;
        }
        if self.message.as_deref() == Some("Rebuilding the current indexed locations…")
            && !update.status.catching_up
            && update.status.catch_up_ms != self.status.catch_up_ms
        {
            self.message = None;
        }
        // Storage opened while the index was catching up shows what was there
        // before: measure it again now that it has.
        let caught_up = self.status.catching_up && update.status.ready && !update.status.catching_up;
        self.status = update.status;
        if caught_up {
            self.storage_cache.clear();
            if let Some(page) = &self.storage_page {
                let scope = page.scope.clone();
                self.measure_storage_again(scope, cx);
            }
        }
        // Fetch the icons of file types these rows bring, once per type, so
        // they appear with the rows instead of file by file while scrolling.
        // Looking through 100,000 rows for their types is done off this thread.
        if !update.rows.is_empty() || !update.children.is_empty() {
            let scanned: Vec<Row> = update
                .rows
                .iter()
                .chain(update.children.values().flatten())
                .cloned()
                .collect();
            let job = cx.background_executor().spawn(async move {
                let types = crate::icons::unfetched_types(
                    scanned
                        .iter()
                        .map(|row| (row.file.path.as_path(), row.file.kind & 3 == seek_engine::walk::KIND_DIR)),
                );
                let fetched = !types.is_empty();
                if fetched {
                    crate::icons::fetch_types(types);
                }
                fetched
            });
            cx.spawn(async move |this, cx| {
                if job.await {
                    let _ = this.update(cx, |this, cx| {
                        this.table.update(cx, |_, cx| cx.notify());
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        // Progress-only replies do not replace rows or their matching page count.
        if !update.progress_only {
            self.all_total = update.all_total;
        }
        self.content_failures = update.content_failures;
        // Revalidate visible files on the worker only when the rows change
        // (below); unchanged rows keep their icons and thumbnails.
        let epoch_changed = self.cache_epoch != update.cache_epoch;
        self.cache_epoch = update.cache_epoch;
        self.helper = update.helper;
        self.favorites = update.favorites;
        self.roots = update.roots;
        self.refresh_places(cx);
        self.prewarm_storage(cx);
        self.prewarm_worktrees(cx);
        self.refresh_command_palette(cx);
        if update.message.is_some() {
            self.message = update.message.clone();
        }
        if update.progress_only {
            cx.notify();
            return;
        }
        let text = self.input.read(cx).value().to_string();
        if self.scope.is_some() && text.trim().is_empty() && !self.content_mode {
            // A folder's programs are checked by Windows now, not on Enter.
            crate::launch::warm(update.rows.iter().map(|r| r.file.path.as_path()));
        }
        crate::metrics::applied(
            update.generation,
            update.started,
            update.native_input,
            &text,
            &update.rows,
            &self.status,
            _window.is_a11y_active(),
        );
        let view = (
            text.clone(),
            self.scope.clone(),
            self.show_hidden,
            self.preferences.exclusions.clone(),
            self.largest,
            self.content_mode,
        );
        let same_view = self.applied_view.as_ref() == Some(&view);
        self.applied_view = Some(view);
        // A refresh that returns the rows already shown (common while the index
        // catches up) only updates the status: no table rebuild, no resort.
        if same_view
            && update.children.is_empty()
            && self.table.read(cx).delegate().children.is_empty()
            && Row::same_rows(&self.table.read(cx).delegate().base_rows, &update.rows)
        {
            if self.table.read(cx).delegate().empty_message.as_str()
                != update.message.as_deref().unwrap_or("No matching files")
            {
                let message = update
                    .message
                    .clone()
                    .unwrap_or_else(|| "No matching files".into());
                self.table
                    .update(cx, |table, _| table.delegate_mut().empty_message = message);
            }
            cx.notify();
            return;
        }
        if epoch_changed {
            self.media.force();
        }
        let selected = self.selected(cx).map(|row| row.file.path.clone());
        let grid_height =
            interface::grid_row_height(self.view, self.icon_view_for(self.pane_identity));
        let grid_top = scroll_top(&self.grid_scroll, grid_height);
        // The item at the top, and the line it stood on.
        let grid_anchor = (same_view && grid_top > 0)
            .then(|| {
                let index = self.grid_line_start(grid_top);
                let rows = &self.table.read(cx).delegate().rows;
                rows.get(index).map(|r| (r.file.path.clone(), self.grid_line(index)))
            })
            .flatten();
        let pending_reveal = self
            .pending_reveal_path
            .as_ref()
            .filter(|(_, parent)| {
                self.scope
                    .as_deref()
                    .is_some_and(|s| paths_same_ci(s, parent))
            })
            .map(|(target, _)| target.clone());
        let mut revealed_index = None;
        self.table.update(cx, |table, cx| {
            let row_height = gpui_component::Size::Small.table_row_height();
            let top = scroll_top(&table.vertical_scroll_handle, row_height);
            // Scrolled down, the rows in view stay put when items are added
            // above; at the top, the list stays at the top, so something new
            // (a finished download) is seen.
            let anchor = (same_view && top > 0)
                .then(|| table.delegate().rows.get(top).map(|r| r.file.path.clone()))
                .flatten();
            let pending = table
                .vertical_scroll_handle
                .0
                .borrow()
                .deferred_scroll_to_item;
            table.delegate_mut().empty_message = update
                .message
                .clone()
                .unwrap_or_else(|| "No matching files".into());
            let mut rows = update.rows;
            if self.preferences.folder_sizes {
                apply_folder_sizes(&mut rows, &self.folder_sizes);
            }
            table.delegate_mut().base_rows = Arc::new(rows);
            table.delegate_mut().children = update.children;
            table.delegate_mut().query = text;
            table.delegate_mut().content = self.content_mode;
            table.delegate_mut().sorted();
            {
                let data = table.delegate_mut();
                if !data.selected_many.is_empty() {
                    let existing = data
                        .rows
                        .iter()
                        .map(|r| r.file.path.as_path())
                        .collect::<std::collections::HashSet<_>>();
                    data.selected_many
                        .retain(|p| existing.contains(p.as_path()));
                }
            }
            table.delegate().refresh_media();
            if let Some(target) = pending_reveal.as_deref()
                && let Some(index) = reveal_match_index(&table.delegate().rows, target)
            {
                revealed_index = Some(index);
                let matched_path = table.delegate().rows[index].file.path.clone();
                {
                    let data = table.delegate_mut();
                    data.selected_many.clear();
                    data.selected_many.insert(matched_path.clone());
                    data.selection_anchor = Some(matched_path.clone());
                    data.drag_paths = Arc::new(vec![matched_path]);
                }
                table.set_selected_row(index, cx);
                table.scroll_to_row(index, cx);
                table.refresh(cx);
                return;
            }
            let selected = selected.and_then(|path| {
                table
                    .delegate()
                    .rows
                    .iter()
                    .position(|row| row.file.path == path)
            });
            if selected != table.selected_row() {
                if let Some(index) = selected {
                    table.set_selected_row(index, cx);
                } else {
                    table.clear_selection(cx);
                }
            }
            // Restoring selection after a background update must not reveal it
            // again; the user may deliberately be scrolling somewhere else.
            table
                .vertical_scroll_handle
                .0
                .borrow_mut()
                .deferred_scroll_to_item = pending;
            if let Some(path) = anchor
                && let Some(index) = table
                    .delegate()
                    .rows
                    .iter()
                    .position(|r| r.file.path == path)
            {
                keep_scroll_anchor(&table.vertical_scroll_handle, top, index, row_height);
            }
            if !same_view {
                table.scroll_to_row(0, cx);
            }
            table.refresh(cx);
        });
        if let Some(index) = revealed_index {
            self.pending_reveal_path = None;
            self.grid_scroll.scroll_to_item(self.grid_line(index), ScrollStrategy::Center);
        } else {
            if pending_reveal.is_some()
                && update.message.is_none()
                && !self.table.read(cx).delegate().rows.is_empty()
            {
                self.pending_reveal_path = None;
            }
            if let Some((path, was)) = grid_anchor
                && let Some(index) = self
                    .table
                    .read(cx)
                    .delegate()
                    .rows
                    .iter()
                    .position(|r| r.file.path == path)
            {
                keep_scroll_anchor(
                    &self.grid_scroll,
                    was,
                    self.grid_line(index),
                    grid_height,
                );
            }
            if !same_view {
                self.grid_scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
        }
        self.restore_tab_viewport(cx);
        self.refresh_preview(cx);
        self.measure_folders(cx);
        self.refresh_git(cx);
        #[cfg(feature = "benchmarks")]
        crate::metrics::interaction(
            "tree_rows",
            serde_json::json!({"rows":self.table.read(cx).delegate().rows.iter().take(TRACE_ROWS).map(|r|&r.name).collect::<Vec<_>>(),"depths":self.table.read(cx).delegate().depths.iter().take(TRACE_ROWS).collect::<Vec<_>>(),"total":self.table.read(cx).delegate().rows.len(),"expanded":self.table.read(cx).delegate().expanded.len()}),
        );
        cx.notify();
    }
    fn selected(&self, cx: &App) -> Option<Row> {
        // The index may temporarily omit a file during atomic replacement.
        // Keep Quick Look identity independent of the browser's changing row indexes.
        if self.preview_enlarged
            && let Some(row) = &self.quick_look_row
        {
            return Some(row.clone());
        }
        let table = self.table.read(cx);
        table.delegate().rows.get(table.selected_row()?).cloned()
    }
    fn open_selected(&mut self, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        crate::launch::trace("open_selected");
        // In another app's dialog, Enter on several items picks them all
        // (Open), instead of opening the first.
        if !reveal && self.pick.is_some() && self.table.read(cx).delegate().selected_many.len() > 1 {
            self.accept_pick(window, cx);
            return;
        }
        let row = self
            .selected(cx)
            .or_else(|| self.table.read(cx).delegate().rows.first().cloned());
        if let Some(row) = row {
            let path = row.file.path.clone();
            let zip_file = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
            if !reveal
                && row.file.kind & 3 != seek_engine::walk::KIND_DIR
                && !zip_file
                && self.pick_opened(&path, window, cx)
            {
                // Another app's dialog took the file.
            } else if !reveal && (row.file.kind & 3 == seek_engine::walk::KIND_DIR || zip_file) {
                // ZIP files open like folders, read-only.
                self.scope_to(Some(path), window, cx);
            } else if let Some((zip, _)) = crate::archive::split(&path).filter(|(_, i)| !i.is_empty()) {
                if reveal {
                    self.backend.open(zip, true);
                } else {
                    // Opening a file inside a ZIP extracts just that file to
                    // a private temporary folder first.
                    let job = cx
                        .background_executor()
                        .spawn(async move { crate::archive::extract_one(&path) });
                    cx.spawn(async move |this, cx| {
                        let result = job.await;
                        let _ = this.update(cx, |this, cx| match result {
                            Ok(copy) => {
                                this.backend.open(copy, false);
                            }
                            Err(error) => {
                                this.message = Some(error);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            } else {
                self.backend.open(path, reveal);
                if !reveal {
                    self.watch_starting(cx);
                }
            }
        }
    }
    /// Repaints the status bar while a program handed to Windows is still
    /// starting, so its note comes and goes on time.
    fn watch_starting(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // The launch thread marks the program a moment after Enter.
            cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
            for _ in 0..240 {
                let starting = crate::launch::starting();
                if this.update(cx, |_, cx| cx.notify()).is_err() || !starting {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
            }
        })
        .detach();
    }
    fn remember(&mut self, cx: &App) {
        let next = (self.input.read(cx).value().to_string(), self.scope.clone());
        let search = crate::settings::Search {
            query: next.0.clone(),
            scope: next.1.clone(),
            content: self.content_mode,
        };
        if !search.query.trim().is_empty()
            && self.preferences.recent_searches.first() != Some(&search)
        {
            crate::settings::retain_search(&mut self.preferences.recent_searches, search, 16);
            self.store.save(&self.preferences);
        }
        if self.history.get(self.history_position) != Some(&next) {
            self.history.truncate(self.history_position + 1);
            self.history.push(next);
            if self.history.len() > 32 {
                self.history.remove(0);
            }
            self.history_position = self.history.len() - 1;
        }
    }
    /// Keep the open folder's view and sort, after the user changed either.
    pub(super) fn remember_folder_look(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |t, _| t.delegate_mut().sort_touched = false);
        self.record_folder_look(cx);
    }
    fn record_folder_look(&mut self, cx: &mut Context<Self>) {
        if !self.preferences.remember_folder_looks
            || self.content_mode
            || self.largest.is_some()
            || !self.input.read(cx).value().trim().is_empty()
        {
            return;
        }
        let Some(folder) = self.scope.clone() else {
            return;
        };
        let sort = self
            .table
            .read(cx)
            .delegate()
            .sort
            .map(|(column, direction)| (column, direction == ColumnSort::Descending));
        if crate::folder_looks::record(&mut self.preferences.folder_looks, &folder, self.view, sort) {
            self.store.save(&self.preferences);
        }
    }
    /// Before leaving a folder: keep a header sort the user chose in it.
    fn keep_touched_sort(&mut self, cx: &mut Context<Self>) {
        let touched = self
            .table
            .update(cx, |t, _| std::mem::take(&mut t.delegate_mut().sort_touched));
        if touched {
            self.record_folder_look(cx);
        }
    }
    /// After entering a folder: its remembered view and sort, if any.
    fn restore_folder_look(&mut self, cx: &mut Context<Self>) {
        if !self.preferences.remember_folder_looks {
            return;
        }
        let Some(look) = self
            .scope
            .as_deref()
            .and_then(|folder| crate::folder_looks::find(&self.preferences.folder_looks, folder))
            .cloned()
        else {
            return;
        };
        self.view = look.view;
        let sort = look.sort.map(|(column, descending)| {
            (column, if descending { ColumnSort::Descending } else { ColumnSort::Ascending })
        });
        self.set_table_sort(sort, cx);
        self.table.update(cx, |t, _| t.delegate_mut().sort_touched = false);
    }
    fn scope_to(&mut self, scope: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_touched_sort(cx);
        let from = self.scope.clone();
        self.follow_in_other_pane(from.as_deref(), scope.as_deref(), cx);
        if self.scope != scope || self.on_page() {
            self.view_motion = self.view_motion.wrapping_add(1);
        }
        self.close_storage();
        self.close_worktrees();
        // A Photos date filter belongs to the folder it was chosen in.
        if self.scope != scope {
            self.table.update(cx, |table, _| table.delegate_mut().photo_period = None);
        }
        // Keep the current search as a history entry before clearing it.
        self.remember(cx);
        self.all_offset = 0;
        self.all_total = None;
        self.pending_tab_restore = None;
        self.pending_reveal_path = None;
        self.content_mode = false;
        self.largest = None;
        self.suggestions = None;
        let loading = if scope.is_some() { "Indexing this folder..." } else { "Loading all locations..." };
        self.message = Some(loading.into());
        self.table.update(cx, |table, _| {
            table.delegate_mut().expanded.clear();
            table.delegate_mut().children.clear();
        });
        self.table.update(cx, |table, cx| {
            let rows = table.delegate_mut();
            rows.base_rows = Arc::new(vec![]);
            rows.rows = Arc::new(vec![]);
            rows.empty_message = loading.into();
            table.refresh(cx);
        });
        self.scope = scope;
        self.restore_folder_look(cx);
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.submit(cx);
        self.remember(cx);
        cx.notify();
    }

    /// Jump to `path`'s parent folder inside Seek, select `path`, and scroll
    /// it into view (Phase 11.7).
    pub(super) fn show_in_folder(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
        else {
            return;
        };
        self.settings = false;
        if self.preview_enlarged {
            self.close_quick_look(window, cx);
        }
        let already_in_parent = self.scope.as_deref().is_some_and(|s| paths_same_ci(s, &parent))
            && self.input.read(cx).value().trim().is_empty()
            && !self.content_mode
            && self.largest.is_none()
            && !self.on_page();
        if already_in_parent {
            let mut found = None;
            self.table.update(cx, |table, cx| {
                if let Some(index) = reveal_match_index(&table.delegate().rows, &path) {
                    found = Some(index);
                    let matched_path = table.delegate().rows[index].file.path.clone();
                    {
                        let data = table.delegate_mut();
                        data.selected_many.clear();
                        data.selected_many.insert(matched_path.clone());
                        data.selection_anchor = Some(matched_path.clone());
                        data.drag_paths = Arc::new(vec![matched_path]);
                    }
                    table.set_selected_row(index, cx);
                    table.scroll_to_row(index, cx);
                    table.refresh(cx);
                }
            });
            if let Some(index) = found {
                self.pending_reveal_path = None;
                self.grid_scroll.scroll_to_item(self.grid_line(index), ScrollStrategy::Center);
                self.table.read(cx).focus_handle(cx).focus(window, cx);
                self.refresh_preview(cx);
                cx.notify();
                return;
            }
        }
        self.scope_to(Some(parent.clone()), window, cx);
        self.pending_reveal_path = Some((path, parent));
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }
    /// Enter in the search box: open a typed address; with the suggestions
    /// showing, take the first one ("Name contains ..."); otherwise open the
    /// selected result (Ctrl+Enter: the secondary open).
    fn search_enter(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_address(window, cx) {
            return;
        }
        // Enter never chooses "Name contains" (its exact text, "background
        // resear", missed what the search had found), and never opens a
        // file straight from typing: it selects the top result and moves
        // to the list, where Enter again opens it and Space looks inside.
        if self.suggestions.is_some() && self.suggestions_at_search {
            self.suggestions = None;
            cx.notify();
        }
        if self.selected(cx).is_none() && !self.preview_enlarged {
            let has_rows = !self.table.read(cx).delegate().rows.is_empty();
            if has_rows {
                self.table.update(cx, |table, cx| {
                    let data = table.delegate_mut();
                    let first = data.rows[0].file.path.clone();
                    data.selected_many = std::iter::once(first.clone()).collect();
                    data.selection_anchor = Some(first.clone());
                    data.drag_paths = Arc::new(vec![first]);
                    table.set_selected_row(0, cx);
                    table.scroll_to_row(0, cx);
                    cx.notify();
                });
                self.table.read(cx).focus_handle(cx).focus(window, cx);
                cx.notify();
            }
            return;
        }
        self.open_selected(secondary, window, cx);
        self.remember(cx);
    }
    fn open_address(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.input.read(cx).value().to_string();
        let Some(result) = crate::location::address(&text) else {
            return false;
        };
        match result {
            Ok(path) if crate::network::server_of(&path).is_some() || path.is_dir() => self.scope_to(Some(path), window, cx),
            // A file: open its parent folder with that exact file selected and scrolled into view.
            Ok(path) if path.is_file() && path.parent().is_some() => {
                self.show_in_folder(path, window, cx);
            }
            Ok(path) => {
                self.message = Some(format!("{} doesn't exist", path.display()));
                cx.notify();
            }
            Err(error) => {
                self.message = Some(error);
                cx.notify();
            }
        }
        true
    }

    /// Ctrl+V (or Paste) into the search box with an address on the
    /// clipboard that names an existing folder or file opens it at once;
    /// anything else pastes as usual. Only a real paste does this, never text
    /// Seek restores itself when switching tabs, panes or history.
    pub(super) fn paste_address(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.input.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        match crate::location::address(&text) {
            Some(Ok(path)) if path.exists() => {
                let text = text.trim().to_string();
                self.input.update(cx, |input, cx| input.set_value(text, window, cx));
                self.open_address(window, cx)
            }
            _ => false,
        }
    }
    /// Close Storage / Worktrees tool pages and return seamlessly to the
    /// active tab's folder without losing directory scope, scroll, or selection.
    pub(super) fn close_tool_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.on_page() {
            return false;
        }
        self.close_storage();
        self.close_worktrees();
        self.view_motion = self.view_motion.wrapping_add(1);
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
        true
    }
    /// Short label for the active folder that Back from Storage/Worktrees returns to.
    pub(super) fn return_folder_label(&self) -> String {
        match &self.scope {
            Some(path) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| {
                    path.to_string_lossy()
                        .trim_start_matches(r"\\?\")
                        .to_string()
                }),
            None => "All locations".to_string(),
        }
    }
    /// Alt+Left / Alt+Right / Alt+Up: what the Back and Forward buttons do,
    /// only when they could, and the folder above.
    fn navigate_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let on_tool_page = self.on_page();
        match key {
            "left" if self.history_position > 0 || on_tool_page => self.history(-1, window, cx),
            "right" if self.history_position + 1 < self.history.len() && !on_tool_page => {
                self.history(1, window, cx)
            }
            "up" => {
                // Above a drive is the PC itself.
                if !on_tool_page && self.scope.as_deref().is_some_and(crate::drives::is_drive) {
                    self.open_this_pc(window, cx);
                } else if let Some(parent) = self.scope.as_ref().and_then(|scope| crate::network::above(scope)) {
                    let from = self.scope.clone();
                    self.scope_to(Some(parent), window, cx);
                    // The folder just left stays selected, as in Explorer.
                    if let Some(from) = from {
                        self.pending_reveal_path = crate::network::above(&from).map(|above| (from.clone(), above));
                    }
                }
            }
            _ => {}
        }
    }
    fn history(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        if direction < 0 && self.close_tool_pages(window, cx) {
            return;
        }
        self.keep_touched_sort(cx);
        self.close_storage();
        self.close_worktrees();
        self.history_position = self
            .history_position
            .saturating_add_signed(direction)
            .min(self.history.len() - 1);
        let (text, scope) = self.history[self.history_position].clone();
        self.table.update(cx, |table, _| {
            table.delegate_mut().expanded.clear();
            table.delegate_mut().children.clear();
        });
        self.scope = scope;
        if text.trim().is_empty() {
            self.restore_folder_look(cx);
        }
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.submit(cx);
        cx.notify();
    }
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.permanent_delete.is_some() {
            self.cancel_permanent_delete(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.suggestions.take().is_some() {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        if self.settings {
            self.settings = false;
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        if self.close_tool_pages(window, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.input.read(cx).value().is_empty() {
            self.input
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.submit(cx);
        } else {
            self.clear_selected_files(cx);
            #[cfg(feature = "benchmarks")]
            crate::metrics::interaction("selection_cleared", serde_json::json!({}));
        }
        cx.notify();
        cx.stop_propagation();
    }
    fn button_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.history_open || self.command_palette.is_some() {
            return;
        }
        if self.preview_enlarged && self.text_reader_focused(window, cx) {
            return;
        }
        if !matches!(event.keystroke.key.as_str(), "left" | "right")
            || event.keystroke.modifiers.control
            || event.keystroke.modifiers.alt
        {
            return;
        }
        if self.permanent_delete.is_some()
            || self.organize.is_some()
            || gpui_component::WindowExt::has_active_dialog(window, cx)
        {
            return;
        }
        if gpui_component::WindowExt::focused_input(window, cx).is_some() {
            return;
        }
        if self.edit.as_ref().is_some_and(|e| {
            e.input
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
                || e.batch.as_ref().is_some_and(|batch| {
                    batch
                        .second
                        .read(cx)
                        .focus_handle(cx)
                        .contains_focused(window, cx)
                })
        }) {
            return;
        }
        if self
            .input
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx)
            || self
                .table
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            return;
        }
        if [
            &self.settings_search,
            &self.locations_input,
            &self.exclusions_input,
            &self.content_locations_input,
        ]
        .iter()
        .any(|i| i.read(cx).focus_handle(cx).contains_focused(window, cx))
        {
            return;
        }
        for _ in 0..128 {
            if event.keystroke.key == "left" {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            if !self.settings || self.settings_focus.contains_focused(window, cx) {
                break;
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
    /// Whether an open menu, other than the search suggestions, has the focus.
    fn menu_has_keys(&self, window: &Window) -> bool {
        self.suggestions.is_none() && window.context_stack().iter().any(|context| context.contains("PopupMenu"))
    }
    pub(super) fn escape_action(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.menu_has_keys(window) {
            return false;
        }
        if self.cancel_group_name(window, cx) || self.cancel_group_edit(window, cx) || self.cancel_chip_edit(cx) {
            return true;
        }
        if self.command_run.is_some() {
            self.close_command_result(window, cx);
            return true;
        }
        if cx.has_active_drag() {
            self.clear_split_preview();
            self.tab_drop = None;
            cx.stop_active_drag(window);
            self.drag_hover = None;
            self.drag_hover_task = Task::ready(());
            cx.notify();
            return true;
        }
        use gpui_component::WindowExt;
        if self.history_open {
            self.close_operation_history(window, cx);
            return true;
        }
        if self.image_job.is_some() {
            self.close_image_tool(window, cx);
            return true;
        }
        if self.pdf_job.is_some() {
            self.close_pdf_tool(window, cx);
            return true;
        }
        if self.ask.is_some() {
            self.close_ask(window, cx);
            return true;
        }
        if self.icon_options_open {
            self.icon_options_open = false;
            cx.notify();
            return true;
        }
        if self.command_palette.is_some() {
            self.close_command_palette(window, cx);
            return true;
        }
        if self.permanent_delete.is_some() {
            self.cancel_permanent_delete(window, cx);
            return true;
        }
        if self.organize.is_some() {
            self.close_organize(window, cx);
            return true;
        }
        if window.has_active_dialog(cx) {
            return false;
        }
        if self.edit.is_some() {
            self.cancel_file_edit(window, cx);
            return true;
        }
        if self.preview_enlarged {
            if !self.escape_text_reader(window, cx) {
                self.close_quick_look(window, cx);
            }
            return true;
        }
        // Several files chosen: Escape lets go of them before anything else on
        // the page, wherever the focus is short of a field being typed in.
        if !self.settings
            && self.suggestions.is_none()
            && !self.on_page()
            && self.several_selected(cx)
            && (self.input.read(cx).focus_handle(cx).is_focused(window) || window.focused_input(cx).is_none())
        {
            self.clear_selected_files(cx);
            return true;
        }
        if self.settings
            || self.suggestions.is_some()
            || self.input.read(cx).focus_handle(cx).is_focused(window)
            || self.table.read(cx).focus_handle(cx).is_focused(window)
        {
            self.clear(window, cx);
            return true;
        }
        false
    }
    /// Complete or cycle a typed path or visible file/folder name in the search
    /// bar on `Tab` / `Shift+Tab`, keeping keyboard focus inside the search box.
    pub(super) fn handle_search_tab(
        &mut self,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .input
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx)
        {
            return false;
        }
        let typed = self.input.read(cx).value().to_string();
        let trimmed = typed.trim();
        let completed = if let Some((last, candidates, index)) = &mut self.tab_complete_cycle
            && *last == typed
            && candidates.len() > 1
        {
            *index = if shift {
                (*index + candidates.len() - 1) % candidates.len()
            } else {
                (*index + 1) % candidates.len()
            };
            let next = candidates[*index].clone();
            *last = next.clone();
            Some(next)
        } else if let Some((chosen, candidates)) =
            crate::location::tab_complete_candidates(&typed, self.scope.as_deref(), self.show_hidden)
        {
            if candidates.len() > 1 {
                let start = candidates.iter().position(|c| c == &chosen).unwrap_or(0);
                self.tab_complete_cycle = Some((chosen.clone(), candidates, start));
            } else {
                self.tab_complete_cycle = None;
            }
            Some(chosen)
        } else if !trimmed.is_empty() {
            // Fall back to matching visible rows in the active list (works in All
            // locations and when typing plain filenames/prefixes).
            let lower = trimmed.to_ascii_lowercase();
            let mut dirs = Vec::new();
            let mut files = Vec::new();
            {
                let table = self.table.read(cx);
                for row in table.delegate().rows.iter().take(512) {
                    if row.name.to_ascii_lowercase().starts_with(&lower) {
                        let is_dir = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
                        if is_dir {
                            dirs.push(row.name.clone());
                        } else {
                            files.push(row.name.clone());
                        }
                    }
                }
            }
            dirs.sort_by_key(|s| s.to_ascii_lowercase());
            dirs.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
            files.sort_by_key(|s| s.to_ascii_lowercase());
            files.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
            let candidates: Vec<String> = dirs.into_iter().chain(files).collect();
            if candidates.is_empty() {
                self.tab_complete_cycle = None;
                None
            } else {
                let first = candidates[0].clone();
                if candidates.len() > 1 {
                    self.tab_complete_cycle = Some((first.clone(), candidates, 0));
                } else {
                    self.tab_complete_cycle = None;
                }
                Some(first)
            }
        } else {
            self.tab_complete_cycle = None;
            None
        };
        if let Some(completed) = completed {
            self.input.update(cx, |input, cx| {
                input.set_value(completed, window, cx);
                input.focus(window, cx);
            });
            return true;
        }
        // Keep focus inside the search bar while typing instead of jumping to
        // toolbar view buttons.
        !trimmed.is_empty()
    }
    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::WindowExt;
        // An open menu has the keys to itself: Escape closes the menu, not the
        // dialog it opened from.
        if matches!(event.keystroke.key.as_str(), "escape" | "enter" | "up" | "down" | "left" | "right")
            && self.menu_has_keys(window)
        {
            return;
        }
        if event.keystroke.key == "escape" && self.escape_action(window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.command_run.is_some() {
            if event.keystroke.key == "tab" {
                for _ in 0..128 {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    if self.command_run_focus.contains_focused(window, cx) {
                        break;
                    }
                }
                cx.stop_propagation();
            }
            return;
        }
        if self.history_open {
            self.operation_history_keys(event, window, cx);
            return;
        }
        if self.command_palette.is_some() {
            if event.keystroke.key == "tab" {
                if let Some(palette) = &self.command_palette {
                    palette
                        .state
                        .update(cx, |state, cx| state.focus(window, cx));
                }
                cx.stop_propagation();
                return;
            }
            if event.keystroke.key == "escape"
                || (event.keystroke.modifiers.control && event.keystroke.key == "k")
            {
                self.close_command_palette(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if event.keystroke.modifiers.control && event.keystroke.key == "k" {
            self.open_command_palette(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.permanent_delete.is_some() {
            self.permanent_delete_key(event, window, cx);
            return;
        }
        if self.unlock.is_some() {
            self.unlock_key(event, window, cx);
            return;
        }
        if self.organize.is_some() {
            self.organize_key(event, window, cx);
            return;
        }
        if window.has_active_dialog(cx) {
            return;
        }
        // Space in a document pane (not while editing) opens its file in Quick Look.
        if !self.preview_enlarged
            && event.keystroke.key == "space"
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.shift
            && let Some((row, focus)) = self.document_for_quick_look(window, cx)
        {
            self.open_quick_look_row(row, focus, window, cx);
            cx.stop_propagation();
            return;
        }
        // A focused document pane's reader handles its own keys first.
        if !self.preview_enlarged
            && let Some(id) = self.focused_document(window, cx)
            && self
                .with_reader(doc_pane::ReaderTarget::Document(id), |this| {
                    this.text_reader_key(event, window, cx) || {
                        // Arrows turn a document pane's pages instead of
                        // moving focus to another pane.
                        let step: i64 = match event.keystroke.key.as_str() {
                            "left" | "up" | "pageup" => -1,
                            "right" | "down" | "pagedown" => 1,
                            _ => 0,
                        };
                        match (step, this.document_pages, this.document_key.as_ref()) {
                            (step, Some(pages), Some(key)) if step != 0 => {
                                let next = (key.page as i64 + step).clamp(0, pages as i64 - 1);
                                if next != key.page as i64 {
                                    this.document_page(next as u32, cx);
                                }
                                true
                            }
                            _ => false,
                        }
                    }
                })
                .unwrap_or(false)
        {
            cx.stop_propagation();
            return;
        }
        if self.preview_enlarged {
            if self.picture_edit.is_some() && self.picture_edit_handle_key(event, window, cx) {
                window.prevent_default();
                return;
            }
            if self.video_edit.is_some() && self.video_handle_key(event, window, cx) {
                window.prevent_default();
                return;
            }
            if self.text_reader_key(event, window, cx) {
                return;
            }
            if event.keystroke.modifiers.shift && self.quick_look_pan_key(&event.keystroke.key, cx)
            {
                cx.stop_propagation();
                return;
            }
            if event.keystroke.modifiers.control
                && self.quick_look_zoom_key(&event.keystroke.key, window, cx)
            {
                cx.stop_propagation();
                return;
            }
            self.enlarged_key(&event.keystroke.key, window, cx);
            if event.keystroke.modifiers.control
                || matches!(
                    event.keystroke.key.as_str(),
                    "escape" | "space" | "up" | "down" | "left" | "right" | "delete"
                )
                || event.keystroke.key == "enter"
                    && self.table.read(cx).focus_handle(cx).is_focused(window)
            {
                cx.stop_propagation();
            }
            return;
        }
        #[cfg(feature = "benchmarks")]
        crate::metrics::interaction(
            "key_route",
            serde_json::json!({"key":event.keystroke.key,"control":event.keystroke.modifiers.control,"platform":event.keystroke.modifiers.platform,"input":self.input.read(cx).focus_handle(cx).is_focused(window),"list":self.table.read(cx).focus_handle(cx).is_focused(window)}),
        );
        if let Some(edit) = self.edit.as_ref() {
            match event.keystroke.key.as_str() {
                "tab" => {
                    for _ in 0..128 {
                        if event.keystroke.modifiers.shift {
                            window.focus_prev(cx);
                        } else {
                            window.focus_next(cx);
                        }
                        if edit.root_focus.contains_focused(window, cx) {
                            break;
                        }
                    }
                    if !edit.root_focus.contains_focused(window, cx) {
                        edit.input.read(cx).focus_handle(cx).focus(window, cx);
                    }
                    cx.stop_propagation();
                }
                "left" | "right"
                    if !edit
                        .input
                        .read(cx)
                        .focus_handle(cx)
                        .contains_focused(window, cx)
                        && !edit.batch.as_ref().is_some_and(|batch| {
                            batch
                                .second
                                .read(cx)
                                .focus_handle(cx)
                                .contains_focused(window, cx)
                        }) =>
                {
                    let next = if edit.cancel_focus.is_focused(window) {
                        edit.save_focus.clone()
                    } else {
                        edit.cancel_focus.clone()
                    };
                    window.focus(&next, cx);
                    cx.stop_propagation();
                }
                "enter" => {
                    if edit.cancel_focus.is_focused(window) {
                        self.cancel_file_edit(window, cx);
                    } else if edit.save_focus.is_focused(window)
                        || edit
                            .input
                            .read(cx)
                            .focus_handle(cx)
                            .contains_focused(window, cx)
                        || edit.batch.as_ref().is_some_and(|batch| {
                            batch
                                .second
                                .read(cx)
                                .focus_handle(cx)
                                .contains_focused(window, cx)
                        })
                    {
                        self.finish_edit(window, cx);
                    } else {
                        return;
                    }
                    cx.stop_propagation();
                }
                "escape" => {
                    self.cancel_file_edit(window, cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "f1" {
            self.open_shortcuts(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.settings {
            if key == "escape" {
                self.clear(window, cx);
            } else if key == "," && event.keystroke.modifiers.control {
                self.close_settings(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.picture_edit.is_some() && self.picture_edit_handle_key(event, window, cx) {
            return;
        }
        if self.video_edit.is_some() && self.video_handle_key(event, window, cx) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.alt && !modifiers.control && !modifiers.shift {
            // Properties, as in Explorer.
            if key == "enter" && self.selected(cx).is_some() {
                self.file_action(daily::Action::Properties, None, window, cx);
                cx.stop_propagation();
                return;
            }
            if key == "0" {
                self.scope_to(None, window, cx);
                cx.stop_propagation();
                return;
            }
            if let Ok(number) = key.parse::<usize>()
                && (1..=9).contains(&number)
                && self.open_numbered(number, window, cx)
            {
                cx.stop_propagation();
                return;
            }
        }
        // Pane shortcuts are routed here like the tab shortcuts, so they work
        // whichever element (list, search field, sidebar) holds focus.
        let pane_command = match (key, modifiers.control, modifiers.shift, modifiers.alt) {
            ("\\", true, false, false) => Some(0),
            ("\\" | "|", true, true, false) => Some(1),
            ("w", true, true, false) => Some(2),
            ("enter", true, true, false) => Some(7),
            ("f6", false, shift, false) => Some(if shift { 4 } else { 3 }),
            ("f5", false, false, true) => Some(5),
            ("f6", false, false, true) => Some(6),
            _ => None,
        };
        if let Some(command) = pane_command {
            use crate::pane_layout::Axis;
            match command {
                0 => self.split_pane(Axis::Horizontal, None, window, cx),
                1 => self.split_pane(Axis::Vertical, None, window, cx),
                2 => self.close_pane(window, cx),
                3 | 4 => self.focus_adjacent_pane(command == 4, window, cx),
                5 | 6 => self.send_to_other_pane(command == 6, window, cx),
                7 => self.toggle_zoom(cx),
                _ => {}
            }
            cx.stop_propagation();
            return;
        }
        if modifiers.control && !(modifiers.alt && key == "t") && matches!(key, "t" | "w" | "tab") {
            match key {
                "t" => self.new_tab(None, window, cx),
                "w" => self.close_tab(self.active_tab, window, cx),
                _ => {
                    let next = tabs::adjacent(self.active_tab, self.tabs.len(), modifiers.shift);
                    self.switch_tab(next, window, cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        if modifiers.control && key == "enter" {
            let folder = self
                .selected(cx)
                .filter(|r| r.file.kind & 3 == seek_engine::walk::KIND_DIR)
                .map(|r| r.file.path.clone());
            self.new_tab(folder, window, cx);
            cx.stop_propagation();
            return;
        }
        if modifiers.control && key == "i" {
            self.toggle_info_panel(window, cx);
            cx.stop_propagation();
            return;
        }
        // Handled here like Ctrl+I rather than only as a bound action, which
        // didn't reach Seek from every focus (stopping propagation keeps the
        // binding from toggling it a second time).
        if modifiers.control && !modifiers.shift && !modifiers.alt && key == "b" {
            self.toggle_sidebar(cx);
            cx.stop_propagation();
            return;
        }
        // Ctrl+, opens Settings, and closes it again.
        if modifiers.control && !modifiers.shift && !modifiers.alt && key == "," {
            if self.settings {
                self.close_settings(window, cx);
            } else {
                self.open_settings(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Back, forward and up, from anywhere in the window, as in Explorer
        // (there was no key for them at all).
        if modifiers.alt && !modifiers.control && !modifiers.shift && matches!(key, "left" | "right" | "up") {
            self.navigate_key(key, window, cx);
            cx.stop_propagation();
            return;
        }
        let input_focused = self
            .input
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx);
        let mut list_focused = self.table.read(cx).focus_handle(cx).is_focused(window);
        // Nothing holds focus (after a click on a toolbar button, or in an
        // empty folder): the list takes the keys, so Ctrl+C, Delete, F2 and
        // the rest act on the selection instead of doing nothing.
        if !input_focused
            && !list_focused
            && window.focused(cx).is_none()
            && self.focused_document(window, cx).is_none()
        {
            self.table.read(cx).focus_handle(cx).focus(window, cx);
            list_focused = true;
        }
        if !(input_focused || list_focused || modifiers.control && key == "l") {
            return;
        }
        if key == "tab"
            && input_focused
            && !modifiers.control
            && !modifiers.alt
            && self.handle_search_tab(modifiers.shift, window, cx)
        {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        // Enter in the search box is the input's own PressEnter (search_enter).
        // Handling it here too raced that event: the input's Enter action ran
        // first and opened the top result, so Enter never chose "Name contains".
        if key == "enter" && input_focused {
            return;
        }
        if key == "down"
            && input_focused
            && let Some(menu) = &self.suggestions
        {
            menu.focus_handle(cx).focus(window, cx);
            cx.stop_propagation();
            return;
        }
        // The search box keeps focus after a tab or sidebar click while a
        // file stays highlighted. There, as in Explorer, Ctrl+C and Ctrl+X
        // act on the files unless text is selected in the box, and Ctrl+V
        // pastes files when the clipboard holds files.
        let input = self.input.read(cx);
        let box_focused = input.focus_handle(cx).is_focused(window);
        let box_has_selection = !input.selected_range().is_empty();
        if box_focused
            && modifiers.control
            && !modifiers.shift
            && !modifiers.alt
            && self.edit.is_none()
        {
            let action = match key {
                "c" if !box_has_selection && self.selected(cx).is_some() => Some(daily::Action::Copy),
                "x" if !box_has_selection && self.selected(cx).is_some() => Some(daily::Action::Cut),
                "v" if crate::file_ops::clipboard_has_files() && self.scope.is_some() => Some(daily::Action::Paste),
                _ => None,
            };
            if let Some(action) = action {
                self.file_action(action, None, window, cx);
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
        }
        if !self.input.read(cx).focus_handle(cx).is_focused(window) {
            let action = match (key, modifiers.control, modifiers.shift) {
                ("c", true, false) => Some(daily::Action::Copy),
                ("x", true, false) => Some(daily::Action::Cut),
                ("v", true, false) => Some(daily::Action::Paste),
                ("f2", false, _) => Some(daily::Action::Rename),
                ("delete", false, true) => Some(daily::Action::DeletePermanently),
                ("delete", false, false) => Some(daily::Action::Recycle),
                _ => None,
            };
            if let Some(action) = action {
                self.file_action(action, None, window, cx);
                cx.stop_propagation();
                return;
            }
        }
        match key {
            "left" | "right"
                if list_focused
                    && self.view == View::Columns
                    && !modifiers.shift
                    && !modifiers.control =>
            {
                self.column_key(key, window, cx);
                cx.stop_propagation();
            }
            "up" | "down" | "left" | "right"
                if list_focused
                    && (matches!(key, "up" | "down")
                        || self.view != View::List
                        || modifiers.shift
                        || modifiers.control) =>
            {
                let count = self.table.read(cx).delegate().rows.len();
                let columns = if self.view == View::List {
                    1
                } else {
                    self.grid_columns
                };
                let current = self.table.read(cx).selected_row();
                // Lines of unequal length (Photos' months, the Icons view's
                // two parts) step by line, keeping the column.
                let stepped = current
                    .filter(|row| matches!(key, "up" | "down") && *row < count)
                    .and_then(|row| self.grid_vertical(row, key == "down"));
                if let Some(next) =
                    stepped.or_else(|| crate::selection::next(current, count, key, columns))
                {
                    self.table.update(cx, |table, cx| {
                        let data = table.delegate_mut();
                        crate::selection::change(
                            &data.rows,
                            &mut data.selected_many,
                            &mut data.selection_anchor,
                            current,
                            next,
                            crate::selection::Input {
                                shift: modifiers.shift,
                                control: modifiers.control,
                                keyboard: true,
                            },
                        );
                        data.drag_paths = Arc::new(data.selected_many.iter().cloned().collect());
                        table.set_selected_row(next, cx);
                        table.scroll_to_row(next, cx);
                        cx.notify();
                    });
                    if self.view != View::List {
                        self.grid_scroll
                            .scroll_to_item(self.grid_line(next), ScrollStrategy::Center);
                    }
                    self.refresh_preview(cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "enter" if self.table.read(cx).focus_handle(cx).is_focused(window)
                && self.pick_enter_chooses(&modifiers, cx) =>
            {
                self.accept_pick(window, cx);
                cx.stop_propagation();
            }
            "enter" if self.table.read(cx).focus_handle(cx).is_focused(window) => {
                self.open_selected(modifiers.control, window, cx);
                self.remember(cx);
                cx.stop_propagation();
            }
            // Backspace in the list goes back, as in Explorer.
            "backspace" if list_focused && !modifiers.control && !modifiers.alt && !modifiers.shift => {
                self.navigate_key("left", window, cx);
                cx.stop_propagation();
            }
            "l" if modifiers.control => {
                let current_val = self.input.read(cx).value().to_string();
                let prefill = if current_val.trim().is_empty() {
                    self.scope.as_ref().map(|p| {
                        let mut s = p.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
                        if !s.ends_with('\\') {
                            s.push('\\');
                        }
                        s
                    })
                } else {
                    None
                };
                self.input.update(cx, |input, cx| {
                    if let Some(path) = prefill {
                        input.set_value(path, window, cx);
                    }
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
                cx.stop_propagation();
            }
            "a" if modifiers.control && list_focused => {
                self.table.update(cx, |table, cx| {
                    let data = table.delegate_mut();
                    data.selected_many = data.rows.iter().map(|r| r.file.path.clone()).collect();
                    data.drag_paths = Arc::new(data.selected_many.iter().cloned().collect());
                    if table.selected_row().is_none() && !table.delegate().rows.is_empty() {
                        table.set_selected_row(0, cx);
                    }
                    cx.notify();
                });
                // The information panel counts what is selected now.
                self.refresh_preview(cx);
                cx.notify();
                cx.stop_propagation();
            }
            "t" if modifiers.control && modifiers.alt && !modifiers.shift => {
                let target = if list_focused { self.selected(cx).map(|r| r.file.path.clone()) } else { None };
                self.file_action(daily::Action::OpenIn(crate::terminal::Tool::Terminal), target.or_else(|| self.scope.clone()), window, cx);
                cx.stop_propagation();
            }
            "j" if modifiers.control && !modifiers.shift => {
                self.toggle_icon_options(window, cx);
                cx.stop_propagation();
            }
            "h" if modifiers.control && !modifiers.shift && !modifiers.alt => {
                self.toggle_hidden(window, cx);
                cx.stop_propagation();
            }
            "1" | "2" | "3" | "4" | "5" if modifiers.control => {
                self.set_view(
                    match key {
                        "1" => View::List,
                        "2" => View::Icons,
                        "3" => View::Gallery,
                        "5" => View::Photos,
                        _ => View::Columns,
                    },
                    cx,
                );
                cx.stop_propagation();
            }
            "space"
                if !modifiers.control
                    && !modifiers.alt
                    && self.table.read(cx).focus_handle(cx).is_focused(window) =>
            {
                self.open_quick_look(None, window, cx);
                cx.stop_propagation();
            }
            "right" | "left" if !self.input.read(cx).focus_handle(cx).is_focused(window) => {
                if let Some(row) = self.selected(cx)
                    && row.file.kind & 3 == seek_engine::walk::KIND_DIR
                {
                    self.expand_folder(row.file.path.clone(), key == "right", cx);
                    cx.stop_propagation();
                }
            }
            "c" if modifiers.control && modifiers.shift => {
                if let Some(row) = self.selected(cx) {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        row.file.path.to_string_lossy().into_owned(),
                    ));
                }
                cx.stop_propagation();
            }
            "f5" if self.content_mode => {
                self.submit(cx);
                cx.notify();
                cx.stop_propagation();
            }
            "escape" => {
                self.clear(window, cx);
            }
            _ if self.view == View::Columns
                && list_focused
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.platform
                && event
                    .keystroke
                    .key_char
                    .as_ref()
                    .is_some_and(|text| !text.trim().is_empty()) =>
            {
                // Column view: type-ahead selects instead of searching.
                let text = event.keystroke.key_char.clone().unwrap_or_default();
                self.column_type(&text, cx);
                cx.stop_propagation();
            }
            _ if !modifiers.control && !modifiers.alt && !modifiers.platform => {
                if let Some(text) = &event.keystroke.key_char
                    && !self.input.read(cx).focus_handle(cx).is_focused(window)
                {
                    let value = format!("{}{}", self.input.read(cx).value(), text);
                    self.input.update(cx, |input, cx| {
                        input.set_value(value, window, cx);
                        input.focus(window, cx);
                    });
                    self.submit(cx);
                    cx.stop_propagation();
                }
            }
            _ => (),
        }
    }
}

pub fn root(startup: Startup, window: &mut Window, cx: &mut App) -> Entity<Root> {
    let view = cx.new(|cx| Seek::new(startup, window, cx));
    cx.new(|cx| Root::new(view, window, cx))
}

fn strip_verbatim(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    let trimmed = text.strip_prefix(r"\\?\").unwrap_or(&text);
    trimmed.trim_end_matches(['\\', '/']).to_string()
}

fn paths_same_ci(a: &std::path::Path, b: &std::path::Path) -> bool {
    strip_verbatim(a).eq_ignore_ascii_case(&strip_verbatim(b))
}

fn reveal_match_index(rows: &[Row], target: &std::path::Path) -> Option<usize> {
    let needle = strip_verbatim(target);
    rows.iter()
        .position(|row| strip_verbatim(&row.file.path).eq_ignore_ascii_case(&needle))
}

#[cfg(test)]
mod viewport_tests {
    use super::{keep_scroll_anchor, reveal_match_index, scroll_top, Row};
    use gpui::{ScrollStrategy, UniformListScrollHandle, point, px};
    use std::path::{Path, PathBuf};
    #[test]
    fn deleting_above_a_scrolled_view_keeps_the_same_row_and_pixel_remainder() {
        let handle = UniformListScrollHandle::new();
        handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-30015.)));
        let height = gpui_component::Size::Small.table_row_height();
        assert_eq!(scroll_top(&handle, height), 1000);
        keep_scroll_anchor(&handle, 1000, 999, height);
        assert_eq!(handle.0.borrow().base_handle.offset().y, px(-29985.));
        assert_eq!(scroll_top(&handle, height), 999);
        handle.scroll_to_item(5, ScrollStrategy::Top);
        keep_scroll_anchor(&handle, 999, 998, height);
        assert_eq!(handle.0.borrow().base_handle.offset().y, px(-29985.));
        assert_eq!(
            handle
                .0
                .borrow()
                .deferred_scroll_to_item
                .unwrap()
                .item_index,
            5
        );
    }

    #[test]
    fn reveal_match_index_is_case_insensitive_and_handles_verbatim_prefix() {
        let make = |p: &str| {
            Row::new(seek_engine::Found {
                path: PathBuf::from(p),
                kind: 0,
                mtime: 0,
                size: 0,
                score: 0,
            })
        };
        let rows = vec![
            make(r"C:\Users\Demo\Alpha.txt"),
            make(r"C:\Users\Demo\Report.PDF"),
            make(r"C:\Users\Demo\Zeta.md"),
        ];
        assert_eq!(
            reveal_match_index(&rows, Path::new(r"c:\users\demo\report.pdf")),
            Some(1)
        );
        assert_eq!(
            reveal_match_index(&rows, Path::new(r"\\?\C:\Users\Demo\Zeta.md")),
            Some(2)
        );
        assert_eq!(
            reveal_match_index(&rows, Path::new(r"C:\Users\Demo\Missing.txt")),
            None
        );
    }
}

#[cfg(test)]
mod crisp_tests {
    use super::{apply_folder_sizes, snap_to_device};
    #[test]
    fn measured_folders_show_their_size_and_files_keep_theirs() {
        let row = |path: &str, kind: u8, size: u64| {
            crate::backend::Row::new(seek_engine::Found {
                path: path.into(),
                kind,
                size,
                mtime: 0,
                score: 0,
            })
        };
        let mut rows = vec![
            row(r"C:\a\Photos", seek_engine::walk::KIND_DIR, 0),
            row(r"C:\a\Other", seek_engine::walk::KIND_DIR, 0),
            row(r"C:\a\note.txt", seek_engine::walk::KIND_FILE, 10),
        ];
        let mut sizes = std::collections::HashMap::new();
        sizes.insert(r"C:\a\Photos".into(), (3 * 1024 * 1024u64, std::time::Instant::now()));
        sizes.insert(r"C:\a\note.txt".into(), (999u64, std::time::Instant::now()));
        assert!(apply_folder_sizes(&mut rows, &sizes));
        assert_eq!(rows[0].size, "3.0 MB");
        assert_eq!(rows[0].file.size, 3 * 1024 * 1024);
        assert_eq!(rows[1].size, "—", "unmeasured folders stay blank");
        assert_eq!(rows[2].file.size, 10, "files keep their own size");
        assert!(!apply_folder_sizes(&mut rows, &sizes), "nothing changes twice");
    }
    use gpui::{Bounds, point, px, size};
    #[test]
    fn highlight_edges_land_on_whole_device_pixels_at_any_scale_and_scroll() {
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            for offset in [0.0f32, 0.13, 0.4, 0.5, 0.77, 12.31] {
                let b = Bounds::new(point(px(4.), px(1. + offset)), size(px(600.), px(28.)));
                let s = snap_to_device(b, scale);
                for edge in [s.top(), s.bottom(), s.left(), s.right()] {
                    let device = f32::from(edge) * scale;
                    assert!((device - device.round()).abs() < 1e-3, "{scale} {offset}");
                }
                // Snapping moves each edge by at most half a device pixel.
                assert!((f32::from(s.top()) - f32::from(b.top())).abs() <= 0.5 / scale + 1e-4);
                assert!((f32::from(s.bottom()) - f32::from(b.bottom())).abs() <= 0.5 / scale + 1e-4);
            }
        }
    }
}

impl Seek {
    /// Toggles comparing the focused pane with the next one.
    pub(super) fn toggle_compare(&mut self, cx: &mut Context<Self>) {
        self.compare_panes = !self.compare_panes && self.split_mode();
        self.compared = None;
        if !self.compare_panes {
            self.clear_compare(cx);
            self.message = Some("Stopped comparing panes".into());
        }
        cx.notify();
    }
    fn clear_compare(&mut self, cx: &mut Context<Self>) {
        let tables = std::iter::once(self.table.clone())
            .chain(self.panes.iter().map(|slot| slot.table.clone()));
        for table in tables {
            table.update(cx, |table, cx| {
                if !table.delegate().compare.is_empty() {
                    table.delegate_mut().compare = Default::default();
                    table.refresh(cx);
                }
            });
        }
    }
    /// Recomputes marks when either compared pane's rows change. Called each
    /// render; costs two pointer reads when nothing changed.
    pub(super) fn sync_compare(&mut self, cx: &mut Context<Self>) {
        if !self.compare_panes {
            return;
        }
        if !self.split_mode() {
            self.compare_panes = false;
            self.compared = None;
            self.clear_compare(cx);
            return;
        }
        let leaves = self.browser_leaves();
        let Some(position) = leaves.iter().position(|id| *id == self.pane_identity) else {
            return;
        };
        let Some(other_id) = leaves
            .get((position + 1) % leaves.len())
            .copied()
            .filter(|id| *id != self.pane_identity)
        else {
            return;
        };
        let Some(other) = self.panes.iter().find(|slot| slot.id == other_id).map(|s| s.table.clone())
        else {
            return;
        };
        let here_rows = self.table.read(cx).delegate().base_rows.clone();
        let there_rows = other.read(cx).delegate().base_rows.clone();
        let key = (
            Arc::as_ptr(&here_rows) as usize,
            Arc::as_ptr(&there_rows) as usize,
            self.pane_identity,
            other_id,
        );
        if self.compared == Some(key) {
            return;
        }
        // Panes not in this comparison (a third one, or a previous partner) lose their marks.
        self.clear_compare(cx);
        self.compared = Some(key);
        let (here, there) = crate::compare::compare(&here_rows, &there_rows);
        self.message = Some(crate::compare::summary(&here));
        for (table, marks) in [(self.table.clone(), here), (other, there)] {
            table.update(cx, |table, cx| {
                table.delegate_mut().compare = Arc::new(marks);
                table.refresh(cx);
            });
        }
    }
}

impl Seek {
    /// Tells each pane's rows whether its view is Photos, re-filtering them
    /// when that changes. Called each render; a few reads when nothing did.
    pub(super) fn sync_photo_filter(&mut self, cx: &mut Context<Self>) {
        let searching = !self.input.read(cx).value().trim().is_empty()
            || self.content_mode
            || self.largest.is_some();
        let mut tables = vec![(self.table.clone(), self.view, searching)];
        for slot in &self.panes {
            if let Some(tab) = slot.tabs.get(slot.active_tab) {
                tables.push((slot.table.clone(), tab.view, !tab.text.trim().is_empty() || tab.content || tab.largest.is_some()));
            }
        }
        for (table, view, searching) in tables {
            let photos = view == View::Photos;
            let flat = view == View::Icons && !searching;
            if table.read(cx).delegate().flat != flat {
                table.update(cx, |table, cx| {
                    let data = table.delegate_mut();
                    data.flat = flat;
                    let chosen = table
                        .selected_row()
                        .and_then(|row| table.delegate().rows.get(row))
                        .map(|row| row.file.path.clone());
                    table.delegate_mut().sorted();
                    let index = chosen
                        .and_then(|path| table.delegate().rows.iter().position(|r| r.file.path == path));
                    match index {
                        Some(index) => table.set_selected_row(index, cx),
                        None => table.clear_selection(cx),
                    }
                    table.refresh(cx);
                });
            }
            if table.read(cx).delegate().photos != photos {
                table.update(cx, |table, cx| {
                    let data = table.delegate_mut();
                    data.photos = photos;
                    data.sorted();
                    let present: std::collections::HashSet<&PathBuf> =
                        data.rows.iter().map(|row| &row.file.path).collect();
                    let keep = data
                        .selected_many
                        .iter()
                        .filter(|path| present.contains(path))
                        .cloned()
                        .collect();
                    data.selected_many = keep;
                    table.clear_selection(cx);
                    table.refresh(cx);
                });
            }
        }
    }
}
