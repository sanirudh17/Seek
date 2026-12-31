//! Seek as another app's Open or Save dialog. The app's dialog (seek_dialog.dll,
//! crates/seek-dialog) starts `seek.exe --pick <pipe>`; the request arrives
//! here, opens in a tab of its own with an Open or Save bar, and the answer
//! goes back down the pipe. A running Seek takes the request from the second
//! launch, so the dialog has the index, search and previews.
//!
//! After rustyfiles' picker (MIT, gelenmedya/rustyfiles, crates/rf-app/src/picker.rs).
use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use seek_dialog::proto::{self, Mode, Response};
use gpui_component_assets::IconName as Glyph;

/// Only a dialog's own pipe on this PC is opened: a name from the command
/// line must not open a file or a pipe on another machine.
pub(crate) fn is_pick_pipe(name: &str) -> bool {
    name.strip_prefix(r"\\.\pipe\seek-pick-")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Where a second launch leaves a dialog's pipe for the running Seek.
pub(crate) fn request_file(data: &std::path::Path) -> PathBuf {
    data.join("pick-request.txt")
}

pub(super) struct Session {
    pipe: Option<std::fs::File>,
    pub(super) request: proto::Request,
    pub(super) tab: usize,
    pub(super) name: Option<Entity<InputState>>,
    pub(super) filter: u32,
    /// How Seek's window was before the dialog brought it up.
    minimized_before: bool,
    /// Seek was started for this dialog: it leaves when the dialog is done.
    started_for_it: bool,
}

impl Session {
    fn filter_spec(&self) -> Option<String> {
        let filter = self.request.filters.get(self.filter.saturating_sub(1) as usize)?;
        let spec = filter.spec.trim();
        (!spec.is_empty() && !matches!(spec, "*" | "*.*")).then(|| spec.to_string())
    }
}

/// A name Windows would refuse for a file.
fn invalid_name(name: &str) -> bool {
    let name = name.trim();
    name.is_empty()
        || name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c < ' ')
        || name.ends_with('.')
}

/// The name to save as: with the chosen type's extension (or the app's
/// default) when it has none.
fn save_name(typed: &str, spec: Option<&str>, default_ext: &str) -> String {
    let typed = typed.trim();
    if std::path::Path::new(typed).extension().is_some() {
        return typed.to_string();
    }
    let ext = spec.and_then(proto::first_ext).or_else(|| (!default_ext.is_empty()).then(|| default_ext.to_string()));
    match ext {
        Some(ext) => format!("{typed}.{ext}"),
        None => typed.to_string(),
    }
}

impl Seek {
    /// A dialog's request: read it from its pipe, then open the pick tab.
    pub(super) fn begin_pick(&mut self, pipe: String, started_for_it: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !is_pick_pipe(&pipe) {
            return;
        }
        let read = cx.background_executor().spawn(async move {
            let mut file = std::fs::OpenOptions::new().read(true).write(true).open(&pipe).ok()?;
            let request: proto::Request = proto::read_msg(&mut file).ok()?;
            Some((file, request))
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some((file, request)) = read.await else {
                // The app is gone. A Seek started only for it leaves too.
                if started_for_it {
                    let _ = this.update_in(cx, |this, window, cx| this.quit(window, cx));
                }
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.open_pick(file, request, started_for_it, window, cx));
        })
        .detach();
    }

    fn open_pick(
        &mut self,
        mut file: std::fs::File,
        request: proto::Request,
        started_for_it: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let self_owned = crate::instance::belongs_to_this_process(request.owner);
        if self.pick.is_some() || self_owned || !crate::instance::is_enabled(window) {
            // One dialog at a time, and never accept a dialog owned by Seek
            // itself or while Seek's window is disabled by a modal dialog (such
            // as OpenWith or a shell extension), which would deadlock input.
            let _ = proto::write_msg(&mut file, &Response { windows: true, ..Default::default() });
            return;
        }
        let folder = request
            .folder
            .as_deref()
            .map(PathBuf::from)
            .filter(|f| f.is_dir())
            .or_else(dirs_downloads)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from));
        let minimized_before = crate::instance::is_minimized(window);
        self.close_settings_if_open(window, cx);
        self.new_tab(folder, window, cx);
        // A dialog lists files, whatever view the tab came from.
        if self.view != View::List {
            self.set_view(View::List, cx);
        }
        let tab = self.tabs.get(self.active_tab).map_or(0, |t| t.id);
        let name = matches!(request.mode, Mode::Save).then(|| {
            let initial = request.file_name.clone();
            cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder("File name");
                state.set_value(initial, window, cx);
                state
            })
        });
        if let Some(name) = &name {
            cx.subscribe_in(name, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.accept_pick(window, cx);
                }
            })
            .detach();
        }
        let filter = request.filter_index.max(1);
        self.pick = Some(Session {
            pipe: Some(file),
            request,
            tab,
            name,
            filter,
            minimized_before,
            started_for_it,
        });
        self.apply_pick_filter(cx);
        // Benchmark builds: SEEK_PICK_ANSWER answers by itself once the tab
        // has shown ("folder": the open folder; else a path), to test the
        // whole round trip from an app's dialog without a person.
        #[cfg(feature = "benchmarks")]
        if let Some(answer) = std::env::var_os("SEEK_PICK_ANSWER") {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let path = if answer == "folder" { this.scope.clone() } else { Some(PathBuf::from(&answer)) };
                    this.finish_pick(path.into_iter().collect(), window, cx);
                });
            })
            .detach();
        }
        crate::instance::restore(window);
        window.activate_window();
        if let Some(Some(name)) = self.pick.as_ref().map(|s| s.name.clone()) {
            name.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    fn close_settings_if_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings {
            self.close_settings(window, cx);
        }
    }

    /// Shows only the chosen type's files (and folders), as Windows' dialog does.
    fn apply_pick_filter(&mut self, cx: &mut Context<Self>) {
        let spec = self.pick.as_ref().and_then(Session::filter_spec);
        self.table.update(cx, |table, cx| {
            let data = table.delegate_mut();
            if data.pick_types == spec {
                return;
            }
            data.pick_types = spec;
            data.sorted();
            data.selected_many.clear();
            table.clear_selection(cx);
            table.refresh(cx);
        });
    }

    /// A file opened (double-click, Enter) while a dialog is open: that is
    /// the answer. False when the dialog does not take it.
    pub(super) fn pick_opened(&mut self, path: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(session) = &self.pick else {
            return false;
        };
        match session.request.mode {
            Mode::Open => {
                let mut paths = if session.request.multi { self.picked_files(cx) } else { vec![] };
                if !paths.iter().any(|p| p == path) {
                    paths = vec![path.to_path_buf()];
                }
                self.finish_pick(paths, window, cx);
            }
            Mode::Save => {
                if let Some(name) = session.name.clone()
                    && let Some(file_name) = path.file_name()
                {
                    let file_name = file_name.to_string_lossy().into_owned();
                    name.update(cx, |state, cx| state.set_value(file_name, window, cx));
                }
                self.accept_pick(window, cx);
            }
            Mode::Folder => return false,
        }
        true
    }

    /// Enter in a folder dialog chooses the selected folder, as its Select
    /// button does; double-click and Shift+Enter still go inside it.
    pub(super) fn pick_enter_chooses(&self, modifiers: &gpui::Modifiers, cx: &App) -> bool {
        self.pick.as_ref().is_some_and(|s| matches!(s.request.mode, Mode::Folder))
            && !modifiers.shift
            && !modifiers.control
            && !modifiers.alt
            && self.picked(cx).iter().any(|(_, folder)| *folder)
    }

    /// The selected files (not folders), in the list's order.
    fn picked_files(&self, cx: &App) -> Vec<PathBuf> {
        self.picked(cx).into_iter().filter(|(_, folder)| !folder).map(|(p, _)| p).collect()
    }

    fn picked(&self, cx: &App) -> Vec<(PathBuf, bool)> {
        let data = self.table.read(cx).delegate();
        let folder = |row: &Row| row.file.kind & 3 == seek_engine::walk::KIND_DIR;
        if !data.selected_many.is_empty() {
            return data
                .rows
                .iter()
                .filter(|row| data.selected_many.contains(&row.file.path))
                .map(|row| (row.file.path.clone(), folder(row)))
                .collect();
        }
        data.selection
            .as_ref()
            .and_then(|path| data.rows.iter().find(|row| &row.file.path == path))
            .map(|row| vec![(row.file.path.clone(), folder(row))])
            .unwrap_or_default()
    }

    /// The bar's OK.
    pub(super) fn accept_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.pick else {
            return;
        };
        let picked = self.picked(cx);
        match session.request.mode {
            Mode::Folder => {
                let mut folders: Vec<PathBuf> =
                    picked.iter().filter(|(_, folder)| *folder).map(|(p, _)| p.clone()).collect();
                if !session.request.multi {
                    folders.truncate(1);
                }
                if folders.is_empty()
                    && let Some(scope) = self.scope.clone()
                {
                    folders.push(scope);
                }
                if !folders.is_empty() {
                    self.finish_pick(folders, window, cx);
                }
            }
            Mode::Open => {
                let files = self.picked_files(cx);
                let takes_folders = !session.request.folder_label.is_empty();
                let folders: Vec<PathBuf> =
                    picked.iter().filter(|(_, folder)| *folder).map(|(p, _)| p.clone()).collect();
                // Several items with folders among them, in a dialog that
                // takes several files: the folders' files go too, as an
                // upload of those folders. One folder alone is opened, as
                // in Windows' dialog.
                if session.request.multi && !takes_folders && !folders.is_empty() && picked.len() > 1 {
                    let job = cx.background_executor().spawn(async move { files_within(&folders, MAX_UPLOAD_FILES) });
                    cx.spawn_in(window, async move |this, cx| {
                        let (more, capped) = job.await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            if capped {
                                this.message = Some(format!(
                                    "Those folders hold more than {MAX_UPLOAD_FILES} files; choose fewer."
                                ));
                                cx.notify();
                                return;
                            }
                            let mut all = files;
                            all.extend(more);
                            if all.is_empty() {
                                this.message = Some("Those folders have no files to upload.".into());
                                cx.notify();
                            } else {
                                this.finish_pick_when_written(all, window, cx);
                            }
                        });
                    })
                    .detach();
                } else if !files.is_empty() {
                    let files = if session.request.multi { files } else { files.into_iter().take(1).collect() };
                    self.finish_pick_when_written(files, window, cx);
                } else if let Some((folder, _)) = picked.first().filter(|(_, folder)| *folder) {
                    if takes_folders {
                        self.finish_pick(vec![folder.clone()], window, cx);
                    } else {
                        // OK on a folder goes into it, as in Windows' dialog.
                        let folder = folder.clone();
                        self.scope_to(Some(folder), window, cx);
                    }
                } else if takes_folders && let Some(folder) = self.scope.clone() {
                    self.finish_pick(vec![folder], window, cx);
                } else {
                    self.message = Some("Choose a file first.".into());
                    cx.notify();
                }
            }
            Mode::Save => {
                let Some(folder) = self.scope.clone() else {
                    self.message = Some("Open the folder to save in first.".into());
                    cx.notify();
                    return;
                };
                let typed = session.name.as_ref().map(|n| n.read(cx).value().to_string()).unwrap_or_default();
                if invalid_name(&typed) {
                    self.message = Some("Type a file name without \\ / : * ? \" < > |.".into());
                    cx.notify();
                    return;
                }
                let name = save_name(&typed, session.filter_spec().as_deref(), &session.request.default_ext);
                let target = folder.join(name);
                if target.is_dir() {
                    self.scope_to(Some(target), window, cx);
                    return;
                }
                if session.request.overwrite_prompt && target.exists() {
                    let shown = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let answer = window.prompt(
                        PromptLevel::Warning,
                        &format!("{shown} already exists."),
                        Some("Replace it?"),
                        &["Replace", "Cancel"],
                        cx,
                    );
                    cx.spawn_in(window, async move |this, cx| {
                        if answer.await == Ok(0) {
                            let _ = this.update_in(cx, |this, window, cx| this.finish_pick(vec![target], window, cx));
                        }
                    })
                    .detach();
                    return;
                }
                self.finish_pick(vec![target], window, cx);
            }
        }
    }

    /// The bar's Cancel, closing the window, or closing the pick tab.
    pub(super) fn cancel_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer_pick(Response::default(), window, cx);
    }

    fn finish_pick(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let filter = self.pick.as_ref().map_or(1, |s| s.filter);
        let response = Response {
            ok: true,
            paths: paths.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            filter_index: filter,
            windows: false,
        };
        self.answer_pick(response, window, cx);
    }

    /// Opens files once nothing is still writing them. WHY (a file a browser or Teams had just downloaded failed to upload
    /// when picked at once, and uploaded fine a few seconds later): the file shows in the folder while the download is
    /// still being finished (written, then scanned), and an app that reads it then gets a sharing error or half a file.
    /// Seek waits, with a note in the bar, until it can be read with no writer, for up to a minute.
    fn finish_pick_when_written(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if !files.iter().any(|f| still_written(f)) {
            self.finish_pick(files, window, cx);
            return;
        }
        let name = files.iter().find(|f| still_written(f)).and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.message = Some(format!("Waiting for {name} to finish downloading…"));
        cx.notify();
        let tab = self.pick.as_ref().map(|s| s.tab);
        cx.spawn_in(window, async move |this, cx| {
            let started = std::time::Instant::now();
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
                let check = files.clone();
                let busy = cx.background_executor().spawn(async move { check.iter().any(|f| still_written(f)) }).await;
                if !busy || started.elapsed() > std::time::Duration::from_secs(60) {
                    break;
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                // The dialog may have been cancelled or replaced meanwhile.
                if this.pick.as_ref().map(|s| s.tab) == tab && tab.is_some() {
                    this.message = None;
                    this.finish_pick(files, window, cx);
                }
            });
        })
        .detach();
    }

    /// "Windows' dialog": this time, the app shows its own.
    pub(super) fn pick_with_windows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer_pick(Response { windows: true, ..Default::default() }, window, cx);
    }

    fn answer_pick(&mut self, response: Response, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut session) = self.pick.take() else {
            return;
        };
        // WHY (the app's taskbar button flashed for seconds after a pick, and a browser's upload crawled): Windows lets only
        // the program in front bring another window forward. That is Seek now, not the app, so the dialog's own
        // SetForegroundWindow, run in the app once it has the answer, was refused, the app's window stayed behind Seek's
        // and only flashed, and a browser whose page is covered treats it as in the background and slows it down. Seek
        // lets the app take the front before answering, and brings its window forward itself once the tab is closed.
        let owner = session.request.owner;
        give_front(owner);
        if let Some(mut pipe) = session.pipe.take() {
            let _ = proto::write_msg(&mut pipe, &response);
        }
        self.table.update(cx, |table, cx| {
            let data = table.delegate_mut();
            if data.pick_types.take().is_some() {
                data.sorted();
                table.refresh(cx);
            }
        });
        if let Some(index) = self.tabs.iter().position(|t| t.id == session.tab)
            && self.tabs.len() > 1
        {
            self.close_tab(index, window, cx);
        }
        // A Seek started for this dialog leaves with it: nothing stays
        // running in the background.
        if session.started_for_it {
            bring_forward(owner);
            self.quit(window, cx);
            return;
        } else if session.minimized_before {
            window.minimize_window();
        }
        bring_forward(owner);
        cx.notify();
    }

    /// The tab the dialog opened in was closed: the dialog is cancelled.
    pub(super) fn pick_tab_closed(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.pick.as_ref().is_some_and(|s| s.tab == id) {
            if let Some(session) = self.pick.as_mut() {
                // The tab is already closing.
                session.tab = usize::MAX;
            }
            self.cancel_pick(window, cx);
        }
    }

    fn set_pick_filter(&mut self, index: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.pick.as_mut() else {
            return;
        };
        let old = session.filter_spec();
        session.filter = index;
        let new = session.filter_spec();
        // A typed name follows the type ("notes.txt" becomes "notes.md").
        if let Some(name) = session.name.clone()
            && let (Some(old), Some(new)) = (old.as_deref().and_then(proto::first_ext), new.as_deref().and_then(proto::first_ext))
        {
            let value = name.read(cx).value().to_string();
            if let Some(stem) = value.strip_suffix(&format!(".{old}")) {
                let renamed = format!("{stem}.{new}");
                name.update(cx, |state, cx| state.set_value(renamed, window, cx));
            }
        }
        self.apply_pick_filter(cx);
        cx.notify();
    }

    /// The Open or Save bar under the files while a dialog is open.
    pub(super) fn pick_bar(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.pick.as_ref()?;
        let request = &session.request;
        let verb = match request.mode {
            Mode::Open => "Open",
            Mode::Save => "Save",
            Mode::Folder => "Select folder",
        };
        let ok = if request.ok_label.trim().is_empty() { verb.to_string() } else { request.ok_label.replace('&', "") };
        let app = request.app.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
        let title = if request.title.trim().is_empty() {
            format!("{verb} for {app}")
        } else {
            format!("{} \u{00b7} {app}", request.title.trim())
        };
        let filters = request.filters.clone();
        let filter_label: SharedString = filters
            .get(session.filter.saturating_sub(1) as usize)
            .map_or("All files".into(), |f| f.name.clone().into());
        let owner = cx.entity().downgrade();
        let types = (filters.len() > 1).then(|| {
            Button::new("pick-types")
                .ghost()
                .h(crate::tokens::button_height())
                .px(px(10.))
                .rounded(crate::tokens::RADIUS_CONTROL)
                .border_1()
                .border_color(p.line)
                .max_w(px(240.))
                .accessibility_label("File type")
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(crate::tokens::TEXT_SMALL)
                        .child(div().truncate().child(filter_label))
                        .child(Icon::new(Glyph::ChevronDown).size(px(10.)).text_color(p.muted)),
                )
                .dropdown_menu(move |mut menu, _, _| {
                    for (i, filter) in filters.iter().enumerate() {
                        let owner = owner.clone();
                        let index = i as u32 + 1;
                        menu = menu.item(PopupMenuItem::new(filter.name.clone()).on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.set_pick_filter(index, window, cx));
                        }));
                    }
                    menu
                })
                .into_any_element()
        });
        let name = session.name.clone().map(|name| {
            div()
                .flex_1()
                .min_w(px(160.))
                .max_w(px(420.))
                .child(Input::new(&name).h(crate::tokens::button_height()))
                .into_any_element()
        });
        let button = |id: &'static str, label: String, primary: bool| {
            super::settings_view::control(id, label, p, cx)
                .when(primary, |b| crate::liquid::button(b, crate::liquid::Pane::Main, p, cx))
        };
        Some(
            div()
                .id("pick-bar")
                .flex_shrink_0()
                .w_full()
                .min_h(px(52.))
                .px_4()
                .py(px(10.))
                .flex()
                .items_center()
                .gap_3()
                .border_t_1()
                .border_color(p.line)
                .bg(p.settings_card)
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(260.))
                        .truncate()
                        .text_size(crate::tokens::TEXT_SMALL)
                        .text_color(p.muted)
                        .child(title),
                )
                .children(name)
                .when(session.name.is_none(), |d| d.child(div().flex_1()))
                .children(types)
                .child(
                    // Explorer's dialog has New folder; picking somewhere to
                    // save often means making the folder first.
                    Button::new("pick-new-folder")
                        .ghost()
                        .h(crate::tokens::button_height())
                        .px(px(10.))
                        .rounded(crate::tokens::RADIUS_CONTROL)
                        .accessibility_label("New folder (Ctrl+Shift+N)")
                        .tooltip("New folder (Ctrl+Shift+N)")
                        .disabled(self.scope.is_none())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(crate::tokens::TEXT_SMALL)
                                .text_color(p.text)
                                .child(Icon::empty().path("icons/folder-plus.svg").size(px(14.)).text_color(p.muted))
                                .child("New folder"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.file_action(super::daily::Action::NewFolder, None, window, cx)
                        })),
                )
                .child(
                    Button::new("pick-windows")
                        .ghost()
                        .h(crate::tokens::button_height())
                        .px(px(8.))
                        .rounded(crate::tokens::RADIUS_CONTROL)
                        .accessibility_label("Use Windows' dialog this time")
                        .tooltip("Use Windows' dialog this time")
                        .child(Icon::new(Glyph::ExternalLink).size(px(14.)).text_color(p.muted))
                        .on_click(cx.listener(|this, _, window, cx| this.pick_with_windows(window, cx))),
                )
                .child(
                    button("pick-cancel", "Cancel".into(), false)
                        .on_click(cx.listener(|this, _, window, cx| this.cancel_pick(window, cx))),
                )
                .child(
                    button("pick-ok", ok, true)
                        .on_click(cx.listener(|this, _, window, cx| this.accept_pick(window, cx))),
                )
                .into_any_element(),
        )
    }
}

/// Lets the app that owns the dialog's window (`owner`, a window handle) take the front, as Seek, in front now, may allow.
/// A file another program still has open for writing (a download being finished), or a download's partial file.
fn still_written(path: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let partial = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "crdownload" | "partial" | "part" | "download" | "opdownload"));
    if partial {
        return path.is_file();
    }
    // FILE_SHARE_READ only: refused with a sharing violation while anyone has it open to write.
    match std::fs::OpenOptions::new().read(true).share_mode(1).open(path) {
        Ok(_) => false,
        Err(e) => e.raw_os_error() == Some(32) || e.raw_os_error() == Some(33),
    }
}

fn give_front(owner: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetWindowThreadProcessId, IsWindow};
    let hwnd = owner as windows_sys::Win32::Foundation::HWND;
    if owner == 0 || unsafe { IsWindow(hwnd) } == 0 {
        return;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != 0 {
        unsafe { AllowSetForegroundWindow(pid) };
    }
}

/// Brings the dialog owner's window to the front, over Seek's.
fn bring_forward(owner: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let hwnd = owner as windows_sys::Win32::Foundation::HWND;
    if owner == 0 || unsafe { IsWindow(hwnd) } == 0 {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

fn dirs_downloads() -> Option<PathBuf> {
    let downloads = PathBuf::from(std::env::var_os("USERPROFILE")?).join("Downloads");
    downloads.is_dir().then_some(downloads)
}

#[cfg(test)]
mod tests {
    use super::{invalid_name, is_pick_pipe, save_name, still_written};

    #[test]
    fn only_a_dialogs_own_pipe_is_opened() {
        assert!(is_pick_pipe(r"\\.\pipe\seek-pick-1234-0-0123abcd"));
        assert!(!is_pick_pipe(r"\\host\pipe\seek-pick-1"));
        assert!(!is_pick_pipe(r"\\.\pipe\seek-pick-"));
        assert!(!is_pick_pipe(r"\\.\pipe\seek-pick-..\x"));
        assert!(!is_pick_pipe(r"C:\Users\x\file.txt"));
    }

    #[test]
    fn a_saved_name_takes_the_types_extension() {
        assert_eq!(save_name("notes", Some("*.md;*.txt"), "txt"), "notes.md");
        assert_eq!(save_name("notes", None, "txt"), "notes.txt");
        assert_eq!(save_name("notes", Some("*.*"), ""), "notes");
        assert_eq!(save_name("notes.csv", Some("*.md"), "txt"), "notes.csv");
    }

    #[test]
    fn a_file_open_for_writing_is_still_written() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("seek-pick-written-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("download.docx");
        std::fs::write(&file, b"x").unwrap();
        assert!(!still_written(&file));
        let writer = std::fs::OpenOptions::new().write(true).share_mode(7).open(&file).unwrap();
        assert!(still_written(&file));
        drop(writer);
        assert!(!still_written(&file));
        std::fs::write(dir.join("a.crdownload"), b"x").unwrap();
        assert!(still_written(&dir.join("a.crdownload")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_windows_refuses_are_caught() {
        assert!(invalid_name(""));
        assert!(invalid_name("a:b"));
        assert!(invalid_name("what?"));
        assert!(invalid_name("trailing."));
        assert!(!invalid_name("Report 2026.pdf"));
    }
}

/// Most files one upload of folders may hand over.
const MAX_UPLOAD_FILES: usize = 2000;

/// Every file inside `folders`, sub-folders included, in name order; true
/// when there are more than `cap`.
fn files_within(folders: &[PathBuf], cap: usize) -> (Vec<PathBuf>, bool) {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = folders.iter().rev().cloned().collect();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        let mut subfolders = Vec::new();
        for entry in entries {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                subfolders.push(entry.path());
            } else if kind.is_file() {
                out.push(entry.path());
                if out.len() > cap {
                    return (out, true);
                }
            }
        }
        stack.extend(subfolders.into_iter().rev());
    }
    (out, false)
}

#[cfg(test)]
mod upload_tests {
    #[test]
    fn folders_hand_over_their_files_in_order() {
        let root = std::env::temp_dir().join(format!("seek-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/inner")).unwrap();
        std::fs::create_dir_all(root.join("b")).unwrap();
        for f in ["a/2.txt", "a/1.txt", "a/inner/3.txt", "b/4.txt"] {
            std::fs::write(root.join(f), b"x").unwrap();
        }
        let (files, capped) = super::files_within(&[root.join("a"), root.join("b")], 10);
        assert!(!capped);
        let names: Vec<_> = files.iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert_eq!(names, ["a/1.txt", "a/2.txt", "a/inner/3.txt", "b/4.txt"]);
        assert!(super::files_within(std::slice::from_ref(&root), 2).1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
