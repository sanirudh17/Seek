//! The shelf: a tray floating over the files to gather files from several folders,
//! then move or copy them all into one. Drop files on it (or "Add to shelf"
//! from the palette), browse to the destination and press Move here or Copy
//! here, or drag the shelf onto a folder. The shelf lasts for the session.
use super::*;
use gpui_component_assets::IconName as Glyph;

/// How many names the shelf lists before "and N more".
const SHOWN: usize = 4;

/// The drop zone's height.
const ZONE: f32 = 52.;

/// What the shelf shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Look {
    #[default]
    Nothing,
    /// Empty, while files are dragged.
    Zone,
    /// Holding items.
    Card,
}

/// What the shelf shows now, what it showed before and when that changed,
/// so a change can ease in or out once.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Shown {
    pub now: Look,
    pub was: Look,
    pub at: Option<std::time::Instant>,
    /// Counts changes, so each one starts its own animation.
    pub turn: u32,
}

impl Shown {
    fn update(self, now: Look) -> Self {
        if now == self.now {
            return self;
        }
        Self { now, was: self.now, at: Some(std::time::Instant::now()), turn: self.turn.wrapping_add(1) }
    }
}

/// Add `paths` to `shelf`, skipping ones already on it (case-insensitively).
pub(super) fn add_to(shelf: &mut Vec<PathBuf>, paths: &[PathBuf]) -> usize {
    let mut added = 0;
    for path in paths {
        let key = path.to_string_lossy().to_lowercase();
        if !shelf.iter().any(|p| p.to_string_lossy().to_lowercase() == key) {
            shelf.push(path.clone());
            added += 1;
        }
    }
    added
}

/// The shelf's items that still exist (a long shelf is trusted as is).
fn present(shelf: &[PathBuf]) -> Vec<PathBuf> {
    if shelf.len() > 200 {
        return shelf.to_vec();
    }
    shelf.iter().filter(|path| path.exists()).cloned().collect()
}

/// Shelves one folder and says so.
fn shelved(shelf: &mut Vec<PathBuf>, folder: PathBuf) -> String {
    let name = folder
        .file_name()
        .map_or_else(|| folder.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    if add_to(shelf, &[folder]) == 0 {
        format!("{name} is already on the shelf")
    } else {
        format!("Shelved {name}")
    }
}

impl Seek {
    pub(super) fn add_selection_to_shelf(&mut self, cx: &mut Context<Self>) {
        let paths = self.table.read(cx).delegate().drag_paths.clone();
        let paths: Vec<PathBuf> = if paths.is_empty() {
            self.selected(cx).map(|row| vec![row.file.path.clone()]).unwrap_or_default()
        } else {
            paths.as_ref().clone()
        };
        let added = add_to(&mut self.shelf, &paths);
        self.message = Some(match added {
            0 => "Already on the shelf".into(),
            1 => "Added 1 item to the shelf".into(),
            n => format!("Added {n} items to the shelf"),
        });
        cx.notify();
    }

    fn shelf_to_here(&mut self, moving: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.scope.clone() else {
            self.message = Some("Open a folder to move or copy the shelf into.".into());
            cx.notify();
            return;
        };
        let paths = present(&std::mem::take(&mut self.shelf));
        // Refused here as well as in run_file_op, so the shelf keeps its items.
        if moving && let Some(kept) = crate::file_ops::kept_in_place(&paths) {
            let name = kept.file_name().map_or_else(|| kept.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
            self.shelf = paths;
            self.message = Some(format!("{name} stays where it is: copy it, or take it off the shelf."));
            cx.notify();
            return;
        }
        if !super::daily::drop_allowed(&paths, &folder) {
            self.shelf = paths;
            self.message = Some("Choose a folder outside the shelf's items.".into());
            cx.notify();
            return;
        }
        let op = if moving {
            crate::file_ops::Operation::Move { paths, folder }
        } else {
            crate::file_ops::Operation::Copy { paths, folder }
        };
        self.run_file_op(op, window, cx);
        cx.notify();
    }

    /// Files started moving over the window: the shelf offers itself.
    pub(super) fn note_file_drag(&mut self, cx: &mut Context<Self>) {
        if !self.file_drag {
            self.file_drag = true;
            cx.notify();
        }
    }

    /// The shelf's frame, which takes files, tabs and sidebar places. Under
    /// a drag it answers with one quiet tint, nothing more.
    fn shelf_frame(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let under = crate::appearance::modal_surface(p);
        let over = move |style: StyleRefinement| {
            style.bg(under.blend(p.accent.opacity(0.16))).border_color(p.accent.opacity(0.6))
        };
        crate::liquid::float(div(), p)
            .id("shelf")
            .occlude()
            .w(px(300.))
            .p(px(12.))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .drag_over::<super::daily::FilesDrag>(move |style, _, _, _| over(style))
            .drag_over::<super::panes::TabDrag>(move |style, _, _, _| over(style))
            .drag_over::<super::drag_split::PlaceDrag>(move |style, _, _, _| over(style))
            .on_drop(cx.listener(|this, drag: &super::daily::FilesDrag, _, cx| {
                this.drag_hover = None;
                add_to(&mut this.shelf, &drag.paths);
                cx.notify();
            }))
            // A tab or a sidebar place shelves its folder.
            .on_drop(cx.listener(|this, drag: &super::panes::TabDrag, _, cx| {
                this.tab_drop = None;
                this.message = Some(match this.tab_folder(drag) {
                    Some(folder) => shelved(&mut this.shelf, folder),
                    None => "Only folder tabs can be shelved.".into(),
                });
                cx.notify();
            }))
            .on_drop(cx.listener(|this, drag: &super::drag_split::PlaceDrag, _, cx| {
                this.clear_sidebar_drop();
                this.message = Some(match drag.path.clone() {
                    Some(folder) => shelved(&mut this.shelf, folder),
                    None => "Saved searches can't be shelved.".into(),
                });
                cx.notify();
            }))
    }

    /// The empty shelf shown while files are dragged: the icon and the words,
    /// centred, on a pane tinted with the accent.
    fn shelf_zone(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> AnyElement {
        self.shelf_frame(p, cx)
            .w(px(220.))
            .h(px(ZONE))
            .p_0()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(9.))
            .bg(crate::appearance::modal_surface(p).blend(p.accent.opacity(0.09)))
            .border_color(p.accent.opacity(0.34))
            .text_size(crate::tokens::TEXT_BODY)
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .child(Icon::new(Glyph::Inbox).size(px(17.)).text_color(p.accent))
            .child("Keep on the shelf")
            .into_any_element()
    }

    /// Whether the shelf is easing away, still to be drawn.
    pub(super) fn shelf_moving(&self, cx: &App) -> bool {
        let shown = self.shelf_shown.get();
        self.file_drag && cx.has_active_drag() || shown.now != Look::Nothing || shown.at.is_some_and(|at| at.elapsed() < crate::motion::EXIT)
    }

    /// The tray: a drop zone while files are dragged, and its items and
    /// actions when it holds any.
    pub(super) fn shelf_view(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Items moved or deleted since they were shelved are left out.
        let shelf = present(&self.shelf);
        let count = shelf.len();
        let now = if count > 0 {
            Look::Card
        } else if self.file_drag && cx.has_active_drag() {
            Look::Zone
        } else {
            Look::Nothing
        };
        let shown = self.shelf_shown.get().update(now);
        self.shelf_shown.set(shown);
        let fresh = shown.at.is_some_and(|at| at.elapsed() < crate::motion::ENTER) && crate::motion::enabled();
        let key = ("shelf-motion", shown.turn as usize);
        let sized = |zone: AnyElement, opening: bool| {
            div()
                .child(zone)
                .with_animation(key, if opening { crate::motion::enter() } else { crate::motion::exit() }, move |el, t| {
                    let t = if opening { t } else { 1. - t };
                    el.opacity(t).mt(px(8. * (1. - t)))
                })
                .into_any_element()
        };
        if count == 0 {
            return match (now, shown.was) {
                (Look::Zone, _) if fresh => Some(sized(self.shelf_zone(p, cx), true)),
                (Look::Zone, _) => Some(self.shelf_zone(p, cx)),
                (Look::Nothing, Look::Zone)
                    if crate::motion::enabled()
                        && shown.at.is_some_and(|at| at.elapsed() < crate::motion::EXIT) =>
                {
                    Some(sized(self.shelf_zone(p, cx), false))
                }
                _ => None,
            };
        }
        let mut card = self.shelf_frame(p, cx);
        let paths = Arc::new(shelf.clone());
        let drag = super::daily::FilesDrag {
            label: if count == 1 {
                shelf[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            } else {
                format!("{count} items")
            },
            paths,
        };
        // The destination is the folder open now; the buttons name it.
        let here = self.scope.as_ref().map(|folder| {
            folder
                .file_name()
                .map_or_else(|| folder.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
        });
        let icon_button = |id: SharedString, label: String, glyph: Glyph, enabled: bool| {
            let tip = label.clone();
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .size(px(22.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .text_color(if enabled { p.muted } else { p.muted.opacity(0.4) })
                .when(enabled, |d| d.cursor_pointer().hover(move |s| s.bg(p.hover).text_color(p.text)))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                .child(Icon::new(glyph).size(px(13.)))
        };
        let action = |id: &'static str, moving: bool, cx: &mut Context<Self>| {
            let verb = if moving { "Move here" } else { "Copy here" };
            let tip = match &here {
                Some(name) => format!("{} into {name}", if moving { "Move" } else { "Copy" }),
                None => "Open a folder to move or copy into".into(),
            };
            let kind = if moving { crate::liquid::Pane::Main } else { crate::liquid::Pane::Plain };
            div().flex_1().child(
                crate::liquid::button(Button::new(id), kind, p, cx)
                    .h(px(crate::tokens::even_device_height(30.)))
                    .w_full()
                    .rounded(crate::tokens::RADIUS_CONTROL)
                    .accessibility_label(tip.clone())
                    .tooltip(tip)
                    .disabled(here.is_none())
                    .child(super::interface::button_text(verb))
                    .on_click(cx.listener(move |this, _, window, cx| this.shelf_to_here(moving, window, cx))),
            )
        };
        card = card
            .on_drag(drag, |drag, offset, _, cx| super::drag_preview::near_cursor(drag.clone(), offset, cx))
            .child(
                div()
                    .h(px(24.))
                    .mb(px(6.))
                    .pl(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(crate::tokens::TEXT_BODY)
                    .line_height(px(18.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Shelf"))
                    .child(div().flex_1().text_color(p.muted).child(count.to_string()))
                    .child(
                        icon_button("shelf-clear".into(), "Clear the shelf".into(), Glyph::Close, true).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.shelf.clear();
                                cx.notify();
                            }),
                        ),
                    ),
            );
        for path in shelf.iter().take(SHOWN) {
            let name = path
                .file_name()
                .map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
            let folder = path.is_dir();
            let key = path.to_string_lossy().to_lowercase();
            card = card.child(
                div()
                    .id(SharedString::from(format!("shelf-item-{key}")))
                    .group("shelf-item")
                    .h(px(32.))
                    .flex_shrink_0()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(crate::tokens::RADIUS_ROW)
                    .hover(move |s| s.bg(p.hover))
                    .text_size(crate::tokens::TEXT_BODY)
                    .text_color(p.text)
                    .child(
                        img(crate::icons::type_icon(path, folder)
                            .unwrap_or_else(|| self.atlas.get(crate::icons::kind(path, folder))))
                        .size(px(18.))
                        .flex_shrink_0()
                        .object_fit(ObjectFit::Contain),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .child(
                        div().invisible().group_hover("shelf-item", |d| d.visible()).child(
                            icon_button(
                                SharedString::from(format!("shelf-remove-{key}")),
                                format!("Take {name} off the shelf"),
                                Glyph::Close,
                                true,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.shelf.retain(|p| p.to_string_lossy().to_lowercase() != key);
                                cx.notify();
                            })),
                        ),
                    ),
            );
        }
        if count > SHOWN {
            card = card.child(
                div()
                    .h(px(26.))
                    .pl(px(32.))
                    .flex()
                    .items_center()
                    .text_size(crate::tokens::TEXT_SMALL)
                    .text_color(p.muted)
                    .child(format!("{} more", count - SHOWN)),
            );
        }
        card = card.child(
            div()
                .mt(px(10.))
                .flex()
                .gap(px(8.))
                .child(action("shelf-copy", false, cx))
                .child(action("shelf-move", true, cx)),
        );
        if fresh && shown.was != Look::Card {
            return Some(
                card.with_animation(key, crate::motion::enter(), |el, t| el.opacity(t)).into_any_element(),
            );
        }
        Some(card.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::add_to;
    use std::path::PathBuf;

    #[test]
    fn the_shelf_keeps_each_item_once() {
        let mut shelf = vec![PathBuf::from(r"C:\a\one.txt")];
        let added = add_to(
            &mut shelf,
            &[PathBuf::from(r"c:\A\ONE.txt"), PathBuf::from(r"D:\two.png"), PathBuf::from(r"D:\two.png")],
        );
        assert_eq!(added, 1);
        assert_eq!(shelf.len(), 2);
    }
}
