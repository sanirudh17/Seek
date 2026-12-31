//! What can be done with several selected files. The information panel shows
//! the actions in its tray under the list of selected items; with the panel closed, the
//! footer's count opens the same ones as a menu. Nothing floats over the files.
use super::*;
use super::daily::Action;
use crate::appearance::Palette;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

/// The actions, in the order both places show them.
const ACTIONS: [(&str, &str, &str, Action); 5] = [
    ("selection-copy", "menu/copy.svg", "Copy", Action::Copy),
    ("selection-cut", "menu/cut.svg", "Cut", Action::Cut),
    ("selection-rename", "menu/rename.svg", "Rename", Action::BatchRename),
    ("selection-group", "menu/new-group.svg", "New folder", Action::GroupSelection),
    ("selection-compress", "menu/compress.svg", "Compress", Action::Compress),
];

/// The paths, if there are any and each one `fits`. A tool that could work on
/// only part of a selection isn't offered for it.
pub(super) fn all_fit(paths: Vec<PathBuf>, fits: impl Fn(&std::path::Path) -> bool) -> Vec<PathBuf> {
    if paths.iter().all(|path| fits(path)) { paths } else { vec![] }
}

impl Seek {
    pub(super) fn several_selected(&self, cx: &App) -> bool {
        self.table.read(cx).delegate().selected_many.len() > 1
    }

    /// How many files are selected when each one `fits`, else none. Asked on
    /// every redraw, so it copies nothing and stops at the first that doesn't.
    pub(super) fn count_all_fit(&self, fits: impl Fn(&std::path::Path) -> bool, cx: &App) -> usize {
        let chosen = &self.table.read(cx).delegate().selected_many;
        if chosen.is_empty() {
            return usize::from(self.selected(cx).is_some_and(|row| fits(&row.file.path)));
        }
        if chosen.iter().all(|path| fits(path)) { chosen.len() } else { 0 }
    }

    pub(super) fn clear_selected_files(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.clear_selection(cx);
            let data = table.delegate_mut();
            data.selected_many.clear();
            data.selection = None;
            data.selection_anchor = None;
            data.drag_paths = Arc::new(vec![]);
            table.refresh(cx);
        });
        self.refresh_preview(cx);
        cx.notify();
    }

    /// The information panel's actions for several files, in the same tray as
    /// one file's.
    pub(super) fn selection_actions(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        use super::inspector_view::{tray, tray_button};
        // One file operation at a time, as in the menus.
        let working = self.files_pending != 0;
        let mut row = tray(p);
        for (id, icon, label, action) in ACTIONS {
            row = row.child(
                tray_button(id, icon, label, p)
                    .disabled(working && !matches!(action, Action::Copy))
                    .on_click(cx.listener(move |this, _, window, cx| this.file_action(action, None, window, cx))),
            );
        }
        row.child(
            tray_button("selection-shelf", "icons/inbox.svg", "Add to shelf", p)
                .on_click(cx.listener(|this, _, _, cx| this.add_selection_to_shelf(cx))),
        )
        .child(
            tray_button("selection-recycle", "icons/trash.svg", "Move to Recycle Bin", p)
                .disabled(working)
                .on_click(cx.listener(|this, _, window, cx| this.file_action(Action::Recycle, None, window, cx))),
        )
        .into_any_element()
    }

    /// The footer's "12 selected" while the panel is closed: a menu of the
    /// same actions, opening upward.
    pub(super) fn selection_menu(&self, count: usize, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity().downgrade();
        let working = self.files_pending != 0;
        let pictures = self.count_all_fit(crate::image_tools::readable, cx) > 0;
        let pdfs = self.count_all_fit(crate::pdf_tools::readable, cx);
        let label = format!("{} selected", super::interface::thousands(count));
        crate::liquid::button(Button::new("selection-menu"), crate::liquid::Pane::Plain, p, cx)
            .h(px(crate::tokens::even_device_height(22.)))
            .px(px(9.))
            .py_0()
            .rounded(px(7.))
            .accessibility_label(label.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(11.5))
                    .line_height(px(14.))
                    .child(label)
                    .child(
                        Icon::new(gpui_component_assets::IconName::ChevronUp)
                            .size(px(11.))
                            .text_color(p.muted),
                    ),
            )
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, _| {
                let run = |item: PopupMenuItem, act: fn(&mut Seek, &mut Window, &mut Context<Seek>)| {
                    let owner = owner.clone();
                    item.on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| act(this, window, cx));
                    })
                };
                let mut menu = super::daily::menu_style(menu, window);
                if pictures {
                    menu = super::image_tools_view::image_tools_items(menu, &owner, window).separator();
                }
                if pdfs > 0 {
                    menu = super::pdf_tools_view::pdf_tools_items(menu, &owner, pdfs > 1, window).separator();
                }
                for (_, icon, label, action) in ACTIONS {
                    let owner = owner.clone();
                    menu = menu.item(
                        super::daily::icon_item(label, icon)
                            .disabled(working && !matches!(action, Action::Copy))
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| this.file_action(action, None, window, cx));
                            }),
                    );
                }
                menu.item(run(super::daily::icon_item("Add to shelf", "icons/inbox.svg"), |this, _, cx| {
                    this.add_selection_to_shelf(cx)
                }))
                .separator()
                .item(run(
                    super::daily::icon_item("Move to Recycle Bin", "icons/trash.svg").disabled(working),
                    |this, window, cx| this.file_action(Action::Recycle, None, window, cx),
                ))
                .item(run(super::daily::icon_item("Clear selection", "icons/close.svg"), |this, _, cx| {
                    this.clear_selected_files(cx)
                }))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::all_fit;
    use std::path::PathBuf;

    /// PDF tools and Image tools are for a selection of only PDFs or pictures.
    #[test]
    fn a_tool_is_offered_only_when_every_file_fits_it() {
        let of = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let pdf = crate::pdf_tools::readable;
        assert_eq!(all_fit(of(&["a.pdf", "b.PDF"]), pdf).len(), 2);
        assert!(all_fit(of(&["a.pdf", "setup.exe"]), pdf).is_empty());
        assert!(all_fit(of(&["a.pdf", "b.png"]), pdf).is_empty());
        assert!(all_fit(vec![], pdf).is_empty());
        let picture = crate::image_tools::readable;
        assert_eq!(all_fit(of(&["a.png", "b.jpg"]), picture).len(), 2);
        assert!(all_fit(of(&["a.png", "setup.exe"]), picture).is_empty());
    }
}
