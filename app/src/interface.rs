use super::*;
use gpui_component::Selectable;
use gpui_component::menu::{ContextMenuExt, DropdownMenu};
use gpui_component_assets::IconName as Glyph;
use std::collections::HashSet;

pub(super) fn needs_shell(row: &Row) -> bool {
    row.file.kind & 3 != seek_engine::walk::KIND_LINK && !plain_folder(row)
}
/// A folder wears Seek's own icon; a drive keeps the one Windows gives it.
fn plain_folder(row: &Row) -> bool {
    row.file.kind & 3 == seek_engine::walk::KIND_DIR && row.file.path.parent().is_some()
}
pub(super) fn request_media(
    worker: &media::Worker,
    visible: &Arc<Mutex<HashSet<media::Key>>>,
    extra: &Arc<Mutex<HashSet<media::Key>>>,
    cache: &Arc<Mutex<media::Cache>>,
) {
    let mut keys = visible.lock().unwrap().clone();
    keys.extend(extra.lock().unwrap().iter().cloned());
    // Keep completed, visible keys wanted. A reply or filesystem event must
    // not cancel the rest of a thumbnail batch just because one image loaded.
    let _ = cache;
    worker.request(keys);
}
pub(super) fn thumbnail_allowed(row: &Row, settings: &Settings) -> bool {
    settings.image_thumbnails
        || !matches!(
            crate::icons::kind(&row.file.path, false),
            crate::icons::Kind::Image | crate::icons::Kind::Video
        )
}
pub(super) fn file_image(
    row: &Row,
    size: f32,
    atlas: &Atlas,
    cache: &Arc<Mutex<media::Cache>>,
    thumbnails: bool,
) -> AnyElement {
    if plain_folder(row) {
        return img(atlas.sized(crate::icons::Kind::Folder, size))
            .size(px(size))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
            .into_any_element();
    }
    let edge = if size <= 24. {
        32
    } else if size <= 128. {
        128
    } else {
        media::PREVIEW_EDGE
    };
    let key = media::Key::new(row, edge, false);
    let value = if thumbnails {
        let mut guard = cache.lock().unwrap();
        let primary = guard.get(&key);
        if primary.is_some() || edge != media::PREVIEW_EDGE {
            primary
        } else {
            // While a 768px preview decodes (~10–25ms on first cold click), show any
            // already-decoded smaller real thumbnail instead of flashing "Loading preview...".
            let is_visual = matches!(
                crate::icons::kind(&row.file.path, row.file.kind & 3 == seek_engine::walk::KIND_DIR),
                crate::icons::Kind::Image | crate::icons::Kind::Video
            );
            if is_visual {
                [128u16, 32u16].into_iter().find_map(|fallback_edge| {
                    match guard.get(&media::Key::new(row, fallback_edge, false)) {
                        Some(media::Value::Image(Some(img))) => Some(media::Value::Image(Some(img))),
                        _ => None,
                    }
                })
            } else {
                None
            }
        }
    } else {
        None
    };
    // A small association icon enlarged to preview size visibly flashes before
    // the real shell image arrives. Reserve the final bounds while it loads;
    // an icon fallback is appropriate only after an actual provider failure.
    let visual = matches!(
        crate::icons::kind(&row.file.path, row.file.kind & 3 == seek_engine::walk::KIND_DIR),
        crate::icons::Kind::Image | crate::icons::Kind::Video
    );
    // Programs, installers and other icon-only files: show the icon already
    // loaded for the row while the large one loads. Opening a fresh download
    // can wait seconds on the antivirus scan; a text placeholder looked hung.
    let value = if thumbnails && edge == media::PREVIEW_EDGE && value.is_none() && !visual {
        let mut guard = cache.lock().unwrap();
        [128u16, 32u16].into_iter().find_map(|fallback_edge| {
            match guard.get(&media::Key::new(row, fallback_edge, false)) {
                Some(media::Value::Image(Some(img))) => Some(media::Value::Image(Some(img))),
                _ => None,
            }
        })
    } else {
        value
    };
    if thumbnails && edge == media::PREVIEW_EDGE && value.is_none() && visual && needs_shell(row) {
        return div()
            .size(px(size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.))
            .child("Loading preview...")
            .into_any_element();
    }
    let image = match value {
        Some(media::Value::Image(Some(i))) => i,
        _ => {
            let folder = row.file.kind & 3 == seek_engine::walk::KIND_DIR;
            // The file type's own Windows icon (32 px) when it's already
            // known, else Seek's icon for the kind.
            (size <= 32.)
                .then(|| crate::icons::type_icon(&row.file.path, folder))
                .flatten()
                .unwrap_or_else(|| atlas.sized(crate::icons::kind(&row.file.path, folder), size))
        }
    };
    let display_size = {
        let px_size = image.size(0);
        let max_native = px_size.width.0.max(px_size.height.0);
        if size > 128. && max_native > 0 && max_native <= 96 {
            // Keep small extracted .exe/.msi icons (32–48px) crisp and balanced
            // rather than over-stretching them to 200px.
            112.
        } else {
            size
        }
    };
    img(image)
        .size(px(display_size))
        .object_fit(ObjectFit::Contain)
        .flex_shrink_0()
        .into_any_element()
}
fn fluent_icon(icon: Glyph, size: f32) -> AnyElement {
    Icon::new(icon).size(px(size)).into_any_element()
}
// Base controls inherit a one-em line box, placing Segoe's visible ink low.
/// A download glyph after the name of a cloud placeholder that is not on
/// this PC (OneDrive and other sync providers).
pub(super) fn cloud_badge(row: &Row, p: crate::appearance::Palette) -> Option<AnyElement> {
    (row.file.kind & seek_engine::walk::FLAG_CLOUD != 0).then(|| {
        div()
            .flex_shrink_0()
            .id("cloud-badge")
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new("Not downloaded").build(window, cx)
            })
            .child(
                Icon::empty()
                    .path("icons/cloud-download.svg")
                    .size(px(13.))
                    .text_color(p.tints.blue),
            )
            .into_any_element()
    })
}
/// Words exactly in the middle of the bordered button they are in, whatever
/// fraction of a pixel it lies on. Laid out as text, a line is rounded apart
/// from its box and can end up a pixel high or low, and the margins inside the
/// first and last letters push it sideways. So these are drawn from the box as
/// it is on screen and from the letters themselves.
pub(super) fn centred_text(label: impl Into<SharedString>, size: Pixels) -> Div {
    let label: SharedString = label.into();
    let drawn = label.clone();
    div()
        .relative()
        .h_full()
        .flex()
        .items_center()
        // A dialog is drawn apart from the window, without its font.
        .font_family(crate::tokens::FONT_UI)
        .text_size(size)
        .line_height(px(20.))
        // Holds the width; what is seen is drawn over it.
        .child(div().opacity(0.).child(label))
        .child(
            canvas(
                |_, _, _| (),
                move |area, _, window, cx| {
                    let style = window.text_style();
                    let text = window.text_system().clone();
                    let font = text.resolve_font(&style.font());
                    let scale = window.scale_factor();
                    let line = text.shape_line(drawn.clone(), size, &[style.to_run(drawn.len())], None);
                    let margin = |letter: Option<char>, last: bool| {
                        let letter = letter.unwrap_or(' ');
                        match (text.typographic_bounds(font, size, letter), text.advance(font, size, letter)) {
                            (Ok(ink), Ok(whole)) if last => whole.width - ink.right(),
                            (Ok(ink), Ok(_)) => ink.left(),
                            _ => px(0.),
                        }
                    };
                    let (before, after) = (margin(drawn.chars().next(), false), margin(drawn.chars().last(), true));
                    // The button's own edges, in whole pixels of the screen.
                    let edge = |at: Pixels| (at.as_f32() * scale).round();
                    let border = px(1.);
                    let (top, bottom) = (edge(area.top() - border), edge(area.bottom() + border));
                    let capitals = (text.cap_height(font, size).as_f32() * scale).round();
                    let baseline = px(((top + bottom + capitals) / 2.).round() / scale);
                    let height = px(20.);
                    let origin = point(
                        area.center().x - line.width() / 2. + (after - before) / 2.,
                        baseline - (height - line.ascent - line.descent) / 2. - line.ascent,
                    );
                    let _ = line.paint(origin, height, gpui::TextAlign::Left, None, window, cx);
                },
            )
            .absolute()
            .inset_0(),
        )
}
pub(super) fn button_text(label: impl Into<SharedString>) -> Div {
    div()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .line_height(px(20.))
        .child(label.into())
}
/// How full a drive is; it warms when little is left.
pub(super) fn space_bar(used: u64, total: u64, p: crate::appearance::Palette) -> Div {
    let used = used as f32 / total.max(1) as f32;
    let fill = if used > 0.92 { p.tints.orange } else { p.accent.opacity(0.75) };
    div().h(px(6.)).w_full().rounded(px(3.)).map(|d| crate::liquid::groove(d, p)).child(
        div()
            .h_full()
            .w(relative(used.clamp(0.02, 1.)))
            .rounded(px(3.))
            .map(|d| crate::liquid::filled(d, fill, p)),
    )
}
fn tool(id: &'static str, icon: Glyph, label: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .w(px(32.))
        .h(px(30.))
        .px_0()
        .py_0()
        .rounded(px(5.))
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    if id == "hidden" || matches!(icon, Glyph::Settings | Glyph::Info) {
                        Icon::default()
                            .path(if id == "hidden" {
                                "seek/hidden-files.svg"
                            } else if icon == Glyph::Info {
                                "icons/info.svg"
                            } else {
                                "icons/settings.svg"
                            })
                            .size(px(14.))
                            .flex_shrink_0()
                            .into_any_element()
                    } else {
                        fluent_icon(
                            icon,
                            if matches!(icon, Glyph::PanelLeft) {
                                16.
                            } else {
                                14.
                            },
                        )
                    },
                ),
        )
        .tooltip(label)
        .accessibility_label(label)
}
fn toolbar_state(button: Button, active: bool, p: crate::appearance::Palette, cx: &App) -> Button {
    button
        .custom(
            gpui_component::button::ButtonCustomVariant::new(cx)
                .color(if active {
                    p.accent.opacity(0.10)
                } else {
                    rgba(0).into()
                })
                .foreground(if active { p.text } else { p.muted })
                .hover(p.accent.opacity(0.10))
                .active(p.accent.opacity(0.16)),
        )
        .when(active, |b| crate::liquid::lit(b, p))
        .selected(active)
}
/// The width the sidebar takes, its glass panel and the even gap around it.
pub(super) const SIDEBAR: f32 = 232.;
/// Related tools in one piece of glass, with the same gap all round them:
/// the editors, Quick Look and page numbers.
pub(super) fn tool_capsule(p: crate::appearance::Palette) -> Div {
    toolbar_group(p).px(px(2.)).gap(px(2.))
}
pub(super) const CAPSULE_TOOL: Pixels = px(26.);
fn toolbar_group(p: crate::appearance::Palette) -> Div {
    let dark = p.text.l > 0.5;
    let group = div()
        .occlude()
        .flex()
        .items_center()
        .gap_0()
        .flex_shrink_0()
        .h(px(32.))
        .rounded(crate::tokens::RADIUS_CONTROL);
    if p.glass.on {
        // A piece of glass holding related controls.
        return crate::liquid::raised(group, &p.glass);
    }
    // One faint fill groups related controls; no border or distracting contrast.
    group.bg(Hsla::from(if dark {
        rgba(0xffffff0a)
    } else {
        rgba(0x0000000a)
    }))
}
fn toolbar_separator(p: crate::appearance::Palette) -> Div {
    div().w(px(1.)).h(px(20.)).flex_shrink_0().bg(p.line)
}
/// Thumbnail size the Photos view asks for: sharp at 148 px on 150% scale.
pub(super) const PHOTO_EDGE: u16 = 256;
/// A Photos tile's picture: the thumbnail filling the square (cropped), or
/// the kind's icon, centred, while it loads.
fn photo_image(
    row: &Row,
    atlas: &Atlas,
    cache: &Arc<Mutex<media::Cache>>,
    allowed: bool,
    crop: bool,
) -> AnyElement {
    let found = allowed
        .then(|| {
            let mut guard = cache.lock().unwrap();
            [PHOTO_EDGE, 128].into_iter().find_map(|edge| {
                match guard.get(&media::Key::new(row, edge, false)) {
                    Some(media::Value::Image(Some(image))) => Some(image),
                    _ => None,
                }
            })
        })
        .flatten();
    match found {
        Some(image) => img(image)
            .size_full()
            .object_fit(if crop { ObjectFit::Cover } else { ObjectFit::Contain })
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                img(atlas.get(crate::icons::kind(&row.file.path, false)))
                    .size(px(40.))
                    .opacity(0.6),
            )
            .into_any_element(),
    }
}
/// Photos view: square tiles and the gap between them.
pub(super) const PHOTO_TILE: f32 = 148.;
pub(super) const PHOTO_GAP: f32 = 4.;
/// The Photos view's month rail.
const PHOTO_RAIL: f32 = 72.;
/// Shows only `period` (a year, or a month of it) in a Photos grid.
fn set_photo_period(
    table: &Entity<TableState<Rows>>,
    period: Option<(i32, Option<u32>)>,
    scroll: &UniformListScrollHandle,
    cx: &mut App,
) {
    table.update(cx, |table, cx| {
        let data = table.delegate_mut();
        if data.photo_period == period {
            return;
        }
        data.photo_period = period;
        data.sorted();
        data.selected_many.clear();
        table.clear_selection(cx);
        table.refresh(cx);
    });
    scroll.scroll_to_item(0, ScrollStrategy::Top);
}
/// The Photos date menu: all dates, each year, and each month with photos.
fn photo_period_menu(
    mut menu: gpui_component::menu::PopupMenu,
    table: Entity<TableState<Rows>>,
    scroll: UniformListScrollHandle,
    window: &mut Window,
    cx: &mut Context<gpui_component::menu::PopupMenu>,
) -> gpui_component::menu::PopupMenu {
    use gpui_component::menu::{PopupMenu, PopupMenuItem};
    let (period, months) = {
        let data = table.read(cx).delegate();
        let mut media: Vec<&Row> = data.base_rows.iter().filter(|row| super::is_photo(row)).collect();
        media.sort_by_key(|row| std::cmp::Reverse(row.file.mtime));
        let months = crate::photo_months::months(&media, |r| r.file.mtime, |r| {
            crate::icons::kind(&r.file.path, false) == crate::icons::Kind::Video
        });
        (data.photo_period, months)
    };
    let pick = |label: String, value: Option<(i32, Option<u32>)>| {
        let table = table.clone();
        let scroll = scroll.clone();
        PopupMenuItem::new(label)
            .checked(period == value)
            .on_click(move |_, _, cx| set_photo_period(&table, value, &scroll, cx))
    };
    menu = menu.item(pick("All dates".into(), None));
    let mut years: Vec<i32> = months.iter().map(|m| m.year).collect();
    years.dedup();
    let month_items = |year: i32| -> Vec<PopupMenuItem> {
        months
            .iter()
            .filter(|m| m.year == year)
            .map(|m| {
                pick(
                    format!("{}  \u{00b7}  {}", m.title(), m.photos + m.videos),
                    Some((m.year, Some(m.month))),
                )
            })
            .collect()
    };
    let year_total = |year: i32| -> usize {
        months.iter().filter(|m| m.year == year).map(|m| m.photos + m.videos).sum()
    };
    if years.len() == 1 {
        // One year: its months straight away.
        let year = years[0];
        menu = menu.separator().item(pick(format!("All of {year}  \u{00b7}  {}", year_total(year)), Some((year, None))));
        for item in month_items(year) {
            menu = menu.item(item);
        }
        return menu;
    }
    menu = menu.separator();
    for year in years {
        let items = month_items(year);
        let all = pick(format!("All of {year}  \u{00b7}  {}", year_total(year)), Some((year, None)));
        let sub = PopupMenu::build(window, cx, move |sub, window, _| {
            let mut sub = super::daily::menu_style(sub, window).item(all).separator();
            for item in items {
                sub = sub.item(item);
            }
            sub
        });
        let chosen = period.is_some_and(|(y, _)| y == year);
        menu = menu.item(PopupMenuItem::submenu(year.to_string(), sub).checked(chosen));
    }
    menu
}
/// Which path folders fold into one "…": whether the drive stays shown,
/// and how many folders after it are hidden. The nearest folders identify a
/// place better than its ancestors, so those fold first; the item itself
/// never does.
pub(super) fn crumb_elision(names: &[String], budget: f32, split: bool) -> (bool, usize) {
    let width = |name: &String| name.chars().count() as f32 * 6.4 + 34.;
    if split {
        // Narrow panes: the two nearest folders, as before.
        return (false, names.len().saturating_sub(2));
    }
    let total: f32 = names.iter().map(width).sum();
    if total <= budget || names.len() <= 2 {
        return (true, 0);
    }
    let ellipsis = 26.;
    let mut used = width(&names[0]) + ellipsis + width(&names[names.len() - 1]);
    // Add folders back from the nearest while they fit.
    let mut kept = 1;
    for name in names[1..names.len() - 1].iter().rev() {
        if used + width(name) > budget {
            break;
        }
        used += width(name);
        kept += 1;
    }
    (true, names.len() - 1 - kept)
}
pub(super) fn grid_row_height(view: View, options: crate::icon_view::IconView) -> Pixels {
    px(if view == View::Gallery {
        136.
    } else if view == View::Photos {
        PHOTO_TILE + PHOTO_GAP
    } else {
        options.row_height()
    })
}
pub(super) fn heading(label: &'static str, p: crate::appearance::Palette) -> Div {
    div()
        .px_2()
        .h(px(30.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .mb_2()
        .when(label != "Favorites", |d| d.mt_3())
        .line_height(px(20.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.muted)
        .child(label)
}
fn window_controls(p: crate::appearance::Palette, window: &Window) -> AnyElement {
    let mut controls = toolbar_group(p);
    for (id, area, icon, label) in [
        (
            "minimize",
            WindowControlArea::Min,
            Glyph::WindowMinimize,
            "Minimize",
        ),
        (
            "maximize",
            WindowControlArea::Max,
            if window.is_maximized() {
                Glyph::WindowRestore
            } else {
                Glyph::WindowMaximize
            },
            "Maximize or restore",
        ),
        (
            "close",
            WindowControlArea::Close,
            Glyph::WindowClose,
            "Close",
        ),
    ] {
        let close = id == "close";
        controls = controls.child(
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .window_control_area(area)
                .w(px(26.))
                .h(px(30.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| {
                    s.bg(if close { rgb(0xc42b1c).into() } else { p.hover })
                        .text_color(if close { rgb(0xffffff).into() } else { p.text })
                })
                .child(Icon::new(icon).size(px(11.))),
        );
    }
    controls.into_any_element()
}
pub(super) fn disclosure(
    row: &Row,
    depth: usize,
    expanded: bool,
    toggle_anim: Option<u64>,
    owner: WeakEntity<Seek>,
) -> AnyElement {
    let mut gutter = div()
        .w(px(20. + depth as f32 * 16.))
        .flex_shrink_0()
        .flex()
        .justify_end()
        .items_center();
    if row.file.kind & 3 == seek_engine::walk::KIND_DIR {
        let path = row.file.path.clone();
        let chevron = Icon::new(if expanded {
            Glyph::ChevronDown
        } else {
            Glyph::ChevronRight
        })
        .size(px(13.));
        let chevron_el: AnyElement = if let Some(generation) = toggle_anim {
            div()
                .flex()
                .items_center()
                .justify_center()
                .child(chevron)
                .with_animation(
                    SharedString::from(format!("tree-chevron-{generation}-{}", path.display())),
                    crate::motion::state(),
                    move |d, t| {
                        let dy = if expanded { (1. - t) * -2. } else { (1. - t) * 2. };
                        d.opacity(0.45 + 0.55 * t).mt(px(dy))
                    },
                )
                .into_any_element()
        } else {
            chevron.into_any_element()
        };
        gutter = gutter.child(
            Button::new(format!("expand-{}", path.display()))
                .ghost()
                .with_size(px(22.))
                .w(px(20.))
                .h(px(24.))
                .px_0()
                .accessibility_label(format!(
                    "{} {}",
                    if expanded { "Collapse" } else { "Expand" },
                    row.name
                ))
                .child(chevron_el)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = owner.update(cx, |this, cx| {
                        this.expand_folder(path.clone(), !expanded, cx);
                        this.table.read(cx).focus_handle(cx).focus(window, cx);
                    });
                }),
        );
    }
    gutter.into_any_element()
}

impl Seek {
    pub(super) fn expand_folder(&mut self, path: PathBuf, expand: bool, cx: &mut Context<Self>) {
        let selected = self.selected(cx).map(|r| r.file.path.clone());
        let motion_on = self.motion_enabled;
        if !expand && motion_on {
            // Play a smooth collapse animation on visible descendant rows before
            // removing them from the flattened tree.
            let mut generation = 0u64;
            let mut has_children = false;
            self.table.update(cx, |table, cx| {
                let data = table.delegate_mut();
                has_children = data
                    .rows
                    .iter()
                    .any(|r| r.file.path != path && r.file.path.starts_with(&path));
                if has_children {
                    data.tree_motion_gen = data.tree_motion_gen.wrapping_add(1);
                    generation = data.tree_motion_gen;
                    data.tree_motion = Some((path.clone(), false, generation));
                    data.tree_collapsing = Some((path.clone(), generation));
                    table.refresh(cx);
                }
            });
            if has_children {
                let path_done = path.clone();
                self.tree_collapse_task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(crate::motion::EXIT).await;
                    let _ = this.update(cx, |this, cx| {
                        let selected = this.selected(cx).map(|r| r.file.path.clone());
                        this.table.update(cx, |table, cx| {
                            let data = table.delegate_mut();
                            if data
                                .tree_collapsing
                                .as_ref()
                                .is_none_or(|(_, g)| *g != generation)
                            {
                                return;
                            }
                            data.tree_collapsing = None;
                            data.expanded.retain(|p| !p.starts_with(&path_done));
                            data.children.retain(|p, _| !p.starts_with(&path_done));
                            data.sorted();
                            let selection = selected
                                .as_ref()
                                .and_then(|p| data.rows.iter().position(|r| &r.file.path == p))
                                .or_else(|| {
                                    data.rows.iter().position(|r| r.file.path == path_done)
                                });
                            if let Some(i) = selection {
                                table.set_selected_row(i, cx);
                            }
                            table.refresh(cx);
                        });
                        this.submit(cx);
                        this.refresh_preview(cx);
                        cx.notify();
                    });
                });
                cx.notify();
                return;
            }
        }
        self.tree_collapse_task = Task::ready(());
        self.table.update(cx, |table, cx| {
            let data = table.delegate_mut();
            data.tree_collapsing = None;
            if expand {
                data.expanded.insert(path.clone());
            } else {
                data.expanded.retain(|p| !p.starts_with(&path));
                data.children.retain(|p, _| !p.starts_with(&path));
            }
            if motion_on {
                data.tree_motion_gen = data.tree_motion_gen.wrapping_add(1);
                data.tree_motion = Some((path.clone(), expand, data.tree_motion_gen));
            } else {
                data.tree_motion = None;
            }
            data.sorted();
            let selection = selected
                .as_ref()
                .and_then(|p| data.rows.iter().position(|r| &r.file.path == p))
                .or_else(|| data.rows.iter().position(|r| r.file.path == path));
            if let Some(i) = selection {
                table.set_selected_row(i, cx);
            }
            table.refresh(cx);
        });
        self.submit(cx);
        self.refresh_preview(cx);
        cx.notify();
    }
    pub(super) fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        self.refresh_inspector(cx);
        self.sync_text_reader(cx);
        self.sync_document_preview(cx);
        let mut keys = HashSet::new();
        // Gallery and the column view's summary show the selection's preview
        // even with the info panel closed.
        let shows_preview = matches!(self.view, View::Gallery | View::Columns);
        if (self.panel || self.preview_enlarged || shows_preview)
            && let Some(row) = self.selected(cx)
        {
            let info_key = media::Key::info(
                &row,
                self.preferences.automatic_previews || self.preview_enlarged,
            );
            // Keep already-cached details so the info panel never flashes back
            // to "Loading..." during the brief selection-rest debounce.
            if self.inspector.rested || self.cache.lock().unwrap().get(&info_key).is_some() {
                keys.insert(info_key);
            }
            if (self.preferences.automatic_previews || self.preview_enlarged || shows_preview)
                && needs_shell(&row)
                && (crate::document_preview::Key::new(&row, 0).is_none()
                    || self.view == View::Gallery)
            {
                keys.insert(media::Key::new(&row, media::PREVIEW_EDGE, false));
                if self.preview_enlarged
                    && row.file.kind & 3 == seek_engine::walk::KIND_FILE
                    && crate::icons::kind(&row.file.path, false) == crate::icons::Kind::Image
                {
                    keys.insert(media::Key::new(
                        &row,
                        crate::document_preview::ENLARGED_EDGE,
                        false,
                    ));
                }
            }
            // Prefetch & retain PREVIEW_EDGE thumbnails for neighboring visual rows
            // so stepping across PNGs/JPEGs/MP4s renders in 0ms with zero loading flash.
            if self.preferences.automatic_previews || shows_preview {
                let table = self.table.read(cx);
                if let Some(sel) = table.selected_row() {
                    let rows = &table.delegate().rows;
                    let start = sel.saturating_sub(2);
                    let end = (sel + 4).min(rows.len());
                    for neighbor in &rows[start..end] {
                        if neighbor.file.path != row.file.path
                            && neighbor.file.kind & 3 == seek_engine::walk::KIND_FILE
                            && needs_shell(neighbor)
                            && matches!(
                                crate::icons::kind(&neighbor.file.path, false),
                                crate::icons::Kind::Image | crate::icons::Kind::Video
                            )
                        {
                            keys.insert(media::Key::new(neighbor, media::PREVIEW_EDGE, false));
                        }
                    }
                }
            }
        }
        keys.extend(self.document_keys());
        let retired = self.cache.lock().unwrap().retain_previews(&keys);
        self.document_images_to_drop.extend(retired);
        *self.extra.lock().unwrap() = keys;
        request_media(&self.media, &self.visible, &self.extra, &self.cache);
    }
    fn sync_document_preview(&mut self, cx: &mut Context<Self>) {
        let mut wanted = ((self.panel || self.view == View::Columns)
            && self.preferences.automatic_previews
            || self.preview_enlarged)
            .then(|| self.selected(cx))
            .flatten()
            .and_then(|r| crate::document_preview::Key::new(&r, 0));
        if let Some(key) = &mut wanted
            && self.preview_enlarged
        {
            key.file.edge = crate::document_preview::ENLARGED_EDGE;
        }
        if let (Some(old), Some(next)) = (&self.document_key, &mut wanted)
            && old.file.path == next.file.path
            && old.file.mtime == next.file.mtime
            && old.file.size == next.file.size
        {
            next.page = old.page;
        }
        if self.document_key != wanted {
            if self.document_key.as_ref().map(|k| &k.file.path)
                != wanted.as_ref().map(|k| &k.file.path)
            {
                self.document_pages = None;
            }
            if let Some(Ok(old)) = self.document.take()
                && let Some(image) = old.image
            {
                self.document_images_to_drop.push(image);
            }
            self.document_key = wanted.clone();
            self.documents.request(wanted.clone());
            self.watch_preview(wanted, cx);
            #[cfg(feature = "benchmarks")]
            crate::metrics::interaction(
                "document_request",
                serde_json::json!({"active":self.document_key.is_some(),"retained":self.document.is_some()}),
            );
        }
    }
    fn watch_preview(&mut self, key: Option<crate::document_preview::Key>, cx: &mut Context<Self>) {
        self.preview_watchdog = if key.is_some() {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(crate::preview_diagnostics::UI_WATCHDOG)
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.document_key == key && this.document.is_none() {
                        this.documents.request(None);
                        this.document = Some(Err(
                            "Preview timed out. Try again or open the document in its app".into(),
                        ));
                        cx.notify();
                    }
                });
            })
        } else {
            Task::ready(())
        };
    }
    pub(super) fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.content_mode && view != View::List {
            return;
        }
        let view_idx = |v: View| match v {
            View::List => 0,
            View::Icons => 1,
            View::Gallery => 2,
            View::Columns => 3,
            View::Photos => 4,
        };
        if self.view != view {
            self.slide_segment("view-switcher", view_idx(self.view), view_idx(view));
            self.view_motion = self.view_motion.wrapping_add(1);
        }
        let was_largest = self.largest.take().is_some();
        #[cfg(feature = "benchmarks")]
        crate::metrics::interaction("view", serde_json::json!({"view":format!("{view:?}")}));
        self.view = view;
        self.remember_folder_look(cx);
        self.remember_session(cx);
        if was_largest {
            self.submit(cx);
        }
        self.visible.lock().unwrap().clear();
        self.refresh_preview(cx);
        cx.notify();
    }
    /// The empty-space menu's state for the focused pane, given its table's sort.
    pub(super) fn background_state(
        &self,
        sort: Option<(usize, ColumnSort)>,
        cx: &App,
    ) -> super::daily::Background {
        super::daily::Background {
            folder: self.scope.clone().filter(|_| {
                self.input.read(cx).value().trim().is_empty()
                    && !self.content_mode
                    && self.largest.is_none()
            }),
            view: self.view,
            sort,
            hidden: self.show_hidden,
        }
    }
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_from = f32::from_bits(self.sidebar_width.load(Ordering::Relaxed));
        self.sidebar = !self.sidebar;
        self.sidebar_motion = self.sidebar_motion.wrapping_add(1);
        cx.notify();
    }
    pub(super) fn toggle_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        if !self.on_page() {
            self.view_motion = self.view_motion.wrapping_add(1);
        }
        self.save_preferences(window, cx);
        self.submit(cx);
    }
    pub(super) fn save_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_background(cx);
        *crate::mcp::owner::POLICY.write().unwrap() = crate::mcp::owner::Policy {
            can_change: self.preferences.agents_can_change,
            folders: self.preferences.agent_folders.clone(),
        };
        self.preferences.show_hidden = self.show_hidden;
        self.store.save(&self.preferences);
        crate::appearance::apply(&self.preferences, Some(window), cx);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().preferences = self.preferences.clone();
            table.delegate().refresh_media();
            cx.notify();
        });
        for slot in &self.panes {
            slot.table.update(cx, |table, cx| {
                table.delegate_mut().preferences = self.preferences.clone();
                cx.notify();
            });
        }
        self.columns
            .sync_filters(self.show_hidden, &self.preferences.exclusions);
        // Unfocused folder panes re-read when hidden files or exclusions change.
        for index in 0..self.panes.len() {
            let filters_changed = self.panes[index].applied_view.as_ref().is_some_and(
                |(_, _, hidden, exclusions, _, _)| {
                    *hidden != self.show_hidden || *exclusions != self.preferences.exclusions
                },
            );
            if filters_changed {
                self.load_inactive(index, cx);
            }
        }
        self.refresh_preview(cx);
        cx.notify();
    }
    pub(super) fn set_table_sort(
        &mut self,
        sort: Option<(usize, ColumnSort)>,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selected(cx).map(|r| r.file.path.clone());
        self.table.update(cx, |table, cx| {
            let rows = table.delegate_mut();
            rows.sort = sort;
            for (i, c) in rows.columns.iter_mut().enumerate() {
                c.sort = Some(
                    sort.filter(|(col, _)| *col == i)
                        .map_or(ColumnSort::Default, |(_, dir)| dir),
                );
            }
            rows.sorted();
            rows.refresh_media();
            let next = selected.and_then(|p| rows.rows.iter().position(|r| r.file.path == p));
            if let Some(i) = next {
                table.set_selected_row(i, cx);
            }
            table.refresh(cx);
        });
    }
    pub(super) fn clear_sort(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_table_sort(None, cx);
        self.remember_folder_look(cx);
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        self.sort_open = false;
        self.refresh_preview(cx);
        cx.notify();
    }
    pub(super) fn sort_by(
        &mut self,
        column: usize,
        direction: ColumnSort,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_table_sort(Some((column, direction)), cx);
        self.remember_folder_look(cx);
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        self.sort_open = false;
        self.refresh_preview(cx);
        cx.notify();
    }
    /// Release after a press on a multi-selected grid item: select only it,
    /// unless the press became a drag.
    pub(super) fn release_selection(&mut self, index: usize, cx: &mut Context<Self>) {
        if cx.has_active_drag() {
            return;
        }
        let collapsed = self.table.update(cx, |table, _| {
            let data = table.delegate_mut();
            if data.pending_collapse.take() != Some(index) {
                return false;
            }
            crate::selection::change(
                &data.rows,
                &mut data.selected_many,
                &mut data.selection_anchor,
                Some(index),
                index,
                crate::selection::Input {
                    shift: false,
                    control: false,
                    keyboard: false,
                },
            );
            data.drag_paths = Arc::new(crate::selection::ordered(&data.rows, &data.selected_many));
            true
        });
        if collapsed {
            self.refresh_preview(cx);
            cx.notify();
        }
    }
    pub(super) fn select_modified(
        &mut self,
        index: usize,
        shift: bool,
        control: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table.update(cx, |table, _| {
            let current = table.selected_row();
            let data = table.delegate_mut();
            let keep = data.rows.get(index).is_some_and(|row| {
                crate::selection::press_keeps_selection(
                    &data.selected_many,
                    &row.file.path,
                    shift,
                    control,
                )
            });
            data.pending_collapse = keep.then_some(index);
            if !keep {
                crate::selection::change(
                    &data.rows,
                    &mut data.selected_many,
                    &mut data.selection_anchor,
                    current,
                    index,
                    crate::selection::Input {
                        shift,
                        control,
                        keyboard: false,
                    },
                );
            }
            data.drag_paths = Arc::new(crate::selection::ordered(&data.rows, &data.selected_many));
        });
        self.table.update(cx, |t, cx| t.set_selected_row(index, cx));
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        self.refresh_preview(cx);
        cx.notify();
    }
    /// Ordered list of discovered drives, user's custom order first.
    pub(super) fn ordered_locations(&self) -> Vec<PathBuf> {
        let order = &self.preferences.location_order;
        // What is indexed and still here, then what has been plugged in.
        let here: Vec<&PathBuf> = self.roots.iter().filter(|path| !self.drive_gone(path)).chain(self.other_drives()).collect();
        let mut all: Vec<PathBuf> = order.iter().filter(|p| here.contains(p)).cloned().collect();
        all.extend(here.into_iter().filter(|p| !order.contains(p)).cloned());
        all
    }
    /// Put `moved` where `before` is in the Locations order.
    fn move_location(
        &mut self,
        moved: PathBuf,
        before: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if moved == before || !self.roots.contains(&moved) {
            return;
        }
        let mut all = self.ordered_locations();
        all.retain(|p| *p != moved);
        let at = all.iter().position(|p| *p == before).unwrap_or(all.len());
        all.insert(at, moved);
        self.preferences.location_order = all;
        self.save_preferences(window, cx);
    }
    /// Shift `path` up (`delta = -1`) or down (`delta = 1`) in Locations order.
    fn move_location_by(
        &mut self,
        path: PathBuf,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut all = self.ordered_locations();
        let Some(index) = all.iter().position(|p| *p == path) else {
            return;
        };
        let next = index as isize + delta;
        if next < 0 || next as usize >= all.len() {
            return;
        }
        all.swap(index, next as usize);
        self.preferences.location_order = all;
        self.save_preferences(window, cx);
    }
    pub(super) fn toggle_location_hidden(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hidden = &mut self.preferences.hidden_locations;
        if let Some(at) = hidden.iter().position(|p| *p == path) {
            hidden.remove(at);
        } else {
            hidden.push(path);
        }
        self.save_preferences(window, cx);
    }
    fn sidebar_view(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut scroll = div()
            .id("sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pb_3()
            .flex()
            .flex_col()
            .pt_2();
        let mut favorites_part = Some(self.favorites_section(p, cx));
        let mut locations_part: Vec<AnyElement> = Vec::with_capacity(2);
        let locations_collapsed = self.preferences.locations_collapsed && !self.editing_locations;
        let editing_locations = self.editing_locations;
        locations_part.push(
            div()
                .mt_3()
                .mb_1()
                .h(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .id("locations-heading")
                        .role(Role::Button)
                        .aria_label("This PC")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(crate::tokens::RADIUS_ROW)
                        .cursor_pointer()
                        .line_height(px(20.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.muted)
                        .map(|d| match self.this_pc.is_some() {
                            true if p.glass.on => crate::liquid::on(d, p).text_color(p.text),
                            true => d.bg(p.hover).text_color(p.text),
                            false => d.hover(move |s| s.text_color(p.text).bg(p.hover)),
                        })
                        // The arrow folds the list; the name opens the page.
                        .child(
                            div()
                                .id("locations-fold-arrow")
                                .role(Role::Button)
                                .aria_label(if locations_collapsed { "Expand This PC" } else { "Collapse This PC" })
                                .rounded(px(4.))
                                .hover(move |s| s.bg(p.text.opacity(0.10)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.editing_locations = false;
                                    this.preferences.locations_collapsed =
                                        !this.preferences.locations_collapsed;
                                    if this.motion_enabled {
                                        this.sidebar_state.trigger_section_motion(
                                            false,
                                            !this.preferences.locations_collapsed,
                                        );
                                    }
                                    this.save_preferences(window, cx);
                                }))
                                .size(px(16.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(if locations_collapsed {
                                        Glyph::ChevronRight
                                    } else {
                                        Glyph::ChevronDown
                                    })
                                    .size(px(12.))
                                    .text_color(p.muted),
                                ),
                        )
                        .child("This PC")
                        .on_click(cx.listener(|this, _, window, cx| this.open_this_pc(window, cx))),
                )
                .when(
                    self.ordered_locations().len() > 1 || !self.preferences.hidden_locations.is_empty(),
                    |row| {
                    row.child(
                        div()
                            .id("edit-locations-toggle")
                            .role(Role::Button)
                            .aria_label(if editing_locations {
                                "Done editing locations"
                            } else {
                                "Edit locations"
                            })
                            .px_2()
                            .h(px(22.))
                            .flex()
                            .items_center()
                            .rounded(crate::tokens::RADIUS_CONTROL)
                            .cursor_pointer()
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if editing_locations { p.accent } else { p.muted })
                            .hover(move |s| s.bg(p.hover).text_color(p.text))
                            .child(if editing_locations { "Done" } else { "Edit" })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.editing_locations = !this.editing_locations;
                                if this.editing_locations && this.preferences.locations_collapsed {
                                    this.preferences.locations_collapsed = false;
                                    this.save_preferences(window, cx);
                                } else {
                                    cx.notify();
                                }
                            })),
                    )
                })
                .into_any_element(),
        );
        // The user's order first, then any new locations; hidden ones are shown
        // in Edit mode or while "Show hidden" is on.
        let mut roots = self.ordered_locations();
        // Network drives have a group of their own.
        roots.retain(|root| !self.is_network_drive(root));
        let hidden_count = roots
            .iter()
            .filter(|p| self.preferences.hidden_locations.contains(p))
            .count();
        let loc_motion = self
            .sidebar_state
            .locations_motion
            .filter(|(expanding, at, _)| super::sidebar_view::folding(*expanding, *at));
        if !locations_collapsed || loc_motion.is_some() {
            let mut loc_body = div().flex().flex_col().gap(px(4.));
            if !self.show_hidden_locations && !editing_locations {
                roots.retain(|p| !self.preferences.hidden_locations.contains(p));
            }
            let total_roots = roots.len();
            for (index, path) in roots.iter().enumerate() {
                let path = path.clone();
                let hidden = self.preferences.hidden_locations.contains(&path);
                let reorder_target = path.clone();
                let menu_path = path.clone();
                let menu_owner = cx.entity().downgrade();
                let drop_path = path.clone();
                let feedback_path = path.clone();
                let tab_path = path.clone();
                let tab_owner = cx.entity().downgrade();
                let selected = self.scope.as_ref() == Some(&path) && !self.on_page();
                let capacity = self.places.capacity.get(&path).cloned();
                let name = self.location_name(&path);
                let up_path = path.clone();
                let down_path = path.clone();
                let hide_path = path.clone();
                let click_path = path.clone();
                loc_body = loc_body.child(
                    div()
                        .id(("drive", index))
                        .on_drag(
                            super::drag_split::PlaceDrag {
                                path: Some(path.clone()),
                                label: name.clone(),
                                item: None,
                            },
                            |drag, offset, _, cx| {
                                super::drag_preview::near_cursor(drag.clone(), offset, cx)
                            },
                        )
                        .drag_over::<super::daily::FilesDrag>(move |style, drag, _, _| {
                            if super::daily::drop_allowed(&drag.paths, &feedback_path) {
                                style.bg(p.accent.opacity(0.22))
                            } else {
                                style
                            }
                        })
                        .on_drop(cx.listener({
                            let drop_path = drop_path.clone();
                            move |this, drag: &super::daily::FilesDrag, window, cx| {
                                this.drop_files(drag, drop_path.clone(), window, cx)
                            }
                        }))
                        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(p.accent.opacity(0.22)))
                        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                            this.drop_external(paths, Some(drop_path.clone()), window, cx)
                        }))
                        // Drop one location on another to put it there.
                        .drag_over::<super::drag_split::PlaceDrag>(move |style, drag, _, _| {
                            if drag.item.is_none() && drag.path.is_some() {
                                style.bg(p.accent.opacity(0.12))
                            } else {
                                style
                            }
                        })
                        .on_drop(cx.listener(
                            move |this, drag: &super::drag_split::PlaceDrag, window, cx| {
                                if drag.item.is_none()
                                    && let Some(moved) = drag.path.clone()
                                {
                                    this.move_location(moved, reorder_target.clone(), window, cx);
                                }
                            },
                        ))
                        .when(hidden, |d| d.opacity(0.55))
                        .role(Role::Button)
                        .aria_label(name.clone())
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(30.))
                        .px_2()
                        .rounded(crate::tokens::RADIUS_ROW)
                        .cursor_pointer()
                        .text_color(p.text)
                        .map(|d| {
                            if selected && !editing_locations && !self.vertical_tabs() {
                                if p.glass.on { crate::liquid::on(d, p) } else { d.bg(p.hover) }
                            } else {
                                d.hover(move |s| s.bg(p.hover))
                            }
                        })
                        .child(
                            Icon::empty()
                                .path(self.location_icon(&path))
                                .size(px(16.))
                                .text_color(if selected { p.text } else { p.muted }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .flex()
                                        .items_baseline()
                                        .gap(px(8.))
                                        .line_height(px(18.))
                                        .child(div().flex_1().min_w_0().truncate().child(name))
                                        .when_some(
                                            capacity.clone().filter(|_| !editing_locations),
                                            |line, disk| {
                                                line.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px(11.))
                                                        .text_color(p.muted)
                                                        .child(format!(
                                                            "{} free",
                                                            super::storage_view::human(disk.free)
                                                        )),
                                                )
                                            },
                                        ),
                                )
                                // How full it is; it warms when little is left.
                                .when_some(capacity.clone().filter(|_| !editing_locations), |view, disk| {
                                    view.child(space_bar(disk.total.saturating_sub(disk.free), disk.total, p))
                                }),
                        )
                        .when(selected && !editing_locations && self.vertical_tabs(), |row| {
                            row.font_weight(FontWeight::MEDIUM)
                        })
                        .when(editing_locations, |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id(("loc-up", index))
                                            .role(Role::Button)
                                            .aria_label("Move location up")
                                            .size(px(20.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(crate::tokens::RADIUS_CONTROL)
                                            .when(index > 0, |d| {
                                                d.cursor_pointer()
                                                    .hover(move |s| s.bg(p.hover))
                                            })
                                            .when(index == 0, |d| d.opacity(0.3))
                                            .child(
                                                Icon::new(Glyph::ChevronUp)
                                                    .size(px(12.))
                                                    .text_color(p.muted),
                                            )
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                if index > 0 {
                                                    this.move_location_by(
                                                        up_path.clone(),
                                                        -1,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("loc-down", index))
                                            .role(Role::Button)
                                            .aria_label("Move location down")
                                            .size(px(20.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(crate::tokens::RADIUS_CONTROL)
                                            .when(index + 1 < total_roots, |d| {
                                                d.cursor_pointer()
                                                    .hover(move |s| s.bg(p.hover))
                                            })
                                            .when(index + 1 >= total_roots, |d| d.opacity(0.3))
                                            .child(
                                                Icon::new(Glyph::ChevronDown)
                                                    .size(px(12.))
                                                    .text_color(p.muted),
                                            )
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                if index + 1 < total_roots {
                                                    this.move_location_by(
                                                        down_path.clone(),
                                                        1,
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("loc-hide", index))
                                            .role(Role::Button)
                                            .aria_label(if hidden {
                                                "Show location in sidebar"
                                            } else {
                                                "Hide location from sidebar"
                                            })
                                            .size(px(20.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(crate::tokens::RADIUS_CONTROL)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(p.hover))
                                            .child(
                                                Icon::new(if hidden {
                                                    Glyph::EyeOff
                                                } else {
                                                    Glyph::Eye
                                                })
                                                .size(px(12.))
                                                .text_color(if hidden { p.muted } else { p.text }),
                                            )
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.toggle_location_hidden(
                                                    hide_path.clone(),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                        })
                        .when(!editing_locations && capacity.is_some(), |view| {
                            view.h(px(44.))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !this.editing_locations {
                                this.scope_to(Some(click_path.clone()), window, cx)
                            }
                        }))
                        .context_menu(move |menu, window, _| {
                            let owner = menu_owner.clone();
                            let path = menu_path.clone();
                            // A drive's menu: where it opens, then whether
                            // the sidebar lists it.
                            super::daily::place_menu(menu, tab_owner.clone(), tab_path.clone(), window)
                                .separator()
                                .item(
                                    if hidden {
                                        super::daily::icon_item("Show in sidebar", "icons/eye.svg")
                                    } else {
                                        super::daily::icon_item("Hide from sidebar", "menu/hide.svg")
                                    }
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.toggle_location_hidden(path.clone(), window, cx)
                                        });
                                    }),
                                )
                        }),
                );
            }
            if hidden_count > 0 && !editing_locations {
                let showing = self.show_hidden_locations;
                loc_body = loc_body.child(
                    div()
                        .id("show-hidden-locations")
                        .role(Role::Button)
                        .h(px(26.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded(crate::tokens::RADIUS_ROW)
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .hover(move |s| s.bg(p.hover).text_color(p.text))
                        .child(if showing {
                            "Hide hidden locations".to_string()
                        } else {
                            format!("Show {hidden_count} hidden")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_hidden_locations = !this.show_hidden_locations;
                            cx.notify();
                        })),
                );
            }
            let _ = total_roots;
            let loc_el = match loc_motion {
                Some((expanding, _, generation)) => {
                    super::sidebar_view::fold(loc_body, "locations-fold", expanding, generation)
                }
                None => loc_body.into_any_element(),
            };
            locations_part.push(loc_el);
        }
        locations_part.extend(self.network_groups(p, cx));
        // Tools that look across locations, apart from the places you go.
        let active_tool = if self.storage_page.is_some() {
            Some(0usize)
        } else if self.worktrees_page.is_some() {
            Some(1usize)
        } else {
            None
        };
        let mut tools_list = div().relative().flex().flex_col().gap(px(4.));
        if let Some(active_idx) = active_tool {
            // Multiple of 4 (32px row + 4px gap = 36px) so Windows 125%/150%/175%
            // DPI scaling produces exact integer physical pixels with zero drift.
            const TOOL_STRIDE: f32 = 36.;
            let slide = self
                .segment_motion
                .get("sidebar-tools")
                .copied()
                .filter(|(from, _)| *from <= 1 && *from != active_idx);
            let pill = div()
                .absolute()
                .left_0()
                .right_0()
                .h(px(32.))
                .rounded(crate::tokens::RADIUS_ROW);
            let pill = if p.glass.on { crate::liquid::on(pill, p) } else { pill.bg(p.hover) };
            let pill: AnyElement = match slide {
                Some((from, generation)) if self.motion_enabled => {
                    let from_y = from as f32 * TOOL_STRIDE;
                    let to_y = active_idx as f32 * TOOL_STRIDE;
                    pill.with_animation(
                        ("sidebar-tools-pill", generation as usize),
                        crate::motion::reversible(),
                        move |d, t| d.top(px(from_y + (to_y - from_y) * t)),
                    )
                    .into_any_element()
                }
                _ => pill.top(px(active_idx as f32 * TOOL_STRIDE)).into_any_element(),
            };
            tools_list = tools_list.child(pill);
        }
        let mut tools_part = Some(vec![
            heading("Tools", p).into_any_element(),
            tools_list
                .child(self.storage_row(p, cx))
                .child(self.worktrees_row(p, cx))
                .into_any_element(),
        ]);
        let mut locations_part = Some(locations_part);
        // In the order, and only the sections, the person chose.
        for section in self.preferences.layout.sections() {
            use crate::layout_prefs::SidebarSection;
            let part = match section {
                SidebarSection::Favorites => favorites_part.take(),
                SidebarSection::Locations => locations_part.take(),
                SidebarSection::Tools => tools_part.take(),
            };
            scroll = scroll.children(part.unwrap_or_default());
        }
        let footer = div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .text_size(px(11.))
            .text_color(p.muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .truncate()
                    .child(Icon::new(Glyph::Search).size(px(13.)).text_color(p.muted))
                    .child(format!("{} indexed", thousands(self.status.entries)))
                    .child(
                        div()
                            .id("index-mode")
                            .text_color(p.muted.opacity(0.8))
                            .child(index_mode(&self.status.source).0)
                            .tooltip({
                                let detail = index_mode(&self.status.source).1;
                                move |window, cx| {
                                    gpui_component::tooltip::Tooltip::new(detail).build(window, cx)
                                }
                            }),
                    ),
            )
            .children(self.update_indicator(p, cx));
        // The places sit straight on the frosted window, like the toolbar and
        // the tabs; what floats is the card of files beside them.
        div()
            .w(px(SIDEBAR))
            .flex_shrink_0()
            .h_full()
            .px(px(4.))
            .child(
                div()
                    .id("sidebar-content")
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when(self.vertical_tabs(), |d| d.child(self.tab_column(p, cx)))
                    .child(scroll)
                    .child(footer),
            )
            .into_any_element()
    }
    fn toolbar(
        &self,
        p: crate::appearance::Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let content_owner = cx.entity().downgrade();
        let prefix = div()
            .flex()
            .items_center()
            .gap_1()
            .child(fluent_icon(Glyph::Search, 16.))
            .when(self.content_mode, |d| {
                d.child(
                    Button::new("leave-content")
                        .ghost()
                        .h(px(22.))
                        .px_2()
                        .py_0()
                        .text_size(px(11.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child("Content")
                                .child(Icon::new(Glyph::X).size(px(11.))),
                        )
                        .accessibility_label("Exit content search")
                        .on_click(move |_, window, cx| {
                            let _ = content_owner
                                .update(cx, |this, cx| this.set_content_mode(false, window, cx));
                        }),
                )
            });
        let search = Input::new(&self.input)
            .appearance(false)
            .bordered(false)
            .small()
            .h(px(30.))
            .py_0()
            .prefix(prefix)
            .suffix(self.search_help(p))
            .text_size(px(13.))
            .line_height(px(18.))
            .token(move |token, _, _| {
                if token.token().label().starts_with("Type:") {
                    let label = token.token().label().to_lowercase();
                    let t = p.tints;
                    let tint = [
                        ("image", t.purple),
                        ("video", t.pink),
                        ("audio", t.orange),
                        ("doc", t.blue),
                        ("code", t.cyan),
                        ("archive", t.green),
                        ("folder", t.orange),
                    ]
                    .into_iter()
                    .find(|(kind, _)| label.contains(kind))
                    .map_or(p.accent, |(_, tint)| tint);
                    return div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(token.line_height())
                        .max_w(token.available_width())
                        .px_1()
                        .gap_1()
                        .rounded_md()
                        .bg(tint.opacity(0.16))
                        .text_color(p.text)
                        .text_size(px(11.))
                        .line_height(relative(1.))
                        .child(token.token().label().clone())
                        .child(Icon::new(Glyph::ChevronDown).size(px(10.)))
                        .child(Icon::new(Glyph::X).size(px(11.)))
                        .into_any_element();
                }
                div()
                    .px_2()
                    .rounded_md()
                    .bg(p.accent.opacity(0.26))
                    .text_color(p.text)
                    .child(format!("{} ×", token.token().label()))
                    .into_any_element()
            })
            .on_token_click(move |event, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    let mut text = this.input.read(cx).value().to_string();
                    if text.get(event.range()).is_none() {
                        return;
                    }
                    if text.get(event.range()).is_some_and(|v| {
                        ["type:", "kind:", "ext:"].iter().any(|p| v.starts_with(p))
                    }) {
                        if matches!(event.click(), ClickEvent::Mouse(_))
                            && event.click().position().x >= event.bounds().right() - px(20.)
                        {
                            text.replace_range(event.range(), "");
                            this.input
                                .update(cx, |input, cx| input.set_value(text, window, cx));
                            this.submit(cx);
                        } else {
                            this.kind_popup(event.bounds(), window, cx);
                        }
                        return;
                    }
                    text.replace_range(event.range(), "");
                    this.input
                        .update(cx, |input, cx| input.set_value(text, window, cx));
                    this.decorate_filters(window, cx);
                    this.submit(cx);
                });
            });
        let sidebar = tool("sidebar", Glyph::PanelLeft, "Toggle sidebar (Ctrl+B)")
            .text_color(p.muted)
            .selected(false)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
        let on_tool_page = self.on_page();
        let nav = toolbar_group(p)
            .child(
                tool("back", Glyph::ChevronLeft, "Back")
                    .text_color(p.muted)
                    .disabled(self.history_position == 0 && !on_tool_page)
                    .on_click(cx.listener(|this, _, window, cx| this.history(-1, window, cx))),
            )
            .child(
                tool("forward", Glyph::ChevronRight, "Forward")
                    .text_color(p.muted)
                    .disabled(self.history_position + 1 >= self.history.len() || on_tool_page)
                    .on_click(cx.listener(|this, _, window, cx| this.history(1, window, cx))),
            );
            let selected_view = match self.view {
                View::List => 0usize,
                View::Icons => 1,
                View::Gallery => 2,
                View::Columns => 3,
                View::Photos => 4,
            };
            const VIEW_PAD: f32 = 4.;
            const VIEW_BTN_W: f32 = 30.;
            const VIEW_GAP: f32 = 6.;
            const VIEW_STRIDE: f32 = VIEW_BTN_W + VIEW_GAP;
            // The highlight lies behind the selected button, filling it
            // exactly; while it slides it is offset from there, so at rest
            // it can never sit off the button.
            let view_pill = div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(VIEW_BTN_W))
                .rounded(px(6.))
                .bg(p.accent.opacity(0.13))
                .border_1()
                .border_color(p.accent.opacity(0.22))
                .map(|d| crate::liquid::lit(d, p));
            let view_pill_el: AnyElement = match self
                .segment_motion
                .get("view-switcher")
                .copied()
                .filter(|(from, _)| self.motion_enabled && *from != selected_view)
            {
                Some((from, generation)) => view_pill
                    .left(px((from as f32 - selected_view as f32) * VIEW_STRIDE))
                    .with_animation(
                        SharedString::from(format!("view-switcher-slide-{generation}")),
                        crate::motion::reversible(),
                        move |d, t| {
                            d.left(px((from as f32 - selected_view as f32) * VIEW_STRIDE * (1. - t)))
                        },
                    )
                    .into_any_element(),
                None => view_pill.left_0().into_any_element(),
            };
            let mut view_pill_el = Some(view_pill_el);
            let mut switcher = toolbar_group(p)
                .px(px(VIEW_PAD))
                .gap(px(VIEW_GAP));
            for (id, icon, v, label) in [
                ("list-view", Glyph::List, View::List, "List · Ctrl+1"),
                (
                    "icons-view",
                    Glyph::LayoutGrid,
                    View::Icons,
                    "Icons · Ctrl+2",
                ),
                (
                    "gallery-view",
                    Glyph::GalleryHorizontal,
                    View::Gallery,
                    "Gallery · Ctrl+3",
                ),
                (
                    "columns-view",
                    Glyph::Columns3,
                    View::Columns,
                    "Columns · Ctrl+4",
                ),
                (
                    "photos-view",
                    Glyph::Image,
                    View::Photos,
                    "Photos · Ctrl+5",
                ),
            ] {
                let active = self.view == v;
                let pill = if active { view_pill_el.take() } else { None };
                switcher = switcher.child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .w(px(VIEW_BTN_W))
                        .h(crate::tokens::button_height())
                        .children(pill)
                        .child(
                    tool(id, icon, label)
                        .relative()
                        .w(px(VIEW_BTN_W))
                        .h(crate::tokens::button_height())
                        .rounded(px(6.))
                        .custom(
                            gpui_component::button::ButtonCustomVariant::new(cx)
                                .foreground(if active { p.text } else { p.muted })
                                .hover(p.hover)
                                .active(p.accent.opacity(0.14)),
                        )
                        .disabled(self.content_mode && v != View::List)
                        .toggled(active)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_view(v, cx))),
                        ),
                );
            }
        let panel_visible = self.panel && !self.info_closing && self.selected(cx).is_some();
        let sort_owner = cx.entity().downgrade();
        let sort_open_owner = sort_owner.clone();
        let motion_on = self.motion_enabled;
        let wrap_toggle = |key: &'static str, active: bool, btn: AnyElement| -> AnyElement {
            if !motion_on {
                return btn;
            }
            div()
                .flex()
                .items_center()
                .child(btn)
                .with_animation(
                    (key, usize::from(active)),
                    crate::motion::state(),
                    |d, t| d.opacity(0.65 + 0.35 * t),
                )
                .into_any_element()
        };
        use crate::layout_prefs::ToolbarItem;
        let layout = self.preferences.layout.clone();
        let mut tool_items: Vec<(ToolbarItem, AnyElement)> = Vec::with_capacity(4);
        if layout.shows(ToolbarItem::Hidden) {
            tool_items.push((ToolbarItem::Hidden, (wrap_toggle(
                "tb-hidden",
                self.show_hidden,
                toolbar_state(
                    tool(
                        "hidden",
                        if self.show_hidden {
                            Glyph::Eye
                        } else {
                            Glyph::EyeOff
                        },
                        "Show hidden and system files (Ctrl+H)",
                    )
                    .w(px(30.))
                    .h(crate::tokens::button_height())
                    .rounded(px(6.)),
                    self.show_hidden,
                    p,
                    cx,
                )
                .toggled(self.show_hidden)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_hidden(window, cx)))
                .into_any_element(),
            )
            ).into_any_element()));
        }
        if layout.shows(ToolbarItem::Sort) {
            let active_sort = self.table.read(cx).delegate().sort;
            tool_items.push((ToolbarItem::Sort, (
                toolbar_state(
                    tool("sort", Glyph::ArrowDownUp, "Sort results")
                        .w(px(30.))
                        .h(crate::tokens::button_height())
                        .rounded(px(6.)),
                    self.sort_open,
                    p,
                    cx,
                )
                .dropdown_menu(move |mut menu, window, _| {
                    menu = super::daily::menu_style(menu, window);
                    let best_owner = sort_owner.clone();
                    menu = menu.item(
                        gpui_component::menu::PopupMenuItem::new("Best match")
                            .checked(active_sort.is_none())
                            .on_click(move |_, window, cx| {
                                let _ = best_owner
                                    .update(cx, |this, cx| this.clear_sort(window, cx));
                            }),
                    );
                    for (i, label, direction) in [
                        (0, "Name A–Z", ColumnSort::Ascending),
                        (0, "Name Z–A", ColumnSort::Descending),
                        (1, "Newest first", ColumnSort::Descending),
                        (1, "Oldest first", ColumnSort::Ascending),
                        (2, "Size: largest first", ColumnSort::Descending),
                        (2, "Size: smallest first", ColumnSort::Ascending),
                        (3, "Type", ColumnSort::Ascending),
                    ] {
                        let owner = sort_owner.clone();
                        menu = menu.item(
                            gpui_component::menu::PopupMenuItem::new(label)
                                .checked(active_sort == Some((i, direction)))
                                .on_click(move |_, window, cx| {
                                    let _ = owner
                                        .update(cx, |this, cx| this.sort_by(i, direction, window, cx));
                                }),
                        );
                    }
                    menu
                })
                .on_open_change(move |open, _, cx| {
                    let _ = sort_open_owner.update(cx, |this, cx| {
                        this.sort_open = *open;
                        cx.notify();
                    });
                })
            ).into_any_element()));
        }
        if layout.shows(ToolbarItem::Info) {
            tool_items.push((ToolbarItem::Info, (wrap_toggle(
                "tb-info",
                panel_visible,
                toolbar_state(
                    tool("info", Glyph::Info, "Info panel (Ctrl+I)")
                        .w(px(30.))
                        .h(crate::tokens::button_height())
                        .rounded(px(6.)),
                    panel_visible,
                    p,
                    cx,
                )
                .toggled(panel_visible)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_info_panel(window, cx);
                }))
                .into_any_element(),
            )
            ).into_any_element()));
        }
        if layout.shows(ToolbarItem::Settings) {
            tool_items.push((ToolbarItem::Settings, (
                toolbar_state(
                    tool("settings", Glyph::Settings, "Settings (Ctrl+,)")
                        .w(px(30.))
                        .h(crate::tokens::button_height())
                        .rounded(px(6.)),
                    self.settings,
                    p,
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
            ).into_any_element()));
        }
        let mut tools = toolbar_group(p).px(px(4.)).gap(px(6.));
        for item in layout.tool_group() {
            if let Some(index) = tool_items.iter().position(|(i, _)| *i == item) {
                tools = tools.child(tool_items.swap_remove(index).1);
            }
        }
        let tools = tools.child(self.daily_controls(p, cx));
        div()
            .h(px(52.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(16.))
            .pr(px(12.))
            .gap(px(8.))
            .bg(p.chrome)
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .w(px(160.))
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(div().occlude().child(sidebar))
                    .when(layout.shows(ToolbarItem::Navigation), |d| d.child(nav)),
            )
            .child(
                div().flex_1().min_w_0().flex().justify_center().child({
                    let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
                    let capsule = div()
                        .relative()
                        .occlude()
                        .w_full()
                        .max_w(px(560.))
                        .min_w(px(180.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .px_2()
                        .rounded(px(12.));
                    let capsule = if p.glass.on {
                        // Glass; typing brightens its rim a little, in the
                        // text's colour rather than the accent (quieter).
                        crate::liquid::raised(capsule, &p.glass)
                            .when(focused, |c| c.border_color(p.muted.opacity(0.55)))
                    } else {
                        capsule
                            .bg(linear_gradient(
                                180.,
                                linear_color_stop(p.hover, 0.),
                                linear_color_stop(p.hover.opacity(0.65), 1.),
                            ))
                            .border_1()
                            .border_color(if focused { p.muted.opacity(0.55) } else { p.line })
                    };
                    capsule
                        .child(search)
                        .child(self.search_suggestions(window, cx))
                }),
            )
            .when(layout.shows(ToolbarItem::Views), |d| {
                d.child(toolbar_separator(p)).child(switcher)
            })
            .child(toolbar_separator(p))
            .child(tools)
            .child(toolbar_separator(p))
            .child(window_controls(p, window))
            .into_any_element()
    }
    fn grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let available = self.results_viewport_width(window, cx);
        let source = super::panes::GridSource {
            table: self.table.clone(),
            scroll: self.grid_scroll.clone(),
            view: self.view,
            visible: self.visible.clone(),
            width: available,
            active: true,
            pane: self.pane_identity,
        };
        self.grid_view(source, window, cx)
    }
    /// Icons/Gallery for any pane. Inactive panes pass their own table, scroll
    /// handle and thumbnail set; a press in them focuses that pane first.
    pub(super) fn grid_view(
        &mut self,
        source: super::panes::GridSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let super::panes::GridSource {
            table: source_table,
            scroll: grid_scroll,
            view,
            visible,
            width: available,
            active,
            pane,
        } = source;
        let options = if view == View::Gallery {
            crate::icon_view::IconView::default()
        } else {
            self.icon_view_for(pane)
        };
        let photos = view == View::Photos;
        let months = photos.then(|| {
            let rows = source_table.read(cx).delegate().rows.clone();
            let key = Arc::as_ptr(&rows) as usize;
            match &self.photo_months {
                Some((k, months)) if *k == key => months.clone(),
                _ => {
                    let months = Arc::new(crate::photo_months::months(
                        &rows,
                        |r| r.file.mtime,
                        |r| crate::icons::kind(&r.file.path, false) == crate::icons::Kind::Video,
                    ));
                    self.photo_months = Some((key, months.clone()));
                    months
                }
            }
        });
        // The month rail takes its width from the grid.
        let available = if months.as_ref().is_some_and(|m| m.len() > 1) {
            available - PHOTO_RAIL
        } else {
            available
        };
        let columns = if view == View::Gallery {
            ((available / 140.).floor() as usize).max(3)
        } else if photos {
            (((available - 24.) / (PHOTO_TILE + PHOTO_GAP)).floor() as usize).max(1)
        } else {
            options.columns(available)
        };
        // A size change animates each icon from the old size to the new one.
        let resize = self
            .icon_resize
            .filter(|(id, ..)| *id == pane.0 && self.motion_enabled && view == View::Icons)
            .map(|(_, from, generation)| (from as f32, generation));
        if active {
            self.grid_columns = columns;
        }
        let total_rows = source_table.read(cx).delegate().rows.len();
        // Photos: each month starts a line of its own.
        let lines = months.as_ref().map(|months| {
            let key = (Arc::as_ptr(months) as usize, columns, total_rows);
            match &self.photo_lines {
                Some((k, lines)) if *k == key => lines.clone(),
                _ => {
                    let lines = Arc::new(crate::photo_months::Lines::new(months, total_rows, columns));
                    self.photo_lines = Some((key, lines.clone()));
                    lines
                }
            }
        });
        let count = match (&lines, &months) {
            // Room after the last month for its first line to reach the top.
            (Some(lines), Some(months)) => {
                let row = f32::from(grid_row_height(view, options)).max(1.);
                let shown = f32::from(grid_scroll.0.borrow().base_handle.bounds().size.height);
                let shown = if shown > 0. { shown } else { f32::from(window.viewport_size().height) - 116. };
                let last = months.last().map_or(0, |m| lines.line_of(m.first));
                lines.len().max(last + (shown / row).ceil() as usize)
            }
            _ => total_rows.div_ceil(columns),
        };
        let this = cx.entity().downgrade();
        let gallery = view == View::Gallery;
        let list_table = source_table.clone();
        let list_scroll = grid_scroll.clone();
        let visible_height = if gallery {
            155.
        } else {
            f32::from(window.viewport_size().height) - 82.
        };
        let list_lines = lines.clone();
        let list = uniform_list("icon-grid", count, move |range, _window, cx| {
            let lines = list_lines.clone();
            let source_table = list_table.clone();
            let grid_scroll = list_scroll.clone();
            let visible = visible.clone();
            this.update(cx, |this, cx| {
                let p = crate::appearance::palette(&this.preferences, cx);
                let table = source_table.read(cx);
                let total = table.delegate().rows.len();
                // A line's rows (none for the room after the last month).
                let span = |line: usize| match &lines {
                    Some(lines) => lines.rows(line),
                    None => (line * columns).min(total)..((line + 1) * columns).min(total),
                };
                let last_of = |start: usize, end: usize| span(end.max(start + 1) - 1).end;
                let start = span(range.start).start;
                let end = last_of(range.start, range.end).max(start);
                let rows = table.delegate().rows[start..end].to_vec();
                let _selected = table.selected_row();
                // UniformList can render visible rows in separate batches.
                // Request the whole viewport on each batch, so a later batch
                // cannot cancel the thumbnails requested by an earlier one.
                let top = scroll_top(&grid_scroll, grid_row_height(view, options));
                let lines = (visible_height / f32::from(grid_row_height(view, options))).ceil() as usize + 2;
                let wanted_start = span(top.min(range.start)).start;
                let wanted_end = last_of(top.min(range.start), (top + lines).max(range.end)).max(wanted_start);
                let keys = table.delegate().rows[wanted_start..wanted_end]
                    .iter()
                    .filter(|r| needs_shell(r) && (photos || options.thumbnails) && thumbnail_allowed(r, &this.preferences) && r.file.kind & 3 != seek_engine::walk::KIND_DIR)
                    .map(|r| media::Key::new(r, if photos { PHOTO_EDGE } else if !gallery && options.size > 128 { media::PREVIEW_EDGE } else { 128 }, false))
                    .collect();
                *visible.lock().unwrap() = keys;
                request_media(&this.media, &visible, &this.extra, &this.cache);
                let unit_height = grid_row_height(view, options);
                range
                    .map(|line| {
                        let mut line_view = div()
                            .h(unit_height)
                            .w_full()
                            .flex()
                            .px_3()
                            .when(photos, |d| {
                                // The block of tiles sits centred; every line starts at its left edge.
                                let block = columns as f32 * (PHOTO_TILE + PHOTO_GAP) - PHOTO_GAP;
                                d.pb(px(PHOTO_GAP))
                                    .gap(px(PHOTO_GAP))
                                    .pl(px(((available - block) / 2.).max(12.)))
                            })
                            .when(!gallery && !photos, |d| d.pb(px(options.spacing as f32)))
                            .when(!photos, |d| d.gap(px(if gallery { 8. } else { options.spacing as f32 })));
                        let here = span(line);
                        for (i, row) in rows
                            .iter()
                            .enumerate()
                            .take(here.end.saturating_sub(start).min(rows.len()))
                            .skip(here.start.saturating_sub(start))
                        {
                            let i = i + start;
                            let drag_paths=if table.delegate().selected_many.contains(&row.file.path){table.delegate().drag_paths.clone()}else{Arc::new(vec![row.file.path.clone()])};
                            let drag=super::daily::FilesDrag{label:if drag_paths.len()>1{format!("{} items",drag_paths.len())}else{row.name.clone()},paths:drag_paths};
                            let context_owner=cx.entity().downgrade();
                            let context_path=row.file.path.clone();
                            let context_folder=row.file.kind & 3 == seek_engine::walk::KIND_DIR;
                            let drop_path=row.file.path.clone();
                            let feedback_path=row.file.path.clone();
                            let chosen = table.delegate().selected_many.contains(&row.file.path);
                            let size = if gallery { 72. } else { options.size as f32 };
                            let right = !gallery && options.labels == crate::icon_view::Labels::Right;
                            let thumbnails = (gallery || options.thumbnails) && thumbnail_allowed(row, &this.preferences);
                            let icon = if photos {
                                photo_image(row, &this.atlas, &this.cache, thumbnail_allowed(row, &this.preferences), this.preferences.photos_crop)
                            } else {
                                file_image(row, size, &this.atlas, &this.cache, thumbnails)
                            };
                            let icon = match resize {
                                Some((from, generation)) if !gallery => div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .size(px(size))
                                    .child(icon)
                                    .with_animation(
                                        ("icon-resize", generation as usize * 100_000 + i),
                                        crate::motion::state(),
                                        move |d, t| {
                                            let now = from + (size - from) * t;
                                            d.size(px(now))
                                        },
                                    )
                                    .into_any_element(),
                                _ => icon,
                            };
                            let mut details = div()
                                .flex()
                                .flex_col()
                                .when(!right, |d| d.items_center())
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .text_color(p.muted);
                            if gallery || options.show_size {
                                details = details.child(
                                    div().flex().items_center().gap_1().children(cloud_badge(row, p)).child(row.size.clone()),
                                );
                            }
                            if !gallery && options.show_kind {
                                details = details.child(div().truncate().child(row.kind.clone()));
                            }
                            if !gallery && options.show_modified {
                                details = details.child(div().truncate().child(row.modified.to_string()));
                            }
                            let label = div()
                                .w_full()
                                .when(!right, |d| d.text_center().px_1())
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(p.text)
                                .truncate()
                                .child(row.name.clone());
                            let text = div()
                                .min_w_0()
                                .when(right, |d| d.flex_1())
                                .when(!right, |d| d.w_full())
                                .flex()
                                .flex_col()
                                .when(!right, |d| d.items_center())
                                .child(label)
                                .child(details);
                            line_view = line_view.child(
                                div()
                                    .id(("grid-item", i))
                                    .role(Role::Button).aria_label(row.name.clone())
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .when(!right, |d| d.flex_col().justify_center())
                                    .items_center()
                                    .gap(px(if right { 10. } else { 4. }))
                                    .p_2()
                                    .rounded(crate::tokens::RADIUS_CARD)
                                    .cursor_pointer()
                                    // One pane of glass for the whole tile.
                                    .when(chosen, |d| crate::liquid::chosen(d, p))
                                    .when(!chosen, |d| d.hover(move |s| s.bg(p.hover)))
                                    .when(photos, |d| d
                                        .flex_none()
                                        .size(px(PHOTO_TILE))
                                        .p_0()
                                        .overflow_hidden()
                                        .rounded(px(6.))
                                        .bg(p.text.opacity(0.04))
                                        .when(chosen, |d| d.border_2().border_color(p.accent))
                                        .tooltip({
                                            let tip = format!("{}\n{}", row.name, row.modified);
                                            move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                                        }))
                                    .child(icon)
                                    .when(!photos, |d| d.child(text))
                                    .when(photos && crate::icons::kind(&row.file.path, false) == crate::icons::Kind::Video, |d| d
                                        .relative()
                                        // A video: a small play mark in a dark disc, quiet
                                        // over any picture (the triangle sits a pixel right
                                        // of centre, where it looks centred).
                                        .child(div().absolute().right(px(7.)).bottom(px(7.)).size(px(22.)).rounded_full()
                                            .bg(gpui::black().opacity(0.5)).border_1().border_color(gpui::white().opacity(0.18))
                                            .flex().items_center().justify_center().pl(px(1.))
                                            .child(Icon::new(Glyph::Play).size(px(10.)).text_color(gpui::white()))))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(
                                            move |this, event: &MouseDownEvent, window, cx| {
                                                this.select_modified(i,event.modifiers.shift,event.modifiers.control, window, cx);
                                                if event.click_count >= 2 {
                                                    this.open_selected(false, window, cx);
                                                }
                                            },
                                        ),
                                    )
                                    .on_mouse_up(MouseButton::Left, cx.listener(move |this, _: &MouseUpEvent, _, cx| this.release_selection(i, cx)))
                                    .on_drag(drag,|drag,offset,_,cx| super::drag_preview::near_cursor(drag.clone(), offset, cx))
                                    .when(row.file.kind&3==seek_engine::walk::KIND_DIR,|tile|tile.drag_over::<super::daily::FilesDrag>(move|style,drag,_,_|if super::daily::drop_allowed(&drag.paths,&feedback_path){style.bg(p.accent.opacity(0.22))}else{style}).on_drop(cx.listener({let drop_path=drop_path.clone();move|this,drag:&super::daily::FilesDrag,window,cx|this.drop_files(drag,drop_path.clone(),window,cx)})).drag_over::<ExternalPaths>(move|style,_,_,_|style.bg(p.accent.opacity(0.22))).on_drop(cx.listener(move|this,paths:&ExternalPaths,window,cx|this.drop_external(paths,Some(drop_path.clone()),window,cx))))
                                    .context_menu(move|menu,window,cx|if super::daily::windows_menu_instead(&context_owner,&context_path,window,cx){menu.handled()}else{super::daily::actions_menu(super::daily::menu_style(menu,window),context_owner.clone(),Some(context_path.clone()),context_folder,window,cx)}),
                            );
                        }
                        let used = here.len();
                        if !photos {
                            for _ in used..columns {
                                line_view = line_view.child(div().flex_1());
                            }
                        }
                        line_view.into_any_element()
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
        })
        .key_context("SeekFiles")
        .track_scroll(&grid_scroll)
        .track_focus(&source_table.read(cx).focus_handle(cx))
        .size_full()
        // Tiles reach to their edges: start them a gap below the tab bar.
        .when(photos || view == View::Icons, |list| list.pt(px(8.)));
        // Items open their own menu first; the rest of the grid is empty space.
        let background = self.background_state(source_table.read(cx).delegate().sort, cx);
        let background_owner = cx.entity().downgrade();
        let list = div()
            .id("grid-background")
            .size_full()
            .context_menu(move |menu, window, cx| {
                super::daily::background_menu(
                    super::daily::menu_style(menu, window),
                    background_owner.clone(),
                    background.clone(),
                    window,
                    cx,
                )
            })
            .child(list);
        let selected = if active {
            self.selected(cx)
        } else {
            let table = source_table.read(cx);
            table
                .selected_row()
                .and_then(|row| table.delegate().rows.get(row).cloned())
        };
        if gallery && selected.is_some() && self.preferences.gallery_preview {
            let p = crate::appearance::palette(&self.preferences, cx);
            let preview = if let Some(row) = selected {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(file_image(&row, 290., &self.atlas, &self.cache, true))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(row.name.clone()))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.muted)
                    .child("Select a file to preview")
                    .into_any_element()
            };
            let hide = div()
                .id("gallery-hide-preview")
                .role(Role::Button)
                .aria_label("Hide preview")
                .absolute()
                .top(px(10.))
                .right(px(10.))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(crate::tokens::RADIUS_CONTROL)
                .cursor_pointer()
                .text_color(p.muted)
                .hover(move |s| s.bg(p.hover).text_color(p.text))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new("Hide preview")
                        .build(window, cx)
                })
                .child(Icon::new(gpui_component_assets::IconName::Close).size(px(14.)))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.preferences.gallery_preview = false;
                    this.save_preferences(window, cx);
                }));
            div()
                .flex()
                .flex_col()
                .size_full()
                .child(div().relative().flex_1().min_h_0().overflow_hidden().child(preview).child(hide))
                .child(
                    div()
                        .h(px(155.))
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(p.line)
                        .child(list),
                )
                .into_any_element()
        } else if gallery && selected.is_some() {
            // The preview is hidden: the grid takes the space, with a button
            // to bring the preview back.
            let p = crate::appearance::palette(&self.preferences, cx);
            div()
                .relative()
                .size_full()
                .child(list)
                .child(
                    div()
                        .id("gallery-show-preview")
                        .role(Role::Button)
                        .aria_label("Show preview")
                        .absolute()
                        .bottom(px(12.))
                        .right(px(12.))
                        .h(crate::tokens::button_height())
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded_full()
                        .border_1()
                        .border_color(crate::appearance::float_edge(p))
                        .bg(crate::appearance::modal_surface(p))
                        .shadow(crate::liquid::float_shadow(p))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .hover(move |s| s.text_color(p.text))
                        .child(Icon::new(gpui_component_assets::IconName::Eye).size(px(13.)))
                        .child("Show preview")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.preferences.gallery_preview = true;
                            this.save_preferences(window, cx);
                        })),
                )
                .into_any_element()
        } else if let Some(months) = months {
            let top_line = super::scroll_top(&grid_scroll, grid_row_height(view, options));
            let top = lines.as_ref().map_or(top_line * columns, |lines| lines.rows(top_line).start);
            let block = columns as f32 * (PHOTO_TILE + PHOTO_GAP) - PHOTO_GAP;
            let left = ((available - block) / 2.).max(12.);
            self.photo_frame(list, &months, top, left, grid_scroll.clone(), pane.0 as usize, source_table.clone(), cx)
        } else {
            list.into_any_element()
        }
    }
    /// Photos with nothing to show: why, and the way on (all dates when a
    /// period hides everything, else the folder's files).
    fn photos_empty(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> AnyElement {
        let period = self.table.read(cx).delegate().photo_period;
        let (title, detail, action): (String, &str, &str) = match period {
            Some(period) => (
                format!("No photos or videos from {}", crate::photo_months::period_title(period)),
                "Pick another date, or show every date.",
                "Show all dates",
            ),
            None => (
                "No photos or videos here".into(),
                "Pictures and videos in this folder appear here, newest first, by month.",
                "Show all files",
            ),
        };
        div()
            .id("photos-empty")
            .key_context("SeekFiles")
            .track_focus(&self.table.read(cx).focus_handle(cx))
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .role(Role::Group)
            .aria_label(title.clone())
            .child(
                div()
                    .size(px(56.))
                    .rounded_full()
                    .bg(p.text.opacity(0.05))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(Glyph::Image).size(px(24.)).text_color(p.muted)),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_size(crate::tokens::TEXT_TITLE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(title),
            )
            .child(div().text_size(crate::tokens::TEXT_SMALL).text_color(p.muted).child(detail))
            .child(
                super::settings_view::control("photos-empty-action", action, p, cx)
                    .mt(px(6.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if period.is_some() {
                            this.table.update(cx, |table, cx| {
                                let data = table.delegate_mut();
                                data.photo_period = None;
                                data.sorted();
                                table.refresh(cx);
                            });
                        } else {
                            this.set_view(View::List, cx);
                        }
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
    /// Two-finger swipes over the files go back and forward: every scroll
    /// over them is seen (before lists take it), and an arrow at the edge
    /// follows the swipe, filling when it goes.
    fn swipe_layer(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> (AnyElement, AnyElement) {
        let owner = cx.entity().downgrade();
        let watch = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let owner = owner.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !bounds.contains(&event.position) {
                        return;
                    }
                    let _ = owner.update(cx, |this, cx| this.swiped(event, window, cx));
                });
            },
        )
        .absolute()
        .size_full();
        // The arrow: a disc that slides in from the edge the fingers move
        // away from, following them; it fills with the accent once armed.
        let accent = p.accent;
        let rest = { use gpui_component::ActiveTheme as _; cx.theme().popover };
        let disc = move |progress: f32, armed: bool| {
            let back = progress > 0.;
            let amount = progress.abs();
            let inset = px(-44. + 60. * amount.min(1.) + 14. * (amount - 1.).max(0.));
            div()
                .absolute()
                .top(relative(0.5))
                .mt(px(-20.))
                .when(back, |d| d.left(inset))
                .when(!back, |d| d.right(inset))
                .size(px(40.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(p.line)
                .shadow_md()
                .bg(if armed { accent } else { rest })
                .opacity((amount * 1.6).min(1.))
                .child(
                    Icon::new(if back { Glyph::ArrowLeft } else { Glyph::ArrowRight })
                        .size(px(18.))
                        .text_color(if armed { p.selected_text } else { p.text }),
                )
        };
        let progress = self.swipe.progress();
        let mark = if progress.abs() > 0.01 {
            Some(disc(progress, progress.abs() >= 1.).into_any_element())
        } else if let Some(left) = self.swipe.leaving(Instant::now()).filter(|_| self.motion_enabled) {
            // After the fingers lift it slides back out from where it was.
            let from = if left.from.abs() > 0.01 {
                left.from
            } else {
                match left.went {
                    Some(crate::swipe::Go::Back) => 1.,
                    Some(crate::swipe::Go::Forward) => -1.,
                    None => 0.,
                }
            };
            (from != 0.).then(|| {
                let armed = left.went.is_some();
                div()
                    .absolute()
                    .inset_0()
                    .child(disc(from, armed))
                    .with_animation(
                        ("swipe-leave", left.id as usize),
                        Animation::new(crate::swipe::LEAVE).with_easing(crate::motion::ease_out),
                        move |_, t| div().absolute().inset_0().child(disc(from * (1. - t), armed)),
                    )
                    .into_any_element()
            })
        } else {
            None
        };
        (
            watch.into_any_element(),
            div().absolute().inset_0().children(mark).into_any_element(),
        )
    }
    fn swiped(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Shift turns a mouse wheel sideways; Columns and overlays scroll
        // sideways themselves.
        if event.modifiers.shift
            || self.view == View::Columns
            || self.settings
            || self.edit.is_some()
            || self.permanent_delete.is_some()
        {
            return;
        }
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        crate::swipe::log(event, dx, dy);
        let now = Instant::now();
        let touchpad = matches!(event.delta, ScrollDelta::Pixels(_));
        let went = if touchpad {
            // A precision touchpad says when the fingers lift: movement
            // after that is inertia, and the lift decides.
            match event.touch_phase {
                TouchPhase::Started => {
                    self.swipe.start();
                    self.swipe.scroll(dx, dy, now);
                    None
                }
                TouchPhase::Ended | TouchPhase::Cancelled => self.swipe.release(now),
                _ if gpui_platform_windows::touchpad_held() => {
                    self.swipe.scroll(dx, dy, now);
                    None
                }
                _ => self.swipe.release(now),
            }
        } else {
            if dx == 0. && dy == 0. {
                return;
            }
            self.swipe.scroll(dx, dy, now);
            // A wheel has no lift: a pause stands for it.
            self.swipe_fade = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(crate::swipe::PAUSE).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if let Some(go) = this.swipe.release(Instant::now()) {
                        this.history(if go == crate::swipe::Go::Back { -1 } else { 1 }, window, cx);
                    }
                    cx.notify();
                });
            });
            None
        };
        if let Some(go) = went {
            self.history(if go == crate::swipe::Go::Back { -1 } else { 1 }, window, cx);
        }
        cx.notify();
    }
    /// Photos view around its grid: the month at the top of the view above
    /// it, and a rail beside it that jumps to any month or year.
    #[allow(clippy::too_many_arguments)]
    fn photo_frame(
        &self,
        list: impl IntoElement,
        months: &[crate::photo_months::Month],
        top: usize,
        left: f32,
        scroll: UniformListScrollHandle,
        pane: usize,
        table: Entity<TableState<Rows>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = crate::appearance::palette(&self.preferences, cx);
        let Some(mut current) = crate::photo_months::at(months, top).copied() else {
            return div().size_full().child(list).into_any_element();
        };
        // A month near the end can't scroll to the top: with the list at its
        // end, the month picked in the rail stays the one marked.
        let at_end = {
            let state = scroll.0.borrow();
            let handle = &state.base_handle;
            handle.max_offset().y > px(0.) && handle.offset().y <= -handle.max_offset().y + px(2.)
        };
        match self.photo_rail_choice.get() {
            Some(first) if at_end && first >= current.first => {
                if let Some(month) = months.iter().find(|m| m.first == first) {
                    current = *month;
                }
            }
            // Left the end, or the month reached the top by itself.
            Some(first) if !at_end && (self.photo_rail_choice_left.get() || first == current.first) => {
                self.photo_rail_choice.set(None)
            }
            _ => {}
        }
        // (cleared once the list has left the end after reaching it)
        self.photo_rail_choice_left.set(at_end);
        let header = div()
            .h(px(34.))
            .flex_shrink_0()
            .pl(px(left))
            .pr(px(18.))
            .pt(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(crate::tokens::TEXT_TITLE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(current.title()),
            )
            .child(
                div()
                    .text_size(crate::tokens::TEXT_SMALL)
                    .text_color(p.muted)
                    .child(current.counts()),
            );
        // Filter by year or month: the grid shows only that period.
        let period = table.read(cx).delegate().photo_period;
        let menu_table = table.clone();
        let menu_scroll = scroll.clone();
        let filter_label: SharedString = period
            .map_or("All dates".into(), |period| crate::photo_months::period_title(period).into());
        let filter = Button::new(("photo-period", pane))
            .ghost()
            .h(px(26.))
            .px(px(10.))
            .rounded(crate::tokens::RADIUS_CONTROL)
            .border_1()
            .border_color(if period.is_some() { p.accent.opacity(0.5) } else { p.line })
            .when(period.is_some(), |b| crate::liquid::lit(b.bg(p.accent.opacity(0.14)), p))
            .accessibility_label("Show dates")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(crate::tokens::TEXT_SMALL)
                    .text_color(p.text)
                    .child(Icon::new(Glyph::Calendar).size(px(12.)).text_color(p.muted))
                    .child(filter_label)
                    .child(Icon::new(Glyph::ChevronDown).size(px(10.)).text_color(p.muted)),
            )
            .dropdown_menu(move |menu, window, cx| {
                photo_period_menu(
                    super::daily::menu_style(menu, window),
                    menu_table.clone(),
                    menu_scroll.clone(),
                    window,
                    cx,
                )
            });
        let header = header.child(div().flex_1()).child(filter);
        // The timeline: every month with photos is one equal slot, newest at
        // the top. A tick per month, a longer one where a year starts, the
        // year beside it; the month in view carries the accent marker. The
        // pointer picks the slot under it, so hover, click and drag all land
        // on the month drawn there; a card names the month being pointed at.
        const SLOT_MAX: f32 = 22.;
        let n = months.len();
        let here = months.iter().position(|m| m.first == current.first).unwrap_or(0);
        let hover = self.photo_scrub_hover.get().filter(|&i| i < n);
        let bounds = self.photo_scrub_bounds.clone();
        let slot = {
            let h = f32::from(bounds.get().size.height);
            if h > 0. { h / n as f32 } else { SLOT_MAX }
        };
        let pick = move |y: Pixels, b: Bounds<Pixels>| -> usize {
            let h = f32::from(b.size.height).max(1.);
            let f = f32::from(y - b.origin.y) / h;
            ((f * n as f32).floor().max(0.) as usize).min(n - 1)
        };
        let jump_to = move |this: &mut Self, i: usize, scroll: &UniformListScrollHandle| {
            let Some(month) = months_first(this, i) else { return };
            this.photo_rail_choice.set(Some(month));
            this.photo_rail_choice_left.set(false);
            scroll.scroll_to_item(this.grid_line(month), ScrollStrategy::Top);
        };
        // (the months' first rows, for the listeners, which outlive `months`)
        let firsts: std::rc::Rc<[usize]> = months.iter().map(|m| m.first).collect();
        self.photo_scrub_firsts.replace(firsts);
        fn months_first(this: &Seek, i: usize) -> Option<usize> {
            this.photo_scrub_firsts.borrow().get(i).copied()
        }
        let mut column = div()
            .id(("photo-scrub", pane))
            .role(Role::Slider)
            .aria_label("Timeline")
            .relative()
            .w_full()
            .h_full()
            .max_h(px(n as f32 * SLOT_MAX))
            .flex()
            .flex_col()
            .cursor_pointer()
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            );
        let mut labelled: Option<usize> = None;
        for (i, month) in months.iter().enumerate() {
            let starts_year = i == 0 || months[i - 1].year != month.year;
            // A year's name where there is room for it under the last one.
            let label = starts_year && labelled.is_none_or(|l| (i - l) as f32 * slot >= 15.);
            if label {
                labelled = Some(i);
            }
            let pointed = hover == Some(i);
            let in_year = month.year == current.year;
            column = column.child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_end()
                    .when(label, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .text_size(px(11.))
                                .line_height(px(13.))
                                .when(in_year, |d| d.font_weight(FontWeight::SEMIBOLD))
                                .text_color(if in_year { p.text } else { p.muted })
                                .child(month.year.to_string()),
                        )
                    })
                    .child(
                        div()
                            .h(px(2.))
                            .w(px(if pointed { 16. } else if starts_year { 11. } else { 6. }))
                            .rounded_full()
                            .bg(if pointed { p.text } else { p.muted.opacity(if starts_year { 0.9 } else { 0.55 }) }),
                    ),
            );
        }
        // The marker of the month in view, slid from where it last rested.
        let to = (here as f32 + 0.5) / n as f32;
        let (last, mut from, mut generation) = self.photo_rail_pill.get();
        if last >= 0. && (last - to).abs() > 0.0001 {
            from = last;
            generation = generation.wrapping_add(1);
        } else if last < 0. {
            from = to;
        }
        self.photo_rail_pill.set((to, from, generation));
        let marker = div()
            .absolute()
            .right_0()
            .mt(px(-1.5))
            .w(px(18.))
            .h(px(3.))
            .rounded_full()
            .bg(p.accent);
        let marker: AnyElement = if self.motion_enabled && (from - to).abs() > 0.0001 {
            marker
                .with_animation(
                    ("photo-scrub-marker", pane * 1_000_000 + generation),
                    crate::motion::reversible(),
                    move |d, t| d.top(relative(from + (to - from) * t)),
                )
                .into_any_element()
        } else {
            marker.top(relative(to)).into_any_element()
        };
        column = column.child(marker);
        if let Some(i) = hover {
            let month = months[i];
            column = column.child(
                div()
                    .absolute()
                    .right(relative(1.))
                    .top(relative((i as f32 + 0.5) / n as f32))
                    .mt(px(-22.))
                    .mr(px(8.))
                    .h(px(44.))
                    .px(px(12.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .rounded(crate::tokens::RADIUS_CONTROL)
                    .border_1()
                    .border_color(p.line)
                    // (opaque, like menus: it sits over the photos)
                    .bg({
                        use gpui_component::ActiveTheme as _;
                        cx.theme().popover
                    })
                    .shadow_md()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .line_height(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(month.title()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(15.))
                            .text_color(p.muted)
                            .child(month.counts()),
                    ),
            );
        }
        let move_scroll = scroll.clone();
        let down_scroll = scroll.clone();
        let move_bounds = self.photo_scrub_bounds.clone();
        let down_bounds = self.photo_scrub_bounds.clone();
        let column = column
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let b = move_bounds.get();
                if !b.contains(&event.position) {
                    return;
                }
                let i = pick(event.position.y, b);
                let mut changed = this.photo_scrub_hover.replace(Some(i)) != Some(i);
                // Dragging scrubs through the months.
                if event.pressed_button == Some(MouseButton::Left) && changed {
                    jump_to(this, i, &move_scroll);
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let i = pick(event.position.y, down_bounds.get());
                    this.photo_scrub_hover.set(Some(i));
                    jump_to(this, i, &down_scroll);
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.photo_scrub_hover.take().is_some() {
                    cx.notify();
                }
            }));
        let rail = div()
            .w(px(PHOTO_RAIL))
            .flex_shrink_0()
            .h_full()
            .pt(px(6.))
            .pb(px(14.))
            .pl(px(10.))
            .pr(px(14.))
            .child(column);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().h_full().child(list))
                    .when(months.len() > 1, |d| d.child(rail)),
            )
            .into_any_element()
    }
    pub(super) fn document_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let Some(mut key) = self.document_key.clone() else {
            return;
        };
        key.page = page;
        if let Some(Ok(old)) = self.document.take()
            && let Some(image) = old.image
        {
            self.document_images_to_drop.push(image);
        }
        self.document_key = Some(key.clone());
        self.documents.request(Some(key.clone()));
        self.watch_preview(Some(key), cx);
        cx.notify();
    }
    pub(super) fn all_page(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.all_offset = offset;
        self.message = Some("Loading all locations...".into());
        self.table.update(cx, |table, cx| {
            table.clear_selection(cx);
            table.scroll_to_row(0, cx);
            let data = table.delegate_mut();
            data.selected_many.clear();
            data.selection = None;
            data.rows = Arc::new(vec![]);
            data.base_rows = Arc::new(vec![]);
            data.empty_message = "Loading all locations...".into();
            table.refresh(cx);
        });
        self.refresh_preview(cx);
        self.submit(cx);
        cx.notify();
    }
    /// A Word document's layout, read by the Markdown reader: the same type,
    /// headings, lists and tables as a .md file, in a page-width column, and
    /// the reader's virtual list, so only what is on screen is laid out.
    fn word_layout_view(&self, markdown: String, p: crate::appearance::Palette, window: &Window) -> AnyElement {
        use std::hash::{Hash, Hasher};
        let mut id = std::collections::hash_map::DefaultHasher::new();
        if let Some(key) = &self.document_key {
            key.file.path.hash(&mut id);
            key.file.size.hash(&mut id);
        }
        markdown.len().hash(&mut id);
        let id = id.finish() as usize;
        let enlarged = self.preview_enlarged;
        let syntax = crate::appearance::SyntaxPalette::from_palette(p);
        let reader = gpui_base::TextView::markdown(
            (if enlarged { "word-layout-enlarged" } else { "word-layout" }, id),
            markdown,
        )
        .selectable(true)
        .scrollable(true)
        .size_full()
        .code_block_highlighter(move |block| {
            crate::code_highlight::highlight_text("text", &block.code(), &syntax)
        });
        if enlarged {
            let height = (f32::from(window.viewport_size().height) - 120.).max(200.);
            div()
                .id("word-reader")
                .w_full()
                .h(px(height))
                .flex()
                .flex_col()
                .items_center()
                .pt_6()
                .px_6()
                .child(
                    div()
                        .w_full()
                        .max_w(px(860.))
                        .flex_1()
                        .min_h_0()
                        .text_size(px(16.))
                        .line_height(px(27.))
                        .text_color(p.text)
                        .child(reader),
                )
                .into_any_element()
        } else {
            div()
                .id("word-layout-preview")
                .w_full()
                .h(px(420.))
                .flex_shrink_0()
                .overflow_hidden()
                .text_size(px(13.))
                .line_height(px(21.))
                .text_color(p.text)
                .child(reader)
                .into_any_element()
        }
    }
    pub(super) fn document_view(
        &self,
        p: crate::appearance::Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview = match &self.document {
            Some(Ok(preview)) => preview,
            state => {
                let (label, detail) = match state {
                    Some(Err(e)) => ("Can't preview this file", e.to_string()),
                    _ => (
                        "Loading preview...",
                        "Selected document only; files up to 32 MiB.".into(),
                    ),
                };
                return self.document_loading(label, detail, state.is_some(), p, window, cx);
            }
        };
        if let Some(markdown) = &preview.info.doc {
            return self.word_layout_view(markdown.clone(), p, window);
        }
        if self.preview_enlarged
            && let Some(text) = &preview.info.text
        {
            return div()
                .id("word-reader")
                .w_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap_5()
                .px_6()
                .py_6()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child("Document reader"),
                )
                .child(
                    div()
                        .id("word-reader-text")
                        .role(Role::Group)
                        .aria_label(text.clone())
                        .w_full()
                        .text_size(px(16.))
                        .line_height(px(28.))
                        .child(if text.is_empty() {
                            "No readable text in this document.".to_owned()
                        } else {
                            text.clone()
                        }),
                )
                .child(div().text_size(px(11.)).text_color(p.muted).child(
                    "Beginning of document - up to 100 lines / 12,000 characters. Text only.",
                ))
                .into_any_element();
        }
        let mut view = div()
            .id("document-preview")
            .flex()
            .flex_col()
            .gap_2()
            .flex_shrink_0()
            .when(!self.preview_enlarged, |view| {
                view.children(self.document_navigation(p, cx))
            });
        if let Some(image) = &preview.image {
            let height = if self.preview_enlarged {
                (f32::from(window.viewport_size().height) - 180.).max(100.)
            } else {
                270.
            };
            let width = if self.preview_enlarged {
                (f32::from(window.viewport_size().width) - 100.).max(100.)
            } else {
                248.
            };
            view = view.child(
                div()
                    .h(px(height))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(
                        img(image.clone())
                            .w(px(width))
                            .h(px(height))
                            .object_fit(ObjectFit::Contain),
                    ),
            );
        }
        if let Some(text) = &preview.info.text {
            view = view
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child("Beginning of document · text only"),
                )
                .child(
                    div()
                        .id("word-text-preview")
                        .role(Role::Group)
                        .aria_label(text.clone())
                        .max_h(px(if self.preview_enlarged {
                            (f32::from(window.viewport_size().height) - 240.).max(100.)
                        } else {
                            320.
                        }))
                        .overflow_y_scroll()
                        .text_size(px(if self.preview_enlarged { 16. } else { 12. }))
                        .child(text.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child("Up to 100 lines / 12,000 characters."),
                );
        }
        if let Some(sheet) = &preview.info.sheet {
            let expanded = self.preview_enlarged;
            // A text table: its name says how much is shown, and its first
            // row is nearly always the column names.
            let csv = preview.info.source == "table";
            view = view.child(
                div()
                    .id("first-sheet-title")
                    .role(Role::Group)
                    .aria_label(if csv { sheet.name.clone() } else { format!("First sheet: {}", sheet.name) })
                    .text_size(px(if expanded { 16. } else { 12. }))
                    .font_weight(FontWeight::MEDIUM)
                    .child(sheet.name.clone())
                    .tooltip({
                        let detail = format!(
                            "{}{} of {} rows, {} of {} columns.",
                            if csv { "" } else { "First sheet, data only. " },
                            sheet.rows.len(),
                            sheet.total_rows,
                            sheet.rows.iter().map(Vec::len).max().unwrap_or(0),
                            sheet.total_cols
                        );
                        move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(detail.clone()).build(window, cx)
                        }
                    }),
            );
            view = view.when(expanded, |view| view.w_full().items_center().gap_3());
            let row_label_width = if expanded { 44. } else { 34. };
            let cols = sheet.rows.iter().map(Vec::len).max().unwrap_or(0);
            let widths: Vec<f32> = (0..cols)
                .map(|col| {
                    (sheet
                        .rows
                        .iter()
                        .filter_map(|r| r.get(col))
                        .map(|s| s.chars().count().min(24))
                        .max()
                        .unwrap_or(1) as f32
                        * if expanded { 8. } else { 6.5 }
                        + if expanded { 32. } else { 16. })
                    .clamp(
                        if expanded { 112. } else { 64. },
                        if expanded { 220. } else { 128. },
                    )
                })
                .collect();
            let mut table = div()
                .id("sheet-table")
                .role(Role::Table)
                .aria_label("Sheet data")
                .flex()
                .flex_col()
                .w(px(row_label_width + widths.iter().sum::<f32>()));
            let mut header = div()
                .flex()
                .bg(p.hover)
                .child(div().w(px(row_label_width)).flex_shrink_0());
            for (col, width) in widths.iter().enumerate() {
                let mut n = sheet.start_col as usize + col + 1;
                let mut letters = Vec::new();
                while n > 0 {
                    n -= 1;
                    letters.push((b'A' + (n % 26) as u8) as char);
                    n /= 26;
                }
                header = header.child(
                    div()
                        .w(px(*width))
                        .flex_shrink_0()
                        .px(px(if expanded { 16. } else { 8. }))
                        .py(px(if expanded { 10. } else { 4. }))
                        .text_size(px(if expanded { 13. } else { 11. }))
                        .line_height(px(if expanded { 20. } else { 16. }))
                        .child(letters.iter().rev().collect::<String>()),
                );
            }
            table = table.child(header);
            for (index, row) in sheet.rows.iter().enumerate() {
                let mut line = div()
                    .id(format!("sheet-row-{index}"))
                    .role(Role::Row)
                    .flex()
                    .border_b_1()
                    .border_color(p.line)
                    .text_size(px(if expanded { 13. } else { 11. }))
                    .line_height(px(if expanded { 20. } else { 16. }))
                    .when(csv && index == 0, |line| line.font_weight(FontWeight::SEMIBOLD))
                    .child(
                        div()
                            .w(px(row_label_width))
                            .flex_shrink_0()
                            .px_1()
                            .py(px(if expanded { 10. } else { 4. }))
                            .text_color(p.muted)
                            .child((sheet.start_row as usize + index + 1).to_string()),
                    );
                for (col, cell) in row.iter().enumerate() {
                    line = line.child(
                        div()
                            .id(format!("sheet-cell-{index}-{col}"))
                            .role(Role::Cell)
                            .aria_label(cell.clone())
                            .w(px(widths[col]))
                            .flex_shrink_0()
                            .px(px(if expanded { 16. } else { 8. }))
                            .py(px(if expanded { 10. } else { 4. }))
                            .truncate()
                            .child(cell.clone()),
                    );
                }
                table = table.child(line);
            }
            view = view.child(
                div()
                    .id("sheet-scroll")
                    .w(px(row_label_width + 2. + widths.iter().sum::<f32>()))
                    .max_w(relative(1.))
                    .flex_shrink_0()
                    .max_h(px(if expanded {
                        (f32::from(window.viewport_size().height) - 220.).max(160.)
                    } else {
                        280.
                    }))
                    .overflow_scroll()
                    .border_1()
                    .border_color(p.line)
                    .rounded(px(6.))
                    .child(table),
            );
            if sheet.rows.is_empty() {
                view = view.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(if csv { "This file has no rows." } else { "This sheet has no data." }),
                );
            }
        }
        if let Some(listing) = &preview.info.listing {
            view = view.w_full().child(self.zip_listing(listing, p, window));
        }
        view.into_any_element()
    }
    /// A ZIP file's top level: its folders and files with their sizes.
    fn zip_listing(
        &self,
        listing: &crate::document_preview::Listing,
        p: crate::appearance::Palette,
        window: &Window,
    ) -> Div {
        use crate::tokens::*;
        let files = |n: usize| format!("{} {}", thousands(n), if n == 1 { "file" } else { "files" });
        let expanded = self.preview_enlarged;
        let height = if expanded { 36. } else { 30. };
        let mut list = div()
            .id("zip-contents")
            .role(Role::List)
            .aria_label("Contents of this ZIP file")
            .w_full()
            .max_h(px(if expanded {
                (f32::from(window.viewport_size().height) - 260.).max(160.)
            } else {
                280.
            }))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        for (index, entry) in listing.entries.iter().enumerate() {
            let icon = img(self.atlas.get(crate::icons::kind(std::path::Path::new(&entry.name), entry.folder)))
                .size(px(18.));
            list = list.child(
                div()
                    .id(("zip-entry", index))
                    .role(Role::ListItem)
                    .h(px(height))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .when(index > 0, |row| row.border_t_1().border_color(p.line))
                    .child(div().flex_shrink_0().child(icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(if expanded { TEXT_BODY } else { TEXT_SMALL })
                            .child(entry.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(TEXT_SMALL)
                            .text_color(p.muted)
                            .child(if entry.folder {
                                files(entry.files)
                            } else {
                                super::storage_view::human(entry.bytes)
                            }),
                    ),
            );
        }
        if listing.more > 0 {
            list = list.child(
                div()
                    .h(px(height))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .text_size(TEXT_SMALL)
                    .text_color(p.muted)
                    .child(format!("and {} more", thousands(listing.more))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(TEXT_SMALL)
                    .text_color(p.muted)
                    .child(if listing.files == 0 {
                        "This ZIP file is empty.".to_string()
                    } else {
                        format!("{}, {} unpacked", files(listing.files), super::storage_view::human(listing.bytes))
                    }),
            )
            .child(list)
    }
    pub(super) fn toggle_info_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opening = !self.panel || self.info_closing;
        self.info_close_task = Task::ready(());
        self.info_from = f32::from_bits(self.info_progress.load(Ordering::Relaxed));
        self.info_motion = self.info_motion.wrapping_add(1);
        self.info_closing = !opening;
        if !self.motion_enabled {
            self.panel = opening;
            self.info_closing = false;
            self.info_progress.store(
                (if opening { 1f32 } else { 0f32 }).to_bits(),
                Ordering::Relaxed,
            );
        } else if opening {
            self.panel = true;
        } else {
            let generation = self.info_motion;
            self.info_close_task = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(crate::motion::EXIT).await;
                let _ = this.update_in(cx, |this, _, cx| {
                    if this.info_motion != generation || !this.info_closing {
                        return;
                    }
                    this.panel = false;
                    this.info_closing = false;
                    this.info_progress.store(0f32.to_bits(), Ordering::Relaxed);
                    this.refresh_preview(cx);
                    cx.notify();
                });
            });
        }
        self.refresh_preview(cx);
        cx.notify();
    }
    fn info_panel(
        &mut self,
        p: crate::appearance::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.info_width(window);
        // A selected folder's total, from the index (measured once, in the
        // background, when not already known from the folder's listing).
        let selected_folder = self
            .selected(cx)
            .filter(|row| row.file.kind & 3 == seek_engine::walk::KIND_DIR)
            .map(|row| row.file.path.clone());
        let folder_total = selected_folder.and_then(|path| self.folder_total(&path, cx));
        let mut panel = div()
            .id("info-panel")
            .track_scroll(&self.info_scroll)
            .role(Role::Region)
            .aria_label("Information panel")
            .w_full()
            .flex_1()
            .min_h_0()
            .p_4()
            .flex()
            .flex_col()
            .overflow_y_scroll();
        let multi = self.several_selected(cx);
        if multi {
            panel = panel
                .child(self.inspector_totals(p, cx))
                .child(self.inspector_multi_list(p, cx));
        } else if let Some(row) = self.selected(cx) {
            // Quick Look, the document pane and the other file actions live
            // in one icon row at the foot of the panel.
            let details = match self.cache.lock().unwrap().get(&media::Key::info(
                &row,
                self.preferences.automatic_previews || self.preview_enlarged,
            )) {
                Some(media::Value::Details(d)) => Some(d),
                _ => None,
            };
            panel = panel
                .when(
                    self.preferences.automatic_previews
                        && (self.view != View::Gallery
                            || !self.preferences.gallery_preview
                            || crate::document_preview::Key::new(&row, 0).is_some()),
                    |panel| {
                        if super::text_reader::text_file(&row) {
                            panel.child(self.compact_text_preview(&row, p, window, cx))
                        } else if crate::document_preview::Key::new(&row, 0).is_some() {
                            panel.child(self.document_view(p, window, cx))
                        } else {
                            if row.file.kind & 3 == seek_engine::walk::KIND_FILE
                                && crate::video_edit::is_video(&row.file.path)
                            {
                                // Pre-decode metadata, Frame 0, and filmstrip silently in the
                                // background for instant Quick Look without swapping out the
                                // stable shell thumbnail in the Info panel.
                                self.prewarm_video_preview(row.file.path.clone(), window, cx);
                            } else {
                                self.cancel_video_prewarm();
                            }
                            panel.child(self.info_picture(&row, p))
                        }
                    },
                )
                .child(self.info_title(&row, folder_total, p, cx))
                .when(self.content_mode && row.snippet.is_some(), |panel| {
                    let mut matches = div().flex().flex_col().gap_2().pt_3().child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Search matches"),
                    );
                    let snippet = row.snippet.as_deref().unwrap_or_default();
                    let snippet = if self.preferences.hide_env_secrets
                        && crate::env_secrets::is_env_file(&row.file.path)
                    {
                        std::borrow::Cow::Owned(crate::env_secrets::mask_snippet(snippet))
                    } else {
                        std::borrow::Cow::Borrowed(snippet)
                    };
                    for line in snippet.lines() {
                        matches = matches.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(p.muted)
                                .child(line.to_owned()),
                        );
                    }
                    panel.child(matches)
                });
            panel = panel.child(self.info_facts(&row, details.as_deref(), folder_total, p, cx));
            if let Some(d) = details {
                if let Some(text) = d.text
                    && !super::text_reader::text_file(&row)
                {
                    panel = panel
                        .child(
                            div()
                                .pt_3()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Preview"),
                        )
                        .child(
                            div()
                                .font_family(crate::tokens::FONT_MONO)
                                .text_size(px(11.))
                                .child(text),
                        );
                }
                if let Some(error) = d.error {
                    panel = panel.child(div().text_color(p.muted).child(error));
                }
            }
        } else {
            panel = panel.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_color(p.muted)
                    .child(Icon::new(Glyph::Info).size(px(32.)))
                    .child("Select an item")
                    .child(div().text_xs().child("Ctrl+I toggles this panel")),
            );
        }
        // The file actions stay on the panel's bottom edge whatever is above
        // them: a short archive's details or a long text preview scrolling.
        let mut action_row = None;
        if !multi && self.selected(cx).is_some() {
            // One tray of icon actions; Open is a click away on the row itself.
            use super::daily::Action;
            let mut actions = super::inspector_view::tray(p);
            for (id, icon, label, action) in [
                (
                    "inspector-quick-look",
                    "icons/eye.svg",
                    "Quick Look",
                    Action::QuickLook,
                ),
                (
                    "inspector-document-pane",
                    "icons/panel-right.svg",
                    "Open in document pane",
                    Action::DocumentPane,
                ),
                (
                    "inspector-open-with",
                    "icons/external-link.svg",
                    "Open with…",
                    Action::OpenWith,
                ),
                (
                    "inspector-rename",
                    "icons/pencil.svg",
                    "Rename",
                    Action::Rename,
                ),
                (
                    "inspector-copy-path",
                    "icons/copy.svg",
                    "Copy path",
                    Action::Path,
                ),
                (
                    "inspector-reveal",
                    "icons/folder-open.svg",
                    "Show in Explorer",
                    Action::Reveal,
                ),
                ("inspector-share", "icons/share.svg", "Share", Action::Share),
            ] {
                actions = actions.child(
                    super::inspector_view::tray_button(id, icon, label, p)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.file_action(action, None, window, cx);
                        })),
                );
            }
            action_row = Some(actions.into_any_element());
        } else if multi {
            action_row = Some(self.selection_actions(p, cx));
        }
        let view = div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .border_l_1()
                    .border_color(p.line)
                    .child(panel)
                    .children(action_row),
            )
            .child(self.info_resize_handle(width));
        if self.info_motion == 0 || !self.motion_enabled {
            view.into_any_element()
        } else {
            let from = self.info_from;
            let to = if self.info_closing { 0. } else { 1. };
            let progress = self.info_progress.clone();
            view.with_animation(
                ("info-panel-motion", self.info_motion),
                if self.info_closing {
                    crate::motion::exit()
                } else {
                    crate::motion::enter()
                },
                move |view, t| {
                    let shown = from + (to - from) * t;
                    progress.store(shown.to_bits(), Ordering::Relaxed);
                    view.left(px(width * (1. - shown))).opacity(shown)
                },
            )
            .into_any_element()
        }
    }
}
impl Render for Seek {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _profile = crate::metrics::span("shell_render");
        crate::tokens::set_scale(window.scale_factor());
        self.file_drag &= cx.has_active_drag();
        let page = self.on_page();
        // Retired images leave the GPU atlas one full refresh later. The file
        // lists are cached views: an unchanged list replays last frame's
        // drawing, which names atlas tiles. Freeing a tile at once let the
        // next icon to load (a PDF's, Notepad's) take it, and the replayed
        // list then drew that icon on every row that used the old one, with
        // the list looking wrong until something re-rendered it (switching
        // tabs). The refresh below re-renders every cached view, so by the
        // time a tile is freed nothing still points at it.
        for image in std::mem::take(&mut self.images_freed_after_refresh) {
            let _ = window.drop_image(image);
        }
        if !self.document_images_to_drop.is_empty() {
            self.images_freed_after_refresh = std::mem::take(&mut self.document_images_to_drop);
            window.defer(cx, |window, _| window.refresh());
        }
        let _ = &self.subscriptions;
        crate::dialog_jump::set_folder(self.scope.as_deref());
        {
            let rows = self.table.read(cx).delegate();
            if rows.selected_many.is_empty() {
                crate::shell_menu::anticipate(rows.selection.iter(), self.scope.as_deref());
            } else {
                crate::shell_menu::anticipate(rows.selected_many.iter(), self.scope.as_deref());
            }
        }
        self.sync_compare(cx);
        self.sync_photo_filter(cx);
        // Skip hidden file-list preview/folder-watch sync while Storage or Worktrees
        // fills the window so 120Hz trackpad scrolling stays completely lag-free.
        if !page || self.preview_enlarged {
            self.sync_document_preview(cx);
        }
        if !page {
            self.sync_live_folders(cx);
        }
        // Shortcuts (Ctrl+B, Ctrl+W…) reach Seek only through the focused
        // element. After a click on something that takes no focus, or when a
        // focused view closes (Settings, a dialog), nothing holds focus and
        // keys go nowhere; give it back to the file list (or Settings).
        // On Storage and Worktrees the file list isn't shown, so focus left on
        // it reaches nothing either; the page takes it (never from a field).
        if page
            && !self.settings
            && window.is_window_active()
            && self.table.read(cx).focus_handle(cx).is_focused(window)
        {
            let page_focus = self.page_focus.clone();
            window.defer(cx, move |window, cx| page_focus.focus(window, cx));
        }
        if window.focused(cx).is_none() && window.is_window_active() {
            let fallback = if self.settings {
                self.settings_focus.clone()
            } else if page {
                self.page_focus.clone()
            } else {
                self.table.read(cx).focus_handle(cx)
            };
            window.defer(cx, move |window, cx| {
                if window.focused(cx).is_none() {
                    fallback.focus(window, cx);
                }
            });
        }
        let p = crate::appearance::palette(&self.preferences, cx);
        let split = self.split_mode();
        // The Storage or Worktrees page takes the file list's place while open;
        // skip building the hidden file list, breadcrumb, status bar, DataTable,
        // and Info panel entirely so scrolling Storage/Worktrees stays silky smooth.
        let main_body = if self.storage_page.is_some() {
            self.storage_view(p, cx)
        } else if self.worktrees_page.is_some() {
            self.worktrees_view(p, cx)
        } else if self.this_pc.is_some() {
            self.this_pc_view(p, cx)
        } else {
            // Fill the results viewport rather than leaving a fixed-width table at its left.
            // Only recalculate when the viewport or column set changes, preserving manual resizing.
            let results_width = (self.results_viewport_width(window, cx) - 16.)
                .max(0.)
                .round() as u32;
            super::panes::fit_columns(&self.table, results_width, cx);
            let count = self.table.read(cx).delegate().rows.len();
            let selected = self.selected(cx);
            let selected_count = self
                .table
                .read(cx)
                .delegate()
                .selected_many
                .len()
                .max(usize::from(selected.is_some()));
            let state = self.status.error.clone().unwrap_or_else(|| {
            if !self.status.ready {
                if self.status.progress.completed == 0 {
                    format!(
                        "Building index · {}",
                        if self.status.progress.phase.is_empty() {
                            "Preparing"
                        } else {
                            &self.status.progress.phase
                        }
                    )
                } else {
                    format!(
                        "Building index · {} folders read",
                        self.status.progress.completed
                    )
                }
            } else if self.status.catching_up {
                if let Some(total) = self.status.progress.total.filter(|n| *n > 0) {
                    format!(
                        "Catching up {}% · {}",
                        (self.status.progress.completed * 100 / total).min(99),
                        self.status.progress.phase
                    )
                } else if self.status.journal_directories > 0 {
                    format!(
                        "Catching up · {} changed folders",
                        self.status.journal_directories
                    )
                } else {
                    format!(
                        "Catching up · {}",
                        if self.status.progress.phase.is_empty() {
                            "Applying changes"
                        } else {
                            &self.status.progress.phase
                        }
                    )
                }
            } else {
                "Up to date".into()
            }
        });
        let mut breadcrumb = div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px_3()
            .gap_1()
            .text_size(px(11.))
            .line_height(px(14.))
            .overflow_hidden();
        let crumb_path = selected
            .as_ref()
            .map(|r| r.file.path.clone())
            .or_else(|| self.scope.clone());
        if let Some(crumb) = crumb_path {
            // Display DOS components instead of the canonical \\?\ prefix;
            // Shell paths keep their full identity in the captured target.
            let crumb = seek_engine::paths::native(&seek_engine::paths::internal(&crumb));
            let mut path = PathBuf::new();
            // Split panes are narrow: keep the nearest folders, which identify
            // the location, and mark the elided ancestors.
            let names: Vec<String> = crumb
                .components()
                .filter(|c| !matches!(c, std::path::Component::RootDir))
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let split = self.split_mode() && !self.zoomed;
            // The status text on the right takes about this much of the bar.
            let budget = (self.results_viewport_width(window, cx)
                - if split { 300. } else { 470. })
                .max(140.);
            let (keep_drive, hidden) = crumb_elision(&names, budget, split);
            let mut shown = 0;
            let last = crumb.components().count().saturating_sub(1);
            for (i, component) in crumb.components().enumerate() {
                path.push(component);
                if matches!(component, std::path::Component::RootDir) {
                    continue;
                }
                shown += 1;
                let drive = shown == 1 && keep_drive;
                if !drive && shown <= hidden + usize::from(keep_drive) {
                    // The folded folders show as one "…", after the drive.
                    if shown == 1 + usize::from(keep_drive) {
                        breadcrumb = breadcrumb
                            .when(keep_drive, |b| {
                                b.child(
                                    Icon::new(Glyph::ChevronRight)
                                        .size(px(11.))
                                        .text_color(p.muted)
                                        .flex_shrink_0(),
                                )
                            })
                            .child(div().flex_shrink_0().text_color(p.muted).child("…"));
                    }
                    continue;
                }
                // A drive alone ("C:") means the current folder on it.
                let target = if i == 0 { path.join("\\") } else { path.clone() };
                // Too long for the bar: folders give way first, each ending
                // in an ellipsis, then the item's own name; nothing is cut
                // off at the edge.
                let item = i == last;
                let is_file = item
                    && selected.as_ref().is_some_and(|r| r.file.kind & 3 != seek_engine::walk::KIND_DIR);
                // A separator goes between crumbs, never before the first.
                let leading = shown > 1 || (hidden > 0 && !keep_drive);
                breadcrumb = breadcrumb
                    .when(leading, |b| {
                        b.child(
                            Icon::new(Glyph::ChevronRight)
                                .size(px(11.))
                                .text_color(p.muted)
                                .flex_shrink_0(),
                        )
                    })
                    .child(
                        div()
                            .id(("path", i))
                            .flex()
                            .items_center()
                            .h(px(22.))
                            .min_w(px(if item { 40. } else { 24. }))
                            .when(!item, |d| d.flex_shrink(1.))
                            .when(item, |d| d.flex_shrink_0().max_w_full())
                            .gap_1()
                            .cursor_pointer()
                            .child(
                                Icon::new(if i == 0 {
                                    Glyph::HardDrive
                                } else {
                                    Glyph::Folder
                                })
                                .size(px(12.))
                                .text_color(p.muted)
                                .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .h(px(14.))
                                    .line_height(px(14.))
                                    .child(component.as_os_str().to_string_lossy().into_owned()),
                            )
                            .hover(move |d| d.text_color(p.text))
                            // Goes there in Seek; a selected file is shown in
                            // its folder.
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if is_file {
                                    this.show_in_folder(target.clone(), window, cx);
                                } else {
                                    this.scope_to(Some(target.clone()), window, cx);
                                }
                            })),
                    );
            }
        }
        // With the panel closed, the count of several files opens their actions.
        let menu_for_selection = selected_count > 1 && !self.panel && !matches!(self.view, View::Gallery | View::Columns);
        let status = div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px_3()
            .gap_3()
            .text_size(px(11.))
            .text_color(p.muted)
            .child(format!(
                "{} item{}{}{}",
                thousands(count),
                if count == 1 { "" } else { "s" },
                if menu_for_selection || selected_count == 0 { String::new() } else { format!(", {} selected", thousands(selected_count)) },
                if self.all_total.is_none() && !self.content_mode && count == 200 && (self.largest.is_some() || self.scope.is_none() || !self.input.read(cx).value().trim().is_empty()) {
                    " · showing top 200"
                } else {
                    ""
                }
            ))
            .when(menu_for_selection, |bar| bar.child(self.selection_menu(selected_count, p, cx)))
            .children({
                // The branch, and how many changes the repository has.
                let git = self.table.read(cx).delegate().git.clone();
                (!git.branch.is_empty() && self.scope.as_ref() == Some(&git.folder)).then(|| {
                    div()
                        .id("git-branch")
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(Icon::empty().path("icons/git-branch.svg").size(px(12.)).text_color(p.muted))
                        .child(if git.total == 0 {
                            git.branch.clone()
                        } else {
                            format!("{} · {} {}", git.branch, git.total, if git.total == 1 { "change" } else { "changes" })
                        })
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Git branch and uncommitted changes").build(window, cx))
                })
            })
            .when(self.largest.is_some(), |bar| bar.child(
                Button::new("normal-results").ghost().small().accessibility_label("All items").child(button_text("All items"))
                    .on_click(cx.listener(|this, _, window, cx| this.leave_largest(window, cx)))
            ))
            .when(self.largest.is_some(),|bar|bar.child(div().id("largest-rounding").child("≈ Indexed sizes").text_size(px(10.)).tooltip(|window,cx|gpui_component::tooltip::Tooltip::new("Files below 2 GB have exact indexed sizes. Larger files are rounded down by less than 2 MiB each. Folder totals sum those indexed sizes; they are logical sizes, not allocated disk space.").build(window,cx))))
            .child(div().flex_1())
            // What is left on this folder's drive, where there is room.
            .children(
                self.scope
                    .as_ref()
                    .filter(|_| !self.split_mode() && self.largest.is_none() && !self.content_mode)
                    // Either may carry the long-path prefix.
                    .and_then(|scope| {
                        let plain = |path: &std::path::Path| path.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
                        let scope = plain(scope);
                        self.places.capacity.iter().find(|(root, _)| scope.starts_with(&plain(root)))
                    })
                    .map(|(_, disk)| div().flex_shrink_0().child(format!("{} free", super::storage_view::human(disk.free)))),
            )
            .child(
                div()
                    .max_w(px(if self.split_mode() && !self.zoomed { 110. } else { 210. }))
                    .truncate()
                    .child({
                        // Only what is worth reading: no "Folder contents" or "Up to date".
                        let text = if let Some(note) = crate::launch::starting_note() { note } else if self.content_mode { state.clone() } else {
                            self.message.as_deref().filter(|m| *m != "Folder contents").unwrap_or(&state).to_owned()
                        };
                        if text == "Up to date" { String::new() } else { text }
                    }),
            )
            .when(self.status.skipped != 0, |bar| bar.child(
                div().id("access-status").child(format!("{} inaccessible locations", self.status.skipped))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Unique locations Windows could not list, not a file count. May include denied access, unavailable folders or failed enumeration. Accessible files are indexed, including hidden and system files.").build(window, cx))
            ));
        let contents = if self.view == View::Columns {
            let source = super::columns::Source {
                pane: self.pane_identity,
                table: self.table.clone(),
                scroll: self.grid_scroll.clone(),
                scope: self.scope.clone(),
                folder_view: self.scope.is_some()
                    && self.input.read(cx).value().trim().is_empty()
                    && !self.content_mode
                    && self.largest.is_none(),
                widths: self.column_widths.clone(),
                width: self.results_viewport_width(window, cx),
                active: true,
            };
            self.columns_view(source, p, window, cx)
        } else if self.view == View::Photos
            && self.table.read(cx).delegate().rows.is_empty()
            && !self.table.read(cx).delegate().base_rows.is_empty()
        {
            self.photos_empty(p, cx)
        } else if self.table.read(cx).delegate().rows.is_empty() {
            let text = self.table.read(cx).delegate().empty_message.clone();
            let state = self.background_state(self.table.read(cx).delegate().sort, cx);
            let owner = cx.entity().downgrade();
            // An empty folder draws this in place of the table, so it holds
            // the table's focus: without it nothing had focus and Ctrl+V,
            // F5 and the other keys went nowhere.
            div()
                .id("folder-empty-background")
                .key_context("SeekFiles")
                .track_focus(&self.table.read(cx).focus_handle(cx))
                .context_menu(move |menu, window, cx| {
                    super::daily::background_menu(
                        super::daily::menu_style(menu, window),
                        owner.clone(),
                        state.clone(),
                        window,
                        cx,
                    )
                })
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("folder-empty-state")
                        .role(Role::Group)
                        .aria_label(text.clone())
                        .text_color(p.muted)
                        .child(text),
                )
                .into_any_element()
        } else if self.view == View::List {
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .relative()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(if window.is_a11y_active() {
                            DataTable::new(&self.table)
                                .focus_indicator(false)
                                .stripe(false)
                                .bordered(false)
                                .small()
                                .into_any_element()
                        } else {
                            self.result_pane
                                .clone()
                                .cached(StyleRefinement::default().size_full())
                                .into_any_element()
                        }),
                )
                .into_any_element()
        } else {
            self.grid(window, cx)
        };
        let mut results = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex();
        let (swipe_watch, swipe_mark) = self.swipe_layer(p, cx);
        let focused_pane = div()
            .id("results-scroll-fallback")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if this.settings || this.edit.is_some() || this.permanent_delete.is_some() {
                    return;
                }
                // A bubbled, otherwise unhandled wheel event must not require
                // keyboard focus or an extra click to reach the result list.
                let handle = if this.view == View::List {
                    this.table.read(cx).vertical_scroll_handle.clone()
                } else {
                    this.grid_scroll.clone()
                };
                let delta = event.delta.pixel_delta(px(20.));
                let mut state = handle.0.borrow_mut();
                let before = state.base_handle.offset();
                let max = state.base_handle.max_offset();
                let next = point(
                    (before.x + delta.x).clamp(-max.x, px(0.)),
                    (before.y + delta.y).clamp(-max.y, px(0.)),
                );
                if next != before {
                    state.deferred_scroll_to_item = None;
                    state.base_handle.set_offset(next);
                    drop(state);
                    this.table.update(cx, |_, cx| cx.notify());
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            // The swipe watcher is painted first so its capture listener
            // runs before the list's, which stops the touchpad's events.
            .child(swipe_watch)
            .child(contents)
            .child(swipe_mark)
            .children(self.all_pagination(p, cx))
            .child(
                div()
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(p.line)
                    .child(breadcrumb.flex_1().min_w_0())
                    .child(status.flex_shrink_0()),
            );
        let focused_pane = if split {
            focused_pane
        } else {
            let pane = self.pane_identity;
            let overlay = self.split_overlay(pane, false, p);
            let target = focused_pane.relative().children(overlay);
            self.split_target(target, pane, false, cx)
        };
        results = if split {
            let focused_pane = div()
                .flex()
                .flex_col()
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(self.tab_strip(p, cx))
                .children(self.related_row(p, cx))
                .child(focused_pane)
                .into_any_element();
            results.child(self.pane_area(focused_pane, p, window, cx))
        } else if self.vertical_tabs() && self.related_visible {
            // With tabs in the sidebar, a tab's related folders sit over
            // its files, not across the sidebar.
            results.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .children(self.related_row(p, cx))
                    .child(focused_pane),
            )
        } else {
            results.child(focused_pane)
        };
        if self.panel && selected.is_some() {
            results = results.child(self.info_panel(p, window, cx));
        } else if self.preferences.automatic_previews
            && let Some(row) = &selected
            && row.file.kind & 3 == seek_engine::walk::KIND_FILE
            && crate::video_edit::is_video(&row.file.path)
        {
            // Keep Quick Look warm for selected videos even when the Info panel is hidden.
            self.prewarm_video_preview(row.file.path.clone(), window, cx);
        } else {
            self.cancel_video_prewarm();
        }
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .when(self.content_mode && crate::location::address(self.input.read(cx).value().as_str()).is_none(), |d| {
                let paths=&self.preferences.content_locations;
                let names=paths.iter().filter_map(|p|p.file_name()).map(|n|n.to_string_lossy()).collect::<Vec<_>>();
                let locations=if names.len()<=2 {names.join(" and ")} else {format!("{} locations",names.len())};
                let detail=self.message.clone().unwrap_or_else(||"Type to search contents".into());
                let over=self.message.is_none() || crate::content::ended(&detail);
                let tooltip=format!("{}\n4 MiB per file, 8 MiB expanded document text, Newest files first; continues until finished, cancelled or edited. Protected files, links, cloud-only files and unsupported types are skipped. Press F5 to rescan. Skipped and unreadable files are counted; PDF extraction is limited to 1 second per file.",paths.iter().map(|p|p.to_string_lossy()).collect::<Vec<_>>().join("; "));
                d.child(div().id("content-status").role(Role::Group).aria_label(detail.clone()).flex_shrink_0().h(px(30.)).px_3().flex().items_center().gap_3().text_size(px(11.)).text_color(p.muted)
                    .tooltip(move|window,cx|gpui_component::tooltip::Tooltip::new(tooltip.clone()).build(window,cx))
                    .child(div().flex_1().min_w_0().truncate().child(if locations.is_empty(){"No content locations".into()}else{format!("Search in {locations}")}))
                    .child(div().min_w_0().truncate().child(detail))
                    .when(!self.content_failures.is_empty(), |d| d.child(crate::liquid::button(Button::new("content-unreadable-files"), crate::liquid::Pane::Plain, p, cx).accessibility_label(format!("Unreadable files ({})",self.content_failures.len())).child(button_text(format!("Unreadable files ({})",self.content_failures.len()))).small().on_click(cx.listener(|this,_,window,cx|this.show_content_failures(window,cx)))))
                    .when(!over, |d| d.child(crate::liquid::button(Button::new("cancel-content"), crate::liquid::Pane::Plain, p, cx).accessibility_label("Cancel").child(button_text("Cancel")).small().on_click(cx.listener(|this,_,_,cx| {this.pending_tab_restore=None;let cancel_generation=this.backend.generation.fetch_add(1,Ordering::Relaxed)+1;let _=this.backend.tx.send(Command::CancelContent(cancel_generation));this.message=Some("Cancelling content search...".into());cx.notify();})))))
            })
            .child(results)
            .into_any_element()
        };
        let mut body = div()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden();
        let sidebar = div()
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .w(px(if self.sidebar { SIDEBAR } else { 0. }))
            .child(self.sidebar_view(p, cx));
        let sidebar = if self.sidebar_motion == 0 || !self.motion_enabled {
            sidebar.into_any_element()
        } else {
            let from = self.sidebar_from;
            let to = if self.sidebar { SIDEBAR } else { 0. };
            let width = self.sidebar_width.clone();
            sidebar
                .with_animation(
                    ("sidebar-motion", self.sidebar_motion as usize),
                    crate::motion::reversible(),
                    move |panel, t| {
                        let value = from + (to - from) * t;
                        width.store(value.to_bits(), Ordering::Relaxed);
                        panel.w(px(value))
                    },
                )
                .into_any_element()
        };
        // Every view, folder, tab, or sidebar switch glides in gently without
        // delaying content load.
        let main = if self.motion_enabled && self.view_motion > 0 {
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .child(main_body)
                .with_animation(
                    ("main-view-switch", self.view_motion as usize),
                    crate::motion::enter(),
                    |d, t| d.opacity(0.68 + 0.32 * t).mt(px((1. - t) * 5.)),
                )
                .into_any_element()
        } else {
            main_body
        };
        // Another app's Open or Save dialog: its bar under the files.
        let main = match self.pick_bar(p, cx) {
            Some(bar) => div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().flex().child(main))
                .child(bar)
                .into_any_element(),
            None => main,
        };
        // Split panes are cards of their own; anything else is one card.
        let apart = split && !self.on_page();
        let gap = px(crate::liquid::CARD_GAP);
        let main = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .pb(gap)
            .pr(gap)
            .when(!self.sidebar, |d| d.pl(gap))
            .bg(p.chrome)
            .child(
                div()
                    .size_full()
                    .flex()
                    .overflow_hidden()
                    .when(!apart, |d| crate::liquid::card(d, p))
                    .child(main),
            );
        body = body.child(div().h_full().flex_shrink_0().bg(p.chrome).child(sidebar)).child(main);
        let glass_layers = self.glass_layers(p, cx);
        let mut view =
            div()
                .id("seek")
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .bg(p.canvas)
                .children(glass_layers)
                .font_family(crate::tokens::FONT_UI)
                .text_size(px(13.))
                .text_color(p.text)
                .capture_action(cx.listener(|this, _: &ReopenTab, window, cx| this.reopen_tab(window, cx)))
                .capture_action(cx.listener(|this, _: &NewTab, window, cx| {
                    if this.tabs_available(window,cx) { this.new_tab(None,window,cx); } cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &CloseTab, window, cx| {
                    // A focused document pane closes itself, not the file
                    // pane's tab behind it.
                    if let Some(doc) = this.focused_document(window, cx) {
                        this.close_document_pane(doc, cx);
                    } else if this.tabs_available(window,cx) { this.close_tab(this.active_tab,window,cx); }
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &SplitRight, window, cx| {
                    this.split_pane(crate::pane_layout::Axis::Horizontal, None, window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &SplitDown, window, cx| {
                    this.split_pane(crate::pane_layout::Axis::Vertical, None, window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &ClosePane, window, cx| {
                    this.close_pane(window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &NextPane, window, cx| {
                    this.focus_adjacent_pane(false, window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &PreviousPane, window, cx| {
                    this.focus_adjacent_pane(true, window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &CopyToOtherPane, window, cx| {
                    this.send_to_other_pane(false, window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &MoveToOtherPane, window, cx| {
                    this.send_to_other_pane(true, window, cx); cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &NextTab, window, cx| {
                    if this.tabs_available(window,cx) { this.switch_tab(super::tabs::adjacent(this.active_tab,this.tabs.len(),false),window,cx); } cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                    if this.tabs_available(window,cx) { this.switch_tab(super::tabs::adjacent(this.active_tab,this.tabs.len(),true),window,cx); } cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &gpui_base::input::IndentInline, window, cx| {
                    if this.handle_search_tab(false, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }))
                .capture_action(cx.listener(|this, _: &gpui_base::input::OutdentInline, window, cx| {
                    if this.handle_search_tab(true, window, cx) {
                        window.prevent_default();
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                }))
                .capture_action(cx.listener(|this,_:&gpui_base::actions::Cancel,window,cx|{
                    if this.escape_action(window,cx){cx.stop_propagation();}else{cx.propagate();}
                }))
                .capture_action(cx.listener(|this,_:&gpui_component::input::Escape,window,cx|{
                    if this.escape_action(window,cx){cx.stop_propagation();}else{cx.propagate();}
                }))
                .capture_action(cx.listener(|this,_:&PanImageLeft,_,cx|{if this.quick_look_pan_key("left",cx){cx.stop_propagation();}}))
                .capture_action(cx.listener(|this,_:&PanImageRight,_,cx|{if this.quick_look_pan_key("right",cx){cx.stop_propagation();}}))
                .capture_action(cx.listener(|this,_:&PanImageUp,_,cx|{if this.quick_look_pan_key("up",cx){cx.stop_propagation();}}))
                .capture_action(cx.listener(|this,_:&PanImageDown,_,cx|{if this.quick_look_pan_key("down",cx){cx.stop_propagation();}}))
                .capture_action(cx.listener(|this, _: &ExpandFolder, window, cx| {
                    if this.view == View::Columns {
                        this.column_key("right", window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(row) = this.selected(cx)
                        && row.file.kind & 3 == seek_engine::walk::KIND_DIR
                    {
                        this.expand_folder(row.file.path.clone(), true, cx);
                    }
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &CollapseFolder, window, cx| {
                    if this.view == View::Columns {
                        this.column_key("left", window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(row) = this.selected(cx)
                        && row.file.kind & 3 == seek_engine::walk::KIND_DIR
                    {
                        this.expand_folder(row.file.path.clone(), false, cx);
                    }
                    cx.stop_propagation();
                }))
                // Files from another app dropped anywhere else go into the
                // folder on screen; a folder row or pane takes them first.
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    let folder = this.scope.clone();
                    this.drop_external(paths, folder, window, cx)
                }))
                .on_drag_move(cx.listener(|this, _: &DragMoveEvent<ExternalPaths>, _, cx| this.note_file_drag(cx)))
                .on_drag_move(cx.listener(|this, event: &DragMoveEvent<super::daily::FilesDrag>, window, cx| {
                    this.note_file_drag(cx);
                    let position = event.event.position;
                    let size = window.viewport_size();
                    if position.x >= px(0.) && position.y >= px(0.) && position.x < size.width && position.y < size.height {
                        return;
                    }
                    let paths = event.drag(cx).paths.clone();
                    if !cx.stop_active_drag(window) { return; }
                    this.drag_hover = None; this.drag_hover_task = Task::ready(());
                    // OLE must own capture on the source window's thread. Run after
                    // this event dispatch, so no Seek entity remains borrowed.
                    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture(); }
                    let owner = cx.entity().downgrade();
                    cx.defer(move |cx| {
                        let result = crate::ole_drag::start(paths);
                        let _ = owner.update(cx, |this, cx| {
                            if let Err(error) = result { this.message = Some(format!("Could not drag files: {error}")); }
                            cx.notify();
                        });
                    });
                    cx.stop_propagation();
                }))
                .on_drag_move(cx.listener(Self::resize_info))
                .on_mouse_up(MouseButton::Left, cx.listener(|this, event, window, cx| {
                    if std::mem::take(&mut this.layout_dirty) { this.remember_session(cx); }
                    if this.tab_drop.take().is_some() | this.clear_split_preview() | this.clear_sidebar_drop() { cx.notify(); }
                    this.drag_hover = None; this.drag_hover_task = Task::ready(());
                    this.finish_info_resize(event, window, cx);
                }))
                .on_mouse_up_out(MouseButton::Left, cx.listener(|this, event, window, cx| {
                    if std::mem::take(&mut this.layout_dirty) { this.remember_session(cx); }
                    if this.tab_drop.take().is_some() | this.clear_split_preview() | this.clear_sidebar_drop() { cx.notify(); }
                    this.drag_hover = None; this.drag_hover_task = Task::ready(());
                    this.finish_info_resize(event, window, cx);
                }))
                .capture_key_down(cx.listener(Self::keys))
                .on_key_down(cx.listener(Self::button_keys))
                .capture_action(
                    cx.listener(|this, _: &CopyFiles, window, cx| {
                        #[cfg(feature="benchmarks")]
                        crate::metrics::interaction("copy_route",serde_json::json!({"input":this.input.read(cx).focus_handle(cx).is_focused(window),"list":this.table.read(cx).focus_handle(cx).is_focused(window)}));
                        if !this.settings
                            && this.edit.is_none()
                            && this
                                .table
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window)
                        {
                            this.file_action(super::daily::Action::Copy, None, window, cx);
                            cx.stop_propagation();
                        } else {
                            cx.propagate();
                        }
                    }),
                )
                .capture_action(
                    cx.listener(|this, _: &CutFiles, window, cx| {
                        if !this.settings
                            && this.edit.is_none()
                            && this
                                .table
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window)
                        {
                            this.file_action(super::daily::Action::Cut, None, window, cx);
                            cx.stop_propagation();
                        } else {
                            cx.propagate();
                        }
                    }),
                )
                .capture_action(cx.listener(
                    |this, _: &PasteFiles, window, cx| {
                        if !this.settings
                            && this.edit.is_none()
                            && this
                                .table
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window)
                        {
                            this.file_action(super::daily::Action::Paste, None, window, cx);
                            cx.stop_propagation();
                        } else {
                            cx.propagate();
                        }
                    },
                ))
                .capture_action(cx.listener(|this, _: &CopyPath, window, cx| {
                    this.file_action(super::daily::Action::Path, None, window, cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &ShowInFolder, window, cx| {
                    this.file_action(super::daily::Action::ShowInFolder, None, window, cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &UndoFile, window, cx| {
                    this.file_action(super::daily::Action::UndoRename,None,window,cx);cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &RedoFile, window, cx| {
                    this.file_action(super::daily::Action::RedoRename,None,window,cx);cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &gpui_component::input::Paste, window, cx| {
                    if this.paste_address(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                    this.toggle_sidebar(cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &NewFolder, window, cx| {
                    if this.scope.is_some() {
                        this.file_action(super::daily::Action::NewFolder, None, window, cx);
                        cx.stop_propagation();
                    }
                }))
                .capture_action(cx.listener(|this, _: &RenameFile, window, cx| {
                    this.file_action(super::daily::Action::Rename, None, window, cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &RecycleFiles, window, cx| {
                    if gpui_component::WindowExt::has_active_dialog(window,cx) {return;}
                    this.file_action(super::daily::Action::Recycle, None, window, cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &DeletePermanently, window, cx| {
                    this.file_action(super::daily::Action::DeletePermanently, None, window, cx);
                    cx.stop_propagation();
                }))
                .when(!self.preview_enlarged && !self.settings, |view| view
                    .child(self.toolbar(p, window, cx))
                    .when(!split, |view| {
                        view.when(!self.vertical_tabs(), |view| {
                            view.child(self.tab_strip(p, cx)).children(self.related_row(p, cx))
                        })
                    })
                    .child(body));
        if self.settings {
            view = view
                .child(
                    div()
                        .h(px(52.))
                        .w_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px_4()
                        .gap_3()
                        .window_control_area(WindowControlArea::Drag)
                        .child(div().flex_1().text_color(p.muted).child("Seek / Settings"))
                        .child(window_controls(p, window)),
                )
                .child(self.settings_sheet(p, cx));
        }
        if let Some(grain) = self.grain_overlay(window) {
            view = view.child(grain);
        }
        if self.preview_enlarged {
            view = view.child(self.enlarged_preview(p, window, cx));
        }
        let view = view.child(self.daily_overlays(window, cx));
        let view = view.child(self.command_result_view(p, cx));
        let view = if self.history_open {
            view.child(self.operation_history_view(p, cx))
        } else {
            view
        };
        let view = if self.image_job.is_some() {
            view.child(self.image_tool_view(p, cx))
        } else {
            view
        };
        let view = if self.pdf_job.is_some() {
            view.child(self.pdf_tool_view(p, cx))
        } else {
            view
        };
        let view = if self.ask.is_some() {
            view.child(self.ask_view(p, window, cx))
        } else {
            view
        };
        let view = if self.icon_options_open {
            view.child(self.icon_options_view(p, cx))
        } else {
            view
        };
        let view = if self.command_palette.is_some() {
            view.child(self.command_palette_view(p, cx))
        } else {
            view
        };
        if self.entered.elapsed() < crate::motion::STATE && crate::motion::enabled() {
            view.with_animation("seek-window-enter", crate::motion::state(), |view, t| {
                view.opacity(0.88 + 0.12 * t)
            })
            .into_any_element()
        } else {
            view.into_any_element()
        }
    }
}

/// `n` with thousands separators: 3,541,474.
pub(super) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The index's source as a short label and what it means.
fn index_mode(source: &str) -> (&'static str, &'static str) {
    match source {
        "ntfs + usn" => (
            "· Live",
            "Read from the NTFS file table by the Seek helper and kept current from the change journal",
        ),
        "walker + usn" => (
            "· Live",
            "Folders scanned, then kept current from the NTFS change journal by the Seek helper",
        ),
        "syncing" => (
            "· Catching up",
            "The Seek helper is reading what changed since Seek last ran",
        ),
        _ => (
            "· Scan",
            "Folders scanned and watched for changes. Install the Seek helper in Settings for journal updates",
        ),
    }
}
#[cfg(test)]
mod crumb_tests {
    use super::crumb_elision;
    fn names(path: &str) -> Vec<String> {
        path.split('\\').map(String::from).collect()
    }
    #[test]
    fn a_short_path_shows_whole() {
        assert_eq!(crumb_elision(&names(r"C:\Users\jamie\Downloads"), 600., false), (true, 0));
    }
    #[test]
    fn a_long_path_folds_the_middle_and_keeps_drive_and_nearest() {
        let path = names(r"C:\Users\jamie\Seek\.bench-data\fix-check\photos\pics");
        let (drive, hidden) = crumb_elision(&path, 330., false);
        assert!(drive);
        assert!(hidden > 0 && hidden < path.len() - 1, "{hidden}");
        // What stays fits the budget, nearest folders first.
        let width = |n: &String| n.chars().count() as f32 * 6.4 + 34.;
        let shown: f32 = width(&path[0]) + 26. + path[1 + hidden..].iter().map(width).sum::<f32>();
        assert!(shown <= 330., "{shown}");
    }
    #[test]
    fn split_panes_keep_the_two_nearest() {
        assert_eq!(crumb_elision(&names(r"C:\a\b\c\d"), 999., true), (false, 3));
    }
}
