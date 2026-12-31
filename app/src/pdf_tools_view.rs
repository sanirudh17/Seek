//! The PDF tools' menu and dialog: join, split, turn. The dialog says which
//! files will be made before anything is written; the work runs off the
//! interface thread with progress and Stop.
use super::*;
use crate::appearance::Palette;
use crate::pdf_tools::Tool;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use std::sync::atomic::AtomicBool;

/// One batch at a time.
const LIMIT: usize = 200;

pub(super) struct PdfJob {
    tool: Tool,
    /// Each file with its page count, or why it can't be used.
    files: Vec<(PathBuf, Option<Result<u32, String>>)>,
    /// Split: one file per page, or the ranges typed.
    ranges: bool,
    typed: Entity<InputState>,
    /// (done, total) while files are being written.
    progress: Option<(usize, usize)>,
    cancel: Arc<AtomicBool>,
    task: Task<()>,
    _subscription: Subscription,
}
impl PdfJob {
    fn loading(&self) -> bool {
        self.files.iter().any(|(_, pages)| pages.is_none())
    }
    fn usable(&self) -> Vec<(PathBuf, u32)> {
        self.files
            .iter()
            .filter_map(|(path, pages)| Some((path.clone(), *pages.as_ref()?.as_ref().ok()?)))
            .collect()
    }
    /// The parts a split makes, or what is wrong with the ranges typed.
    fn parts(&self, cx: &App) -> Result<Vec<Vec<u32>>, String> {
        let (_, pages) = self.usable().into_iter().next().ok_or("")?;
        if self.ranges {
            crate::pdf_tools::ranges(self.typed.read(cx).value().as_ref(), pages)
        } else if pages < 2 {
            Err("This PDF has only one page".into())
        } else if pages as usize > crate::pdf_tools::MAX_PARTS {
            Err(format!("That makes more than {} files. Use page ranges.", crate::pdf_tools::MAX_PARTS))
        } else {
            Ok((1..=pages).map(|page| vec![page]).collect())
        }
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", super::interface::thousands(n), if n == 1 { one } else { many })
}

/// The PDF tools' menu, in the info panel and on the selection bar.
pub(super) fn pdf_tools_items(
    menu: PopupMenu,
    owner: &WeakEntity<Seek>,
    several: bool,
    window: &Window,
) -> PopupMenu {
    let mut menu = super::daily::menu_style(menu, window);
    let item = |menu: PopupMenu, icon: &'static str, label: &'static str, tool: Tool| {
        let owner = owner.clone();
        menu.item(
            PopupMenuItem::new(label)
                .icon(Icon::empty().path(icon).size(px(16.)))
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.open_pdf_tool(tool, window, cx));
                }),
        )
    };
    menu = if several {
        item(menu, "seek/merge.svg", "Join into one PDF…", Tool::Merge)
    } else {
        item(menu, "seek/split.svg", "Split into parts…", Tool::Split)
    };
    menu = menu.separator();
    menu = item(menu, "seek/rotate-left.svg", "Rotate pages left", Tool::RotateLeft);
    menu = item(menu, "seek/rotate-right.svg", "Rotate pages right", Tool::RotateRight);
    item(menu, "seek/update-circle.svg", "Rotate pages 180°", Tool::Rotate180)
}

impl Seek {
    pub(super) fn selected_pdfs(&self, cx: &App) -> Vec<PathBuf> {
        let paths = self.inspector_selection(cx).into_iter().map(|key| key.path).collect();
        super::selection_actions::all_fit(paths, crate::pdf_tools::readable)
    }

    pub(super) fn pdf_tools_menu(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let several = match self.count_all_fit(crate::pdf_tools::readable, cx) {
            0 => return None,
            n => n > 1,
        };
        let owner = cx.entity().downgrade();
        Some(
            super::inspector_view::tools_button("pdf-tools", "seek/pdf.svg", "PDF tools", p, cx)
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| pdf_tools_items(menu, &owner, several, window))
                .into_any_element(),
        )
    }

    pub(super) fn open_pdf_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let mut paths = self.selected_pdfs(cx);
        if tool == Tool::Split {
            paths.truncate(1);
        }
        if paths.is_empty() {
            return;
        }
        if paths.len() > LIMIT {
            self.message = Some(format!("Select up to {LIMIT} PDFs at a time."));
            cx.notify();
            return;
        }
        let typed = cx.new(|cx| {
            InputState::new(window, cx)
                .context_menu(false)
                .placeholder("1-3, 5, 8-")
        });
        let subscription = cx.subscribe(&typed, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let read = paths.clone();
        // One file at a time, so each page count shows as it is known.
        let task = cx.spawn(async move |this, cx| {
            for path in read {
                let of = path.clone();
                let pages = cx
                    .background_executor()
                    .spawn(async move { crate::pdf_tools::pages(&of) })
                    .await;
                let gone = this.update(cx, |this, cx| {
                    if let Some(job) = &mut this.pdf_job
                        && let Some(file) = job.files.iter_mut().find(|(p, _)| *p == path)
                    {
                        file.1 = Some(pages);
                        cx.notify();
                    }
                });
                if gone.is_err() {
                    break;
                }
            }
        });
        self.pdf_job = Some(PdfJob {
            tool,
            files: paths.into_iter().map(|path| (path, None)).collect(),
            ranges: false,
            typed,
            progress: None,
            cancel: Arc::new(AtomicBool::new(false)),
            task,
            _subscription: subscription,
        });
        self.image_job_focus.focus(window, cx);
        cx.notify();
    }

    fn move_pdf(&mut self, index: usize, up: bool, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.pdf_job {
            let other = if up { index.checked_sub(1) } else { Some(index + 1) };
            if let Some(other) = other.filter(|other| *other < job.files.len()) {
                job.files.swap(index, other);
                cx.notify();
            }
        }
    }

    fn run_pdf_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = &self.pdf_job else { return };
        if job.loading() || job.progress.is_some() {
            return;
        }
        let tool = job.tool;
        let files: Vec<PathBuf> = job.usable().into_iter().map(|(path, _)| path).collect();
        let parts = if tool == Tool::Split {
            match job.parts(cx) {
                Ok(parts) => parts,
                Err(_) => return,
            }
        } else {
            vec![]
        };
        if files.is_empty() || (tool == Tool::Merge && files.len() < 2) {
            return;
        }
        let total = if tool == Tool::Split { parts.len() } else { files.len() };
        let cancel = job.cancel.clone();
        let (send, receive) = async_channel::unbounded();
        cx.background_executor()
            .spawn(async move {
                let mut step = |done: usize| {
                    let _ = send.try_send(Err(done));
                    !cancel.load(Ordering::Relaxed)
                };
                let (made, failed) = match tool {
                    Tool::Merge => match crate::pdf_tools::merge(&files, &mut step) {
                        Ok(_) => (1, vec![]),
                        Err(error) => (0, vec![error]),
                    },
                    Tool::Split => match crate::pdf_tools::split(&files[0], &parts, &mut step) {
                        Ok(made) => (made.len(), vec![]),
                        Err(error) => (0, vec![error]),
                    },
                    tool => {
                        let (mut made, mut failed) = (0, vec![]);
                        for (index, path) in files.iter().enumerate() {
                            if !step(index) {
                                break;
                            }
                            match crate::pdf_tools::rotate(path, tool) {
                                Ok(_) => made += 1,
                                Err(error) => failed.push(format!("{}: {error}", file_name(path))),
                            }
                        }
                        (made, failed)
                    }
                };
                let stopped = cancel.load(Ordering::Relaxed);
                let _ = send.try_send(Ok((made, failed, stopped)));
            })
            .detach();
        let job = self.pdf_job.as_mut().unwrap();
        job.progress = Some((0, total));
        job.task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = receive.recv().await {
                let done = event.is_ok();
                let _ = this.update_in(cx, |this, window, cx| match event {
                    Err(count) => {
                        if let Some(job) = &mut this.pdf_job {
                            job.progress = Some((count, total));
                        }
                        cx.notify();
                    }
                    Ok((made, failed, stopped)) => {
                        this.pdf_job = None;
                        this.table.read(cx).focus_handle(cx).focus(window, cx);
                        let text = match (tool, made) {
                            (_, 0) if stopped => "Stopped. Nothing was saved.".to_string(),
                            (_, 0) => failed.first().cloned().unwrap_or_else(|| "Nothing was saved".into()),
                            (Tool::Merge, _) => format!("Joined {}", count(total, "PDF", "PDFs")),
                            (Tool::Split, n) => format!("Saved {}", count(n, "part", "parts")),
                            (_, n) => format!("Saved {}", count(n, "copy", "copies")),
                        };
                        this.message = failed.first().cloned();
                        this.show_toast(text, false, window, cx);
                        cx.notify();
                    }
                });
                if done {
                    break;
                }
            }
        });
        cx.notify();
    }

    pub(super) fn close_pdf_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = &self.pdf_job
            && job.progress.is_some()
        {
            // Stop after the file being written; finished files stay.
            job.cancel.store(true, Ordering::Relaxed);
            return;
        }
        self.pdf_job = None;
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn pdf_tool_view(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        use crate::tokens::*;
        let Some(job) = &self.pdf_job else {
            return div().into_any_element();
        };
        let usable = job.usable();
        let loading = job.loading();
        let running = job.progress.is_some();
        let title = match job.tool {
            Tool::Merge => format!("Join {}", count(job.files.len(), "PDF", "PDFs")),
            Tool::Split => format!("Split {}", file_name(&job.files[0].0)),
            Tool::RotateLeft => "Rotate pages left".into(),
            Tool::RotateRight => "Rotate pages right".into(),
            Tool::Rotate180 => "Rotate pages 180°".into(),
        };
        let parts = (job.tool == Tool::Split && !loading).then(|| job.parts(cx));
        let mut body = div().flex().flex_col().gap_3();
        if job.tool == Tool::Split {
            let choice = usize::from(job.ranges);
            body = body
                .child(super::settings_view::segmented(
                    "pdf-split",
                    &["Every page", "Page ranges"],
                    choice,
                    self.segment_motion.get("pdf-split").copied(),
                    self.motion_enabled,
                    p,
                    cx,
                    move |this, index, window, cx| {
                        this.slide_segment("pdf-split", choice, index);
                        if let Some(job) = &mut this.pdf_job {
                            job.ranges = index == 1;
                            if job.ranges {
                                job.typed.update(cx, |input, cx| input.focus(window, cx));
                            }
                        }
                        cx.notify();
                    },
                ))
                .when(job.ranges, |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().w(px(200.)).child(Input::new(&job.typed).min_h(FIELD_HEIGHT)))
                            .child(
                                div()
                                    .text_size(TEXT_SMALL)
                                    .text_color(p.muted)
                                    .child("Each comma starts a new file"),
                            ),
                    )
                });
        }
        let mut rows = div()
            .id("pdf-tool-rows")
            .max_h(px(300.))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        let line = |index: usize, name: String, detail: String, ok: bool| {
            div()
                .id(("pdf-tool-row", index))
                .h(px(38.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(p.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(TEXT_BODY)
                        .text_color(if ok { p.text } else { p.muted })
                        .child(name),
                )
                .child(div().flex_shrink_0().text_size(TEXT_SMALL).text_color(p.muted).child(detail))
        };
        match &parts {
            Some(Ok(parts)) => {
                let source = &job.files[0].0;
                for (index, part) in parts.iter().enumerate().take(100) {
                    rows = rows.child(line(
                        index,
                        crate::pdf_tools::part_name(source, part),
                        count(part.len(), "page", "pages"),
                        true,
                    ));
                }
                if parts.len() > 100 {
                    rows = rows.child(line(100, format!("and {} more", parts.len() - 100), String::new(), false));
                }
            }
            Some(Err(_)) => {}
            None => {
                let last = job.files.len() - 1;
                for (index, (path, pages)) in job.files.iter().enumerate() {
                    let (detail, ok) = match pages {
                        None => ("Reading…".into(), true),
                        Some(Ok(n)) => (count(*n as usize, "page", "pages"), true),
                        Some(Err(error)) => (format!("Skipped: {error}"), false),
                    };
                    let step = |id: &'static str, icon: &'static str, label: &'static str, up: bool, on: bool| {
                        gpui_base::Button::new((id, index))
                            .accessibility_label(format!("{label}: {}", file_name(path)))
                            .size(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(RADIUS_ROW)
                            .disabled(!on)
                            .when(!on, |b| b.opacity(0.3))
                            .when(on, |b| b.hover(move |s| s.bg(p.hover)))
                            .child(Icon::empty().path(icon).size(px(14.)))
                            .on_click(cx.listener(move |this, _, _, cx| this.move_pdf(index, up, cx)))
                    };
                    rows = rows.child(
                        line(index, file_name(path), detail, ok).when(job.tool == Tool::Merge && !running, |row| {
                            row.child(
                                div()
                                    .flex()
                                    .child(step("pdf-up", "icons/chevron-up.svg", "Move up", true, index > 0))
                                    .child(step("pdf-down", "icons/chevron-down.svg", "Move down", false, index < last)),
                            )
                        }),
                    );
                }
            }
        }
        body = body.child(rows);
        let problem = match (&parts, usable.is_empty(), loading) {
            // An empty box is not a mistake yet; its placeholder shows how.
            (Some(Err(_)), false, _) if job.ranges && job.typed.read(cx).value().trim().is_empty() => None,
            (Some(Err(error)), false, _) => Some(error.clone()),
            (Some(Err(_)), true, _) => job.files[0].1.as_ref().and_then(|r| r.as_ref().err().cloned()),
            (None, _, false) if job.tool == Tool::Merge && usable.len() < 2 => {
                Some("Joining needs at least two PDFs".into())
            }
            _ => None,
        };
        let making = match (&parts, job.tool) {
            (Some(Ok(parts)), _) => parts.len(),
            (Some(Err(_)), _) => 0,
            (None, Tool::Merge) => usize::from(usable.len() > 1),
            (None, Tool::Split) => 0,
            (None, _) => usable.len(),
        };
        let note = if let Some((done, total)) = job.progress {
            if job.tool == Tool::Merge && done == total { "Saving…".into() } else { format!("{} of {total}…", (done + 1).min(total)) }
        } else if loading {
            "Reading…".into()
        } else if let Some(problem) = &problem {
            problem.clone()
        } else if job.tool == Tool::Merge {
            let pages: u32 = usable.iter().map(|(_, n)| n).sum();
            format!(
                "{}, {} · originals are kept",
                crate::pdf_tools::merged_name(&usable[0].0),
                count(pages as usize, "page", "pages")
            )
        } else if making == 0 {
            String::new()
        } else {
            format!("{} · originals are kept", count(making, "new file", "new files"))
        };
        let progress_bar = job.progress.map(|(done, total)| {
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .overflow_hidden()
                .map(|d| crate::liquid::groove(d, p))
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .map(|d| crate::liquid::filled(d, p.accent, p))
                        .w(relative(done as f32 / total.max(1) as f32)),
                )
        });
        let ready = !loading && !running && making > 0;
        let action = match job.tool {
            Tool::Merge => "Join",
            Tool::Split => "Split",
            _ if making == 1 => "Save copy",
            _ => "Save copies",
        };
        div()
            .id("pdf-tool-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("pdf-tool")
                    .role(Role::Dialog)
                    .aria_label(title.clone())
                    .track_focus(&self.image_job_focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        let Some(job) = &this.pdf_job else { return };
                        if event.keystroke.key == "enter"
                            && (this.image_job_focus.is_focused(window)
                                || job.typed.read(cx).focus_handle(cx).contains_focused(window, cx))
                        {
                            this.run_pdf_tool(window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .w(px(560.))
                    .max_w(relative(0.94))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .rounded(RADIUS_CARD)
                    .bg(crate::appearance::modal_surface(p))
                    .border_1()
                    .border_color(crate::appearance::float_edge(p))
                    .shadow(crate::liquid::float_shadow(p))
                    .text_color(p.text)
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT_TITLE)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(body)
                    .children(progress_bar)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(TEXT_SMALL)
                                    .text_color(p.muted)
                                    .child(note),
                            )
                            .child(
                                Button::new("pdf-tool-cancel")
                                    .map(|b| crate::liquid::button(b, crate::liquid::Pane::Plain, p, cx))
                                    .h(button_height())
                                    .px(px(12.))
                                    .rounded(RADIUS_CONTROL)
                                    .accessibility_label(if running { "Stop" } else { "Cancel" })
                                    .child(super::interface::button_text(if running { "Stop" } else { "Cancel" }))
                                    .on_click(cx.listener(|this, _, window, cx| this.close_pdf_tool(window, cx))),
                            )
                            .child(
                                Button::new("pdf-tool-save")
                                    .h(button_height())
                                    .px(px(12.))
                                    .rounded(RADIUS_CONTROL)
                                    .map(|b| crate::liquid::button(b, crate::liquid::Pane::Main, p, cx))
                                    .accessibility_label(action)
                                    .disabled(!ready)
                                    .child(super::interface::button_text(action))
                                    .on_click(cx.listener(|this, _, window, cx| this.run_pdf_tool(window, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }
}
