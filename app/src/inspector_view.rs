use super::*;
use gpui_component_assets::IconName as Glyph;
use std::sync::atomic::AtomicBool;

pub(super) struct State {
    key: Option<(Vec<media::Key>, bool)>,
    revision: u64,
    cancel: Arc<AtomicBool>,
    pub summary: Option<crate::inspector::Summary>,
    pub loading: bool,
    pub rested: bool,
    /// Whether the rarely needed facts are unfolded.
    pub more: bool,
    task: Task<()>,
}
impl State {
    pub fn new() -> Self {
        Self {
            key: None,
            revision: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            summary: None,
            loading: false,
            rested: false,
            more: false,
            task: Task::ready(()),
        }
    }
    pub fn invalidate(&mut self) {
        self.key = None;
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Drop for State {
    fn drop(&mut self) {
        self.cancel();
    }
}
/// The bar of icon actions at the foot of the panel, on clear glass.
pub(super) fn tray(p: crate::appearance::Palette) -> Div {
    let bar = div()
        .mx_4()
        .mt_2()
        .mb_4()
        .h(px(36.))
        .px_1()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .rounded(crate::tokens::RADIUS_CONTROL);
    if p.glass.on {
        crate::liquid::clear(bar, p)
    } else {
        bar.bg(p.text.opacity(0.045)).border_1().border_color(p.line)
    }
}
/// The tools for one kind of file, as a small glass button that opens them.
pub(super) fn tools_button(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    p: crate::appearance::Palette,
    cx: &App,
) -> Button {
    crate::liquid::button(Button::new(id), crate::liquid::Pane::Plain, p, cx)
        .size(px(32.))
        .p_0()
        .rounded(crate::tokens::RADIUS_CONTROL)
        .accessibility_label(label)
        .tooltip(label)
        .child(Icon::empty().path(icon).size(px(16.)).text_color(p.text))
}
pub(super) fn tray_button(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    p: crate::appearance::Palette,
) -> Button {
    Button::new(id)
        .ghost()
        .h(px(28.))
        .w(px(32.))
        .p_0()
        .rounded(crate::tokens::RADIUS_ROW)
        .accessibility_label(label)
        .tooltip(label)
        .child(Icon::empty().path(icon).size(px(16.)).text_color(p.muted))
}
/// One fact: what it is on the left, quiet; its value on the right.
fn fact(label: &'static str, value: impl Into<SharedString>, p: crate::appearance::Palette) -> Div {
    div()
        .h(px(26.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .text_size(px(12.))
        .line_height(px(16.))
        .child(div().flex_shrink_0().text_color(p.muted).child(label))
        .child(div().min_w_0().truncate().child(value.into()))
}
fn facts(p: crate::appearance::Palette) -> Div {
    div().mt_3().pt_2().flex().flex_col().flex_shrink_0().border_t_1().border_color(p.line)
}
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", super::interface::thousands(n), if n == 1 { one } else { many })
}
/// Up to five colours that stand for a picture (its bytes as BGRA): the
/// commonest ones that differ clearly from each other, vivid ones favoured.
/// Looks at about 4,000 pixels, whatever the size.
fn main_colours(bytes: &[u8]) -> Vec<u32> {
    let step = (bytes.len() / 4 / 4096).max(1);
    let mut bins: std::collections::HashMap<u16, (u32, [u32; 3])> = Default::default();
    for px in bytes.chunks_exact(4).step_by(step).filter(|px| px[3] > 200) {
        let key = (px[2] as u16 >> 4) << 8 | (px[1] as u16 >> 4) << 4 | px[0] as u16 >> 4;
        let bin = bins.entry(key).or_default();
        bin.0 += 1;
        for (sum, value) in bin.1.iter_mut().zip([px[2], px[1], px[0]]) {
            *sum += value as u32;
        }
    }
    let mut ranked: Vec<(f32, u16, [i32; 3])> = bins
        .into_iter()
        .map(|(key, (n, sum))| {
            let c = sum.map(|s| (s / n) as i32);
            let vivid = (c.iter().max().unwrap() - c.iter().min().unwrap()) as f32 / 255.;
            (n as f32 * (0.35 + vivid), key, c)
        })
        .collect();
    // The key breaks ties, so the same picture always gives the same order.
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut chosen: Vec<[i32; 3]> = Vec::new();
    for (_, _, c) in ranked {
        if chosen.iter().all(|o| o.iter().zip(c).map(|(a, b)| (a - b).abs()).sum::<i32>() > 90) {
            chosen.push(c);
            if chosen.len() == 5 {
                break;
            }
        }
    }
    chosen.iter().map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect()
}
/// The nearest two folders of `path`, enough to place it at a glance.
fn place(path: &std::path::Path) -> String {
    let parts: Vec<String> = seek_engine::paths::native(&seek_engine::paths::internal(path))
        .components()
        .filter(|part| !matches!(part, std::path::Component::RootDir))
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts[parts.len().saturating_sub(2)..].join(" \u{203a} ")
}
impl Seek {
    /// The picture at the top of the panel, in a frame of one height so the
    /// facts below never jump from file to file.
    pub(super) fn info_picture(&self, row: &Row, p: crate::appearance::Palette) -> AnyElement {
        let folder = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
        let visual = matches!(
            crate::icons::kind(&row.file.path, folder),
            crate::icons::Kind::Image | crate::icons::Kind::Video
        );
        div()
            .h(px(200.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(crate::tokens::RADIUS_CONTROL)
            .map(|d| if p.glass.on { crate::liquid::clear(d, p) } else { d.bg(p.text.opacity(0.035)) })
            .child(super::interface::file_image(
                row,
                if visual { 200. } else { 136. },
                &self.atlas,
                &self.cache,
                true,
            ))
            .into_any_element()
    }

    /// A name with the tools for that kind of file beside it, level with its
    /// first line: they belong to the file, not to the list of facts or the
    /// everyday actions.
    fn beside_tools(&self, name: Div, p: crate::appearance::Palette, cx: &mut Context<Self>) -> Div {
        let tools = self.image_tools_menu(p, cx).or_else(|| self.pdf_tools_menu(p, cx));
        div()
            .flex()
            .items_center()
            .gap_3()
            .flex_shrink_0()
            .child(name.flex_1().min_w_0())
            .children(tools.map(|tools| div().flex_shrink_0().child(tools)))
    }

    pub(super) fn info_title(
        &self,
        row: &Row,
        folder_total: Option<u64>,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let size = folder_total.map_or(row.size.to_string(), crate::backend::size_text);
        let name = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(3.))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(row.name.clone()),
            )
            .child(
                div().text_size(px(12.)).line_height(px(16.)).text_color(p.muted).child(
                    if size.chars().any(|c| c.is_ascii_digit()) {
                        format!("{}, {size}", row.kind)
                    } else {
                        row.kind.to_string()
                    },
                ),
            );
        self.beside_tools(name, p, cx).mt_4()
    }

    /// The selected picture's main colours, from the preview already shown.
    fn picture_colours(&self, row: &Row) -> Option<Vec<u32>> {
        if crate::icons::kind(&row.file.path, false) != crate::icons::Kind::Image {
            return None;
        }
        let image = match self.cache.lock().unwrap().get(&media::Key::new(row, media::PREVIEW_EDGE, false)) {
            Some(media::Value::Image(Some(image))) => image,
            _ => return None,
        };
        let colours = main_colours(image.as_bytes(0)?);
        (colours.len() > 1).then_some(colours)
    }

    /// What is known about one item: the few facts worth a glance, and the
    /// rest folded under More.
    pub(super) fn info_facts(
        &self,
        row: &Row,
        details: Option<&media::Details>,
        folder_total: Option<u64>,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let folder = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
        let summary = self.inspector.summary.as_ref().filter(|_| folder);
        let wait = || "\u{2026}".to_string();
        let mut list = facts(p);
        if folder {
            list = list.child(fact(
                "Contains",
                match summary {
                    Some(sum) => format!(
                        "{}{}, {}",
                        if sum.complete() { "" } else { "At least " },
                        count(sum.files as usize, "file", "files"),
                        count(sum.folders as usize, "folder", "folders")
                    ),
                    None => wait(),
                },
                p,
            ));
        }
        let path = seek_engine::paths::native(&seek_engine::paths::internal(&row.file.path)).display().to_string();
        list = list
            .child(fact("Modified", details.map_or_else(wait, |d| d.modified.clone()), p))
            .child(fact("Created", details.map_or_else(wait, |d| d.created.clone()), p))
            .child(
                fact("Where", place(row.file.path.parent().unwrap_or(&row.file.path)), p)
                    .id("info-where")
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(path.clone()).build(window, cx)
                    }),
            );
        if let Some(colours) = self.picture_colours(row) {
            list = list.child(
                fact("Colours", "", p).child(div().flex().gap(px(6.)).children(colours.into_iter().map(|hex| {
                    let text = format!("#{hex:06X}");
                    let copied = text.clone();
                    div()
                        .id(SharedString::from(format!("colour-{hex:06x}")))
                        .role(Role::Button)
                        .aria_label(format!("Copy {text}"))
                        .size(px(16.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(rgb(hex))
                        .border_1()
                        .border_color(p.text.opacity(0.18))
                        .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(text.clone()).build(window, cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                            this.message = Some(format!("Copied {copied}"));
                            cx.notify();
                        }))
                }))),
            );
        }
        let more = self.inspector.more;
        list = list.child(
            div()
                .id("info-more")
                .role(Role::Button)
                .aria_label("More details")
                .aria_expanded(more)
                .h(px(28.))
                .mx(px(-8.))
                .px(px(8.))
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .rounded(crate::tokens::RADIUS_ROW)
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(p.muted)
                .hover(move |d| d.bg(p.hover).text_color(p.text))
                .child("More")
                .child(Icon::new(if more { Glyph::ChevronUp } else { Glyph::ChevronDown }).size(px(13.)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.inspector.more = !this.inspector.more;
                    cx.notify();
                })),
        );
        if !more {
            return list;
        }
        let bytes = details.and_then(|d| d.bytes).or(folder_total);
        if let Some(bytes) = bytes {
            list = list.child(fact("Exact size", count(bytes as usize, "byte", "bytes"), p));
        }
        let on_disk = match summary {
            Some(sum) => Some(sum.disk),
            None => details.and_then(|d| d.size_on_disk),
        };
        if let Some(on_disk) = on_disk {
            list = list.child(fact("Size on disk", crate::backend::size_text(on_disk), p));
        }
        if let Some(d) = details {
            if d.opened.chars().any(|c| c.is_ascii_digit()) {
                list = list.child(fact("Last opened", d.opened.clone(), p));
            }
            if let Some(volume) = &d.volume {
                list = list.child(fact("Drive", volume.clone(), p));
            }
            if let Some(owner) = &d.owner {
                // The account; the computer's name before it says nothing here.
                list = list.child(fact("Owner", owner.rsplit('\\').next().unwrap_or(owner).to_string(), p));
            }
            if let Some(attributes) = &d.attributes {
                list = list.child(fact("Attributes", attributes.clone(), p));
            }
        }
        if folder {
            list = list.child(self.info_recount(p, cx));
        }
        list
    }

    /// Counts a folder or a selection again, or stops the count under way.
    fn info_recount(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> AnyElement {
        let loading = self.inspector.loading;
        div()
            .id("refresh-inspector-totals")
            .role(Role::Button)
            .aria_label(if loading { "Stop counting" } else { "Count again" })
            .h(px(28.))
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .rounded(crate::tokens::RADIUS_ROW)
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(p.muted)
            .hover(move |d| d.bg(p.hover).text_color(p.text))
            .child(if loading { "Stop counting" } else { "Count again" })
            .on_click(cx.listener(move |this, _, _, cx| {
                if loading {
                    this.inspector.cancel();
                } else {
                    this.inspector.invalidate();
                    this.refresh_preview(cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn inspector_selection(&self, cx: &App) -> Vec<media::Key> {
        let table = self.table.read(cx);
        let data = table.delegate();
        if data.selected_many.is_empty() {
            return self
                .selected(cx)
                .map(|r| vec![media::Key::new(&r, 0, true)])
                .unwrap_or_default();
        }
        data.rows
            .iter()
            .filter(|r| data.selected_many.contains(&r.file.path))
            .map(|r| media::Key::new(r, 0, true))
            .collect()
    }
    pub(super) fn refresh_inspector(&mut self, cx: &mut Context<Self>) {
        let keys = if self.preview_enlarged {
            self.selected(cx)
                .map(|row| vec![media::Key::new(&row, 0, true)])
                .unwrap_or_default()
        } else if self.panel || matches!(self.view, View::Gallery | View::Columns) {
            self.inspector_selection(cx)
        } else {
            vec![]
        };
        let next = (keys.clone(), self.panel && !self.preview_enlarged);
        if self.inspector.key.as_ref() == Some(&next) {
            return;
        }
        self.inspector.cancel();
        self.inspector.revision = self.inspector.revision.wrapping_add(1);
        let revision = self.inspector.revision;
        self.inspector.task = Task::ready(());
        self.inspector.key = Some(next.clone());
        self.inspector.rested = false;
        self.inspector.cancel = Arc::new(AtomicBool::new(false));
        if keys.is_empty() {
            self.inspector.summary = None;
            self.inspector.loading = false;
            return;
        }
        let cancel = self.inspector.cancel.clone();
        let calculate = self.panel
            && !self.preview_enlarged
            && (keys.len() > 1 || keys.iter().any(|key| key.folder));
        // Compute an immediate in-memory summary from the selected rows so
        // multi-selection updates seamlessly on frame 0 with zero "Calculating..."
        // flash; the background scan then refines exact disk/subfolder totals in place.
        if calculate {
            let table = self.table.read(cx);
            let data = table.delegate();
            let mut instant = crate::inspector::Summary {
                selected: keys.len(),
                ..Default::default()
            };
            let selected_set: std::collections::HashSet<&std::path::PathBuf> =
                keys.iter().map(|k| &k.path).collect();
            for row in data.rows.iter() {
                if !selected_set.contains(&row.file.path) {
                    continue;
                }
                let is_dir = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
                if is_dir {
                    instant.selected_folders += 1;
                    instant.folders += 1;
                    *instant.kinds.entry("Folder".into()).or_default() += 1;
                } else {
                    instant.selected_files += 1;
                    instant.files += 1;
                    instant.bytes = instant.bytes.saturating_add(row.file.size);
                    let est_disk = if row.file.kind & seek_engine::walk::FLAG_CLOUD != 0
                        || row.file.size == 0
                    {
                        0
                    } else {
                        row.file.size.div_ceil(4096) * 4096
                    };
                    instant.disk = instant.disk.saturating_add(est_disk);
                    let kind = row
                        .file
                        .path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_uppercase())
                        .unwrap_or_else(|| "File".into());
                    *instant.kinds.entry(kind).or_default() += 1;
                }
            }
            self.inspector.summary = Some(instant);
            self.inspector.loading = false;
        } else {
            self.inspector.summary = None;
            self.inspector.loading = false;
        }
        self.inspector.task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(120))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.revision == revision {
                    this.inspector.rested = true;
                    this.refresh_preview(cx);
                    cx.notify();
                }
            });
            if !calculate {
                return;
            }
            let paths = keys.into_iter().map(|k| k.path).collect::<Vec<_>>();
            let summary = cx
                .background_executor()
                .spawn(async move { crate::inspector::scan(&paths, &cancel) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.revision == revision && this.inspector.key.as_ref() == Some(&next)
                {
                    this.inspector.summary = Some(summary);
                    this.inspector.loading = false;
                    cx.notify();
                }
            });
        });
    }
    /// Several items: how many, of what kinds, and their size together.
    pub(super) fn inspector_totals(
        &self,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = self.table.read(cx).delegate().selected_many.len();
        let summary = self
            .inspector
            .summary
            .as_ref()
            .filter(|sum| !self.inspector.loading && sum.selected == chosen);
        let quiet = |text: String| {
            div().text_size(px(12.)).line_height(px(16.)).text_color(p.muted).child(text)
        };
        let head = div().flex().flex_col().gap(px(3.)).child(
            div()
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(count(chosen, "item", "items")),
        );
        let Some(sum) = summary else {
            return div().flex().flex_col().flex_shrink_0().child(head.child(quiet("Counting\u{2026}".into()))).child(self.info_recount(p, cx)).into_any_element();
        };
        let kinds = sum.kinds.iter().map(|(kind, n)| format!("{} {kind}", super::interface::thousands(*n))).collect::<Vec<_>>().join(", ");
        let mut view = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .child(self.beside_tools(head.child(quiet(kinds)), p, cx));
        let least = if sum.complete() { "" } else { "At least " };
        let mut list = facts(p).child(fact(
            "Total size",
            format!("{least}{}", crate::backend::size_text(sum.bytes)),
            p,
        ));
        if sum.folders > 0 {
            list = list.child(fact(
                "Contains",
                format!(
                    "{least}{}, {}",
                    count(sum.files as usize, "file", "files"),
                    count(sum.folders as usize, "folder", "folders")
                ),
                p,
            ));
        }
        view = view.child(list);
        if !sum.complete() {
            view = view
                .child(quiet(format!(
                    "{}{} skipped, {} unreadable",
                    if sum.cancelled { "Stopped. " } else { "" },
                    sum.skipped, sum.errors
                )))
                .child(self.info_recount(p, cx));
        }
        view.into_any_element()
    }

    /// Scrollable breakdown of selected items shown in the Info panel during
    /// multi-selection so vertical space is purposefully occupied with zero dead gap.
    pub(super) fn inspector_multi_list(
        &self,
        p: crate::appearance::Palette,
        cx: &App,
    ) -> AnyElement {
        const MAX_SHOWN: usize = 60;
        let table = self.table.read(cx);
        let data = table.delegate();
        let selected_rows: Vec<Row> = data
            .rows
            .iter()
            .filter(|r| data.selected_many.contains(&r.file.path))
            .take(MAX_SHOWN + 1)
            .cloned()
            .collect();
        let total_selected = data.selected_many.len();
        let overflow = total_selected.saturating_sub(MAX_SHOWN);
        let mut list = div()
            .id("inspector-multi-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pt_1();
        for (idx, row) in selected_rows.iter().take(MAX_SHOWN).enumerate() {
            let is_dir = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
            let size_label = if is_dir {
                "Folder".to_string()
            } else {
                super::storage_view::human(row.file.size)
            };
            list = list.child(
                div()
                    .id(("multi-item", idx))
                    .h(crate::tokens::button_height())
                    .px_2()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(crate::tokens::RADIUS_ROW)
                    .hover(move |s| s.bg(p.hover))
                    .child(super::interface::file_image(
                        row,
                        16.,
                        &self.atlas,
                        &self.cache,
                        false,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .child(row.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(crate::tokens::FONT_MONO)
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(size_label),
                    ),
            );
        }
        if overflow > 0 {
            list = list.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(format!("+{overflow} more items selected")),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .mt_2()
            .pt_1()
            .border_t_1()
            .border_color(p.line)
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{count, place};
    use std::path::Path;

    #[test]
    fn a_place_is_its_nearest_two_folders() {
        assert_eq!(place(Path::new(r"C:\Users\me\Files\Work")), "Files \u{203a} Work");
        assert_eq!(place(Path::new(r"C:\Work")), "C: \u{203a} Work");
        assert_eq!(place(Path::new(r"C:\")), "C:");
    }

    #[test]
    fn a_picture_gives_its_distinct_colours() {
        // Three parts orange, one part blue, a little transparent red.
        let mut bytes = [[20u8, 120, 240, 255]; 300].concat();
        bytes.extend([[200u8, 60, 20, 255]; 100].concat());
        bytes.extend([[0u8, 0, 255, 0]; 50].concat());
        assert_eq!(super::main_colours(&bytes), vec![0xF07814, 0x143CC8]);
        assert!(super::main_colours(&[]).is_empty());
    }
    #[test]
    fn counts_read_as_words() {
        assert_eq!(count(1, "file", "files"), "1 file");
        assert_eq!(count(1204, "file", "files"), "1,204 files");
    }
}
