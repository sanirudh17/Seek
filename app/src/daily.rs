use super::*;
use crate::file_ops::Operation;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};

#[derive(Clone, Debug)]
pub(super) enum OpToast {
    Text(String),
    /// Shown with an Undo button, which reverses the operation.
    Undoable(String),
    Paste,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    CancelOperations,
    PauseOperations,
    /// A question about the selected files (ask_view.rs).
    Ask,
    SaveSearch,
    Shortcuts,
    History,
    ReportBug,
    Extract,
    Compress,
    Download,
    UndoRename,
    RedoRename,
    PutBack,
    Open,
    QuickLook,
    DocumentPane,
    OpenWith,
    ShowInFolder,
    Reveal,
    Share,
    Copy,
    Cut,
    Paste,
    Path,
    Name,
    Rename,
    Recycle,
    DeletePermanently,
    NewFolder,
    GroupSelection,
    BatchRename,
    Properties,
    /// The full Windows menu for the selection ("Show more options").
    MoreOptions,
    /// The full Windows menu for the folder's empty space.
    FolderMoreOptions,
    Organize,
    NewFile,
    SuggestNames,
    AddToSidebar,
    /// The programs holding the selection open (unlock.rs).
    Unlock,
    /// Windows Terminal in the folder (terminal.rs).
    OpenIn(crate::terminal::Tool),
}
pub(super) struct Edit {
    pub(super) batch: Option<super::batch_rename_view::State>,
    pub(super) input: Entity<InputState>,
    path: Option<PathBuf>,
    grouping: Vec<PathBuf>,
    /// Creating an empty file rather than a folder.
    file: bool,
    pub(super) pending: bool,
    pub(super) error: Option<String>,
    _subscription: Subscription,
    folder: PathBuf,
    pub(super) root_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) save_focus: FocusHandle,
}
#[derive(Clone)]
pub(super) struct FilesDrag {
    pub paths: Arc<Vec<PathBuf>>,
    pub label: String,
}
pub(super) fn drop_allowed(paths: &[PathBuf], folder: &std::path::Path) -> bool {
    !paths.is_empty()
        && paths.iter().all(|path| {
            let source = seek_engine::paths::internal(path);
            let target = seek_engine::paths::internal(folder);
            if seek_engine::paths::cmp_ci(&source, &target).is_eq() {
                return false;
            }
            if path.parent().is_some_and(|parent| {
                seek_engine::paths::cmp_ci(&seek_engine::paths::internal(parent), &target).is_eq()
            }) {
                return false;
            }
            !crate::file_changes::under_any(folder, std::slice::from_ref(path))
        })
}
impl Render for FilesDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::ActiveTheme;
        div()
            .h(crate::tokens::button_height())
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(6.))
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .text_size(px(13.))
            .child(
                Icon::new(if self.paths.len() > 1 {
                    gpui_component::IconName::Copy
                } else {
                    gpui_component::IconName::File
                })
                .size(px(13.)),
            )
            .child(div().max_w(px(220.)).truncate().child(self.label.clone()))
    }
}
pub(super) fn menu_style(menu: PopupMenu, window: &Window) -> PopupMenu {
    menu.scrollable(true)
        .scrollbar_visible(false)
        .item_height(crate::tokens::MENU_ROW)
        .max_h((window.viewport_size().height - px(24.)).max(px(120.)))
}
/// Shows Windows' menu for `target` (with the selection it belongs to) when
/// the setting asks for it, flipped by Shift. Returns whether it did.
pub(super) fn windows_menu_instead(
    owner: &WeakEntity<Seek>,
    target: &std::path::Path,
    window: &gpui::Window,
    cx: &App,
) -> bool {
    let Some(view) = owner.upgrade() else {
        return false;
    };
    let this = view.read(cx);
    if this.preferences.windows_context_menu == window.modifiers().shift {
        return false;
    }
    let selected = &this.table.read(cx).delegate().selected_many;
    let paths = if selected.contains(target) {
        selected.iter().cloned().collect()
    } else {
        vec![target.to_path_buf()]
    };
    crate::shell_menu::show(crate::shell_menu::Target::Items(paths), window.modifiers().shift);
    true
}

pub(super) fn actions_menu(
    menu: PopupMenu,
    owner: WeakEntity<Seek>,
    target: Option<PathBuf>,
    target_is_folder: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    actions_menu_selection(menu, owner, target, target_is_folder, None, window, cx)
}
/// A file's menu, laid out like Windows 11's: the everyday commands with
/// their icons and shortcuts, the rest under More, and Windows' own full
/// menu last.
pub(super) fn actions_menu_selection(
    mut menu: PopupMenu,
    owner: WeakEntity<Seek>,
    target: Option<PathBuf>,
    target_is_folder: bool,
    selection: Option<Vec<PathBuf>>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    // Show in folder only helps for an item found somewhere else (a search,
    // All locations); in its own folder it would only reopen the same list.
    let here = owner.upgrade().and_then(|view| view.read(cx).scope.clone());
    let (selected, destination) = owner
        .upgrade()
        .map(|view| {
            let this = view.read(cx);
            // A row menu is built while TableState is borrowed by its delegate.
            // Do not read that entity again until a menu action is invoked.
            if target.is_some() {
                (true, target_is_folder || this.scope.is_some())
            } else {
                (
                    this.selected(cx).is_some(),
                    this.destination(None, cx).is_some(),
                )
            }
        })
        .unwrap_or_default();
    // Row delegates supply a snapshot, so this does not borrow TableState
    // while the table's context-menu callback is already using it.
    let multiple = selection.as_ref().is_some_and(|paths| paths.len() > 1);
    // Windows' menu for the same items starts building now, so Show more
    // options opens at once.
    let menu_items = selection
        .clone()
        .filter(|paths| !paths.is_empty())
        .or_else(|| target.clone().map(|path| vec![path]));
    if let Some(paths) = menu_items {
        crate::shell_menu::prepare(crate::shell_menu::Target::Items(paths));
    }
    let archive = target.as_ref().is_some_and(|p| crate::archive::extractable(p));
    let cloud = target.as_ref().is_some_and(|p| crate::cloud::is_placeholder(p));
    let act = |item: PopupMenuItem, action: Action, enabled: bool| {
        let owner = owner.clone();
        let target = target.clone();
        item.disabled(!enabled).on_click(move |_, window, cx| {
            let _ = owner.update(cx, |this, cx| this.file_action(action, target.clone(), window, cx));
        })
    };
    // What people reach for most, side by side at the top.
    if selected {
        let owner = owner.clone();
        let target = target.clone();
        menu = menu
            .item(
                PopupMenuItem::element(move |_, cx| quick_row(owner.clone(), target.clone(), multiple, cx))
                    .accessibility_label("Cut, copy, rename or delete")
                    .disabled(true),
            )
            .separator();
    }
    let open_icon = if target_is_folder { "menu/open-folder.svg" } else { "menu/open-file.svg" };
    menu = menu.item(act(keyed("Open", "Enter").icon(icon(open_icon)), Action::Open, selected));
    if target_is_folder {
        let tab_owner = owner.clone();
        let tab_target = target.clone();
        menu = menu.item(keyed("Open in new tab", "").icon(icon("menu/new.svg")).on_click(
            move |_, window, cx| {
                let _ = tab_owner.update(cx, |this, cx| this.new_tab(tab_target.clone(), window, cx));
            },
        ));
        let pane_owner = owner.clone();
        let pane_target = target.clone();
        menu = menu.item(keyed("Open in new pane", "").icon(icon("menu/new-pane.svg")).on_click(
            move |_, window, cx| {
                let _ = pane_owner.update(cx, |this, cx| {
                    this.split_pane(crate::pane_layout::Axis::Horizontal, pane_target.clone(), window, cx);
                });
            },
        ));
    } else {
        menu = menu.item(act(
            keyed("Open with…", "").icon(icon("menu/open-with.svg")),
            Action::OpenWith,
            selected,
        ));
    }
    menu = menu
        .item(act(keyed("Quick Look", "Space").icon(icon("menu/quick-look.svg")), Action::QuickLook, selected))
        .item(act(keyed("Ask about it…", "").icon(icon("seek/ask.svg")), Action::Ask, selected))
        .separator()
        .item(act(keyed("Paste", "Ctrl+V").icon(icon("menu/paste.svg")), Action::Paste, destination))
        .item(act(keyed("Copy as path", "Ctrl+Shift+C").icon(icon("menu/copy-path.svg")), Action::Path, selected))
        .separator();
    if archive {
        menu = menu.item(act(keyed("Extract here", "").icon(icon("menu/extract.svg")), Action::Extract, selected));
    }
    menu = menu.item(act(
        keyed("Compress to ZIP", "").icon(icon("menu/compress.svg")),
        Action::Compress,
        selected,
    ));
    if cloud {
        menu = menu.item(act(
            keyed("Download from the cloud", "").icon(icon("menu/cloud-download.svg")),
            Action::Download,
            selected,
        ));
    }
    let more = {
        let owner = owner.clone();
        let target = target.clone();
        PopupMenu::build(window, cx, move |more, window, _| {
            let act = |item: PopupMenuItem, action: Action, enabled: bool| {
                let owner = owner.clone();
                let target = target.clone();
                item.disabled(!enabled).on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.file_action(action, target.clone(), window, cx));
                })
            };
            let in_folder = selected && target.as_ref().is_none_or(|p| p.parent().is_some());
            let elsewhere = target.as_ref().is_none_or(|p| p.parent() != here.as_deref());
            let mut more = menu_style(more, window).accessibility_label("More");
            if elsewhere {
                more = more.item(act(keyed("Show in folder", "Ctrl+Shift+O").icon(icon("menu/open-folder.svg")), Action::ShowInFolder, in_folder));
            }
            let mut more = more
                .item(act(keyed("Reveal in Explorer", "").icon(icon("icons/external-link.svg")), Action::Reveal, selected))
                .item(act(keyed("What's using this?", "").icon(icon("icons/monitor.svg")), Action::Unlock, selected));
            if !target_is_folder {
                more = more
                    .item(act(keyed("Open in document pane", "").icon(icon("menu/new-pane.svg")), Action::DocumentPane, selected))
                    .item(act(keyed("Suggest names…", "").icon(icon("seek/magic.svg")), Action::SuggestNames, selected));
            } else if !multiple {
                more = more
                    .item(act(keyed("Organize folder…", "").icon(icon("menu/organize.svg")), Action::Organize, selected))
                    .item(act(keyed("Add to sidebar", "").icon(icon("icons/star.svg")), Action::AddToSidebar, selected));
            }
            let commands = owner.clone();
            more.separator().item(keyed("More actions in Jump…", "").icon(icon("icons/command.svg")).on_click(move |_, window, cx| {
                let commands = commands.clone();
                window.defer(cx, move |window, cx| {
                    let _ = commands.update(cx, |this, cx| this.open_command_palette(window, cx));
                });
            }))
        })
    };
    menu.item(PopupMenuItem::submenu("More", more).icon(icon("menu/more.svg")))
        .separator()
        .item(act(keyed("Properties", "Alt+Enter").icon(icon("menu/properties.svg")), Action::Properties, selected))
        .separator()
        .item(act(
            keyed("Show more options", "").icon(icon("menu/more-options.svg")),
            Action::MoreOptions,
            selected,
        ))
}
/// Cut, Copy, Rename and Delete as one row of labelled buttons.
fn quick_row(owner: WeakEntity<Seek>, target: Option<PathBuf>, multiple: bool, cx: &App) -> gpui::Div {
    use gpui_component::ActiveTheme;
    let text = cx.theme().foreground;
    let rename = if multiple { Action::BatchRename } else { Action::Rename };
    // The menu keeps an icon's column free before a custom row (14 px and its
    // 12 px gap); this one starts at the menu's own edge, so its four buttons
    // share the whole width.
    div().flex().flex_1().ml(px(-26.)).min_w(px(262.)).gap(px(2.)).children(
        [
            ("quick-cut", "Cut", "Cut (Ctrl+X)", "menu/cut.svg", Action::Cut),
            ("quick-copy", "Copy", "Copy (Ctrl+C)", "menu/copy.svg", Action::Copy),
            ("quick-rename", "Rename", "Rename (F2)", "menu/rename.svg", rename),
            ("quick-delete", "Delete", "Delete (Del)", "menu/delete.svg", Action::Recycle),
        ]
        .map(|(id, label, hint, path, action)| {
            let owner = owner.clone();
            let target = target.clone();
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .flex_1()
                .h(px(48.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .rounded(crate::tokens::RADIUS_ROW)
                .cursor_pointer()
                .text_color(text)
                .text_size(px(11.))
                .line_height(px(14.))
                .hover(move |s| s.bg(text.opacity(0.08)))
                .child(icon(path).text_color(text))
                .child(label)
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(hint).build(window, cx))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    // Close the menu first, so a dialog the action opens
                    // keeps the focus.
                    window.dispatch_action(Box::new(gpui_base::actions::Cancel), cx);
                    let owner = owner.clone();
                    let target = target.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = owner.update(cx, |this, cx| this.file_action(action, target, window, cx));
                    });
                })
        }),
    )
}
/// A sidebar place's menu (a favourite, a drive, a tab): what suits a place
/// you go to, not the file commands. It opens in Seek, a new tab or a new
/// pane; copies its path; shows its Properties or Windows' own menu. The
/// caller adds the place's own items (remove, hide, new group) after it.
pub(super) fn place_menu(menu: PopupMenu, owner: WeakEntity<Seek>, path: PathBuf, window: &mut Window) -> PopupMenu {
    let go = |item: PopupMenuItem, run: fn(&mut Seek, PathBuf, &mut Window, &mut Context<Seek>)| {
        let owner = owner.clone();
        let path = path.clone();
        item.on_click(move |_, window, cx| {
            let path = path.clone();
            let _ = owner.update(cx, |this, cx| run(this, path, window, cx));
        })
    };
    menu_style(menu, window)
        .item(go(keyed("Open", "").icon(icon("menu/open-folder.svg")), |this, path, window, cx| {
            this.scope_to(Some(path), window, cx)
        }))
        .item(go(keyed("Open in new tab", "").icon(icon("menu/new-tab.svg")), |this, path, window, cx| {
            this.new_tab(Some(path), window, cx)
        }))
        .item(go(keyed("Open in new pane", "").icon(icon("menu/new-pane.svg")), |this, path, window, cx| {
            this.split_pane(crate::pane_layout::Axis::Horizontal, Some(path), window, cx)
        }))
        .separator()
        .item(go(keyed("Copy as path", "").icon(icon("menu/copy-path.svg")), |this, path, window, cx| {
            this.file_action(Action::Path, Some(path), window, cx)
        }))
        .item(go(keyed("Properties", "").icon(icon("menu/properties.svg")), |this, path, window, cx| {
            this.file_action(Action::Properties, Some(path), window, cx)
        }))
        .item(go(keyed("Show more options", "").icon(icon("menu/more-options.svg")), |this, path, window, cx| {
            this.file_action(Action::MoreOptions, Some(path), window, cx)
        }))
}
/// A menu row with its icon, for the sidebar's own items.
pub(super) fn icon_item(label: &'static str, path: &'static str) -> PopupMenuItem {
    keyed(label, "").icon(icon(path))
}
/// What the empty-space menu shows, read before it is built: list menus open
/// while the table is borrowed, so the menu must not read the table itself.
#[derive(Clone)]
pub(super) struct Background {
    pub folder: Option<PathBuf>,
    pub view: View,
    pub sort: Option<(usize, gpui_component::table::ColumnSort)>,
    pub hidden: bool,
}
/// The New folder and Rename box's labels.
fn edit_button_text(label: &'static str) -> gpui::Div {
    interface::button_text(label)
}
pub(super) fn icon(path: &'static str) -> gpui_component::Icon {
    // Windows 11's menu icons are 16 px.
    gpui_component::Icon::empty().path(path).size(px(16.))
}
/// A menu row with its shortcut aligned on the right, as Windows shows them.
pub(super) fn keyed(label: &'static str, keys: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        use gpui_component::ActiveTheme;
        div()
            .flex()
            .flex_1()
            .min_w(px(176.))
            .items_center()
            .gap_6()
            .child(div().flex_1().child(label))
            .when(!keys.is_empty(), |row| {
                row.child(
                    div()
                        .text_size(crate::tokens::TEXT_CAPTION + px(1.))
                        .text_color(cx.theme().muted_foreground)
                        .child(keys),
                )
            })
    })
    .accessibility_label(label)
}
/// Right-click on empty space in a folder, like Windows 11's: paste, the
/// view and sort, new items, properties, and Windows' own full menu.
pub(super) fn background_menu(
    mut menu: PopupMenu,
    owner: WeakEntity<Seek>,
    state: Background,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    use gpui_component::table::ColumnSort;
    // The Windows menu instead when the setting asks for it (Shift flips it).
    let windows = owner
        .upgrade()
        .is_some_and(|view| view.read(cx).preferences.windows_context_menu != window.modifiers().shift);
    if windows && let Some(folder) = state.folder.clone().filter(|folder| folder.is_dir()) {
        crate::shell_menu::show(crate::shell_menu::Target::Background(folder), window.modifiers().shift);
        return menu.handled();
    }
    if let Some(folder) = state.folder.clone() {
        crate::shell_menu::prepare(crate::shell_menu::Target::Background(folder));
    }
    let has_folder = state.folder.is_some();
    let act = {
        let owner = owner.clone();
        let folder = state.folder.clone();
        move |item: PopupMenuItem, action: Action, enabled: bool| {
            let owner = owner.clone();
            let folder = folder.clone();
            item.disabled(!enabled).on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.file_action(action, folder.clone(), window, cx));
            })
        }
    };
    menu = menu
        .item(act(keyed("Paste", "Ctrl+V").icon(icon("menu/paste.svg")), Action::Paste, has_folder))
        .separator();
    let view = {
        let owner = owner.clone();
        let current = state.view;
        PopupMenu::build(window, cx, move |view_menu, window, _| {
            let mut view_menu = menu_style(view_menu, window).accessibility_label("View");
            for (label, keys, view) in [
                ("List", "Ctrl+1", View::List),
                ("Icons", "Ctrl+2", View::Icons),
                ("Gallery", "Ctrl+3", View::Gallery),
                ("Columns", "Ctrl+4", View::Columns),
                ("Photos", "Ctrl+5", View::Photos),
            ] {
                let owner = owner.clone();
                view_menu = view_menu.item(keyed(label, keys).checked(current == view).on_click(
                    move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.set_view(view, cx);
                            this.save_preferences(window, cx);
                        });
                    },
                ));
            }
            let options_owner = owner.clone();
            view_menu.separator().item(keyed("Icon view options…", "Ctrl+J").on_click(
                move |_, window, cx| {
                    let _ = options_owner.update(cx, |this, cx| this.toggle_icon_options(window, cx));
                },
            ))
        })
    };
    let sort = {
        let owner = owner.clone();
        let current = state.sort;
        PopupMenu::build(window, cx, move |sort_menu, window, _| {
            let mut sort_menu = menu_style(sort_menu, window).accessibility_label("Sort by");
            for (label, column, default_direction) in [
                ("Name", 0, ColumnSort::Ascending),
                ("Date modified", 1, ColumnSort::Descending),
                ("Size", 2, ColumnSort::Descending),
                ("Type", 3, ColumnSort::Ascending),
            ] {
                let owner = owner.clone();
                let next_direction = match current {
                    Some((c, ColumnSort::Descending)) if c == column => ColumnSort::Ascending,
                    Some((c, ColumnSort::Ascending)) if c == column => ColumnSort::Descending,
                    _ => default_direction,
                };
                sort_menu = sort_menu.item(
                    keyed(label, "")
                        .checked(current.is_some_and(|(c, _)| c == column))
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.sort_by(column, next_direction, window, cx));
                        }),
                );
            }
            sort_menu
        })
    };
    let new = {
        let act = act.clone();
        PopupMenu::build(window, cx, move |new_menu, window, _| {
            menu_style(new_menu, window)
                .accessibility_label("New")
                .item(act(keyed("Folder", "Ctrl+Shift+N").icon(icon("menu/new-folder.svg")), Action::NewFolder, has_folder))
                .item(act(keyed("File", "").icon(icon("menu/new-file.svg")), Action::NewFile, has_folder))
        })
    };
    let hidden_owner = owner.clone();
    menu.item(PopupMenuItem::submenu("View", view).icon(icon("menu/view.svg")))
        .item(PopupMenuItem::submenu("Sort by", sort).icon(icon("menu/sort.svg")))
        .item(
            // The row says what it will do: a checkmark beside an icon
            // didn't show, so both states read "Show hidden files".
            if state.hidden {
                keyed("Hide hidden files", "Ctrl+H").icon(icon("menu/hide.svg"))
            } else {
                keyed("Show hidden files", "Ctrl+H").icon(icon("menu/quick-look.svg"))
            }
                .on_click(move |_, window, cx| {
                    let _ = hidden_owner.update(cx, |this, cx| this.toggle_hidden(window, cx));
                }),
        )
        .separator()
        .item(PopupMenuItem::submenu("New", new).icon(icon("menu/new.svg")).disabled(!has_folder))
        .item(act(keyed("Organize folder…", "").icon(icon("menu/organize.svg")), Action::Organize, has_folder))
        .separator()
        .item(act(keyed("Properties", "Alt+Enter").icon(icon("menu/properties.svg")), Action::Properties, has_folder))
        .separator()
        .item(act(
            keyed("Show more options", "").icon(icon("menu/more-options.svg")),
            Action::FolderMoreOptions,
            has_folder,
        ))
}
pub(super) fn kind_menu(mut menu: PopupMenu, owner: WeakEntity<Seek>) -> PopupMenu {
    menu = menu
        .min_w(px(144.))
        .max_w(px(180.))
        .scrollbar_visible(false)
        .item_height(px(28.));
    for kind in crate::kinds::Kind::ALL {
        let owner = owner.clone();
        menu = menu.item(
            PopupMenuItem::new(kind.label()).on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.choose_kind(kind.filter(), false, window, cx)
                });
            }),
        );
    }
    menu
}
impl Seek {
    pub(super) fn show_content_failures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::WindowExt;
        let failures = self.content_failures.clone();
        let p = crate::appearance::palette(&self.preferences, cx);
        let mut background = p.sheet;
        background.a = 1.;
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Unreadable files")
                .w(px(560.))
                .bg(background)
                .text_color(p.text)
                .child(
                    div()
                        .id("unreadable-file-list")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .children(failures.iter().map(|failure| {
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(failure.path.to_string_lossy().to_string())
                                .child(div().text_size(px(12.)).text_color(p.muted).child(format!(
                                    "After {} attempt(s): {}",
                                    failure.attempts, failure.error
                                )))
                        })),
                )
        });
    }
    fn destination(&self, target: Option<&PathBuf>, cx: &App) -> Option<PathBuf> {
        if let Some(path) = target
            && self
                .table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .any(|r| r.file.path == *path && r.file.kind & 3 == seek_engine::walk::KIND_DIR)
        {
            return Some(path.clone());
        }
        if let Some(scope) = &self.scope {
            return Some(scope.clone());
        }
        let path = target.cloned().or_else(|| {
            self.selected(cx)
                .filter(|r| r.file.kind & 3 == seek_engine::walk::KIND_DIR)
                .map(|r| r.file.path.clone())
        });
        path.filter(|p| {
            self.table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .any(|r| r.file.path == *p && r.file.kind & 3 == seek_engine::walk::KIND_DIR)
        })
    }
    /// Extract a ZIP beside itself, or compress the selection into a new
    /// ZIP, off the interface thread. Neither replaces anything existing.
    fn archive_job(
        &mut self,
        compress: bool,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if paths.iter().any(|p| crate::archive::inside(p)) {
            self.message = Some(crate::file_ops::READ_ONLY_ARCHIVE.into());
            cx.notify();
            return;
        }
        self.message = Some(if compress { "Compressing…" } else { "Extracting…" }.into());
        cx.notify();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let job = cx.background_executor().spawn(async move {
            if compress {
                crate::archive::compress(&paths, &cancel).map(|(zip, count)| {
                    (
                        zip.clone(),
                        format!(
                            "Compressed {count} item{} into {}",
                            if count == 1 { "" } else { "s" },
                            zip.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        None,
                    )
                })
            } else {
                crate::archive::extract(&paths[0], &cancel).map(|done| {
                    let skipped = (done.skipped > 0).then(|| {
                        format!(
                            "{} item{} skipped: unsafe names or links",
                            done.skipped,
                            if done.skipped == 1 { "" } else { "s" }
                        )
                    });
                    (
                        done.folder.clone(),
                        format!(
                            "Extracted {} file{} to {}",
                            done.files,
                            if done.files == 1 { "" } else { "s" },
                            done.folder.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        skipped,
                    )
                })
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((made, text, note)) => {
                        this.message = note;
                        if let Some(parent) = made.parent() {
                            let _ = this
                                .backend
                                .tx
                                .send(Command::RefreshParents(vec![parent.to_path_buf()]));
                        }
                        this.show_toast(text, false, window, cx);
                    }
                    Err(error) => this.message = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn file_action(
        &mut self,
        action: Action,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(action, Action::CancelOperations) {
            self.cancel_file_operations(cx);
            return;
        }
        if matches!(action, Action::PauseOperations) {
            if let Some(paused) = self.transfer_paused() {
                self.pause_transfer(!paused, cx);
            }
            return;
        }
        if self.history_open
            || self.edit.is_some()
            || self.command_palette.is_some()
            || self.settings
            || self.permanent_delete.is_some()
            || self.organize.is_some()
        {
            return;
        }
        if let Action::OpenIn(tool) = action {
            // The folder itself, a file's folder, or the folder on screen.
            let folder = target
                .or_else(|| self.selected(cx).map(|r| r.file.path.clone()))
                .map(|p| if p.is_dir() { p } else { p.parent().map(PathBuf::from).unwrap_or(p) })
                .filter(|p| p.is_dir())
                .or_else(|| self.scope.clone());
            if let Some(folder) = folder
                && let Err(error) = crate::terminal::open(tool, folder)
            {
                self.message = Some(error);
                cx.notify();
            }
            return;
        }
        if matches!(action, Action::AddToSidebar) {
            let folder = target
                .or_else(|| self.selected(cx).map(|r| r.file.path.clone()))
                .filter(|path| path.is_dir());
            if let Some(folder) = folder {
                self.pin_folder_to_sidebar(folder, window, cx);
            }
            return;
        }
        if matches!(action, Action::Ask) {
            self.open_ask(target, window, cx);
            return;
        }
        if matches!(action, Action::Organize) {
            let folder = target.filter(|path| path.is_dir());
            self.open_organize(folder, window, cx);
            return;
        }
        if matches!(action, Action::MoreOptions) {
            let paths = self.command_selection(target.as_ref(), cx);
            if !paths.is_empty() {
                crate::shell_menu::show_more(crate::shell_menu::Target::Items(paths));
            }
            return;
        }
        if matches!(action, Action::FolderMoreOptions) {
            if let Some(folder) = target.filter(|path| path.is_dir()) {
                crate::shell_menu::show_more(crate::shell_menu::Target::Background(folder));
            }
            return;
        }
        if matches!(action, Action::SaveSearch) {
            self.save_current_search(cx);
            return;
        }
        if matches!(action, Action::Download) {
            let paths: Vec<PathBuf> = self
                .command_selection(target.as_ref(), cx)
                .into_iter()
                .filter(|p| crate::cloud::is_placeholder(p))
                .collect();
            if paths.is_empty() {
                return;
            }
            self.message = Some("Downloading…".into());
            let job = cx.background_executor().spawn(async move {
                let mut failed = None;
                let mut done = 0;
                for path in &paths {
                    match crate::cloud::download(path) {
                        Ok(()) => done += 1,
                        Err(error) => failed = Some(error),
                    }
                }
                (done, failed, paths)
            });
            cx.spawn_in(window, async move |this, cx| {
                let (done, failed, paths) = job.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.message = failed;
                    let parents: Vec<PathBuf> =
                        paths.iter().filter_map(|p| p.parent().map(PathBuf::from)).collect();
                    let _ = this.backend.tx.send(Command::RefreshParents(parents));
                    if done > 0 {
                        this.show_toast(
                            format!("Downloaded {done} file{}", if done == 1 { "" } else { "s" }),
                            false,
                            window,
                            cx,
                        );
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        if matches!(action, Action::Extract | Action::Compress) {
            let paths = self.command_selection(target.as_ref(), cx);
            self.archive_job(matches!(action, Action::Compress), paths, window, cx);
            return;
        }
        if matches!(action, Action::ReportBug) {
            self.report_bug(cx);
            return;
        }
        if matches!(action, Action::Shortcuts) {
            self.open_shortcuts(window, cx);
            return;
        }
        self.suggestions = None;
        if matches!(action, Action::PutBack) {
            if let Some(job) = self
                .operation_history
                .as_ref()
                .ok()
                .and_then(|history| history.latest_put_back())
            {
                self.put_back_job(job, window, cx);
            }
            return;
        }
        if matches!(action, Action::History) {
            self.open_operation_history(window, cx);
            return;
        }
        if matches!(action, Action::UndoRename | Action::RedoRename) {
            let redo = matches!(action, Action::RedoRename);
            self.reverse_file_operation(redo, window, cx);
            return;
        }
        if matches!(action, Action::QuickLook) {
            self.open_quick_look(target, window, cx);
            return;
        }
        if matches!(action, Action::ShowInFolder) {
            let path = target.or_else(|| self.selected(cx).map(|row| row.file.path.clone()));
            if let Some(path) = path {
                self.show_in_folder(path, window, cx);
            }
            return;
        }
        if matches!(action, Action::DocumentPane) {
            let path = target.or_else(|| self.selected(cx).map(|row| row.file.path.clone()));
            if let Some(path) = path {
                self.open_document_pane(path, window, cx);
            }
            return;
        }
        let path = target
            .clone()
            .or_else(|| self.selected(cx).map(|r| r.file.path.clone()));
        let selected_paths = {
            let data = self.table.read(cx).delegate();
            if !data.selected_many.is_empty()
                && target
                    .as_ref()
                    .is_none_or(|p| data.selected_many.contains(p))
            {
                data.rows
                    .iter()
                    .filter(|r| data.selected_many.contains(&r.file.path))
                    .map(|r| r.file.path.clone())
                    .collect::<Vec<_>>()
            } else {
                // A keyboard caret is not a selection (Ctrl+arrow, or the last
                // Ctrl+click deselecting an item). Context-menu targets remain explicit.
                target.clone().into_iter().collect()
            }
        };
        if selected_paths.is_empty()
            && matches!(
                action,
                Action::DeletePermanently
                    | Action::Recycle
                    | Action::Copy
                    | Action::Cut
                    | Action::Rename
                    | Action::GroupSelection
                    | Action::BatchRename
                    | Action::SuggestNames
            )
        {
            return;
        }
        if matches!(action, Action::Share) {
            let paths = if selected_paths.is_empty() {
                path.clone().into_iter().collect()
            } else {
                selected_paths
            };
            if paths.is_empty() {
                return;
            }
            let Some(hwnd) = crate::instance::hwnd(window) else {
                return;
            };
            // Revoke any previous per-window handler before installing a new selection.
            self.share = None;
            match crate::native_share::Session::show(paths, windows::Win32::Foundation::HWND(hwnd))
            {
                Ok(session) => self.share = Some(session),
                Err(error) => self.message = Some(format!("Cannot open Windows Share: {error}")),
            }
            cx.notify();
            return;
        }
        let folder = self.destination(target.as_ref(), cx);
        if matches!(action, Action::Unlock) {
            use gpui_component::WindowExt;
            if !selected_paths.is_empty() && !window.has_active_dialog(cx) {
                self.open_unlock(selected_paths, window, cx);
            }
            return;
        }
        if matches!(action, Action::DeletePermanently) {
            use gpui_component::WindowExt;
            if selected_paths.is_empty() || window.has_active_dialog(cx) {
                return;
            }
            let cancel = cx.focus_handle();
            let delete = cx.focus_handle();
            self.permanent_delete = Some(super::permanent_delete::Confirmation {
                paths: selected_paths,
                empty_recycle_bin: None,
                root: cx.focus_handle(),
                cancel: cancel.clone(),
                delete: delete.clone(),
                restore: window.focused(cx),
            });
            window.focus(&delete, cx);
            cx.notify();
            let owner = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if let Some(confirm) = &this.permanent_delete {
                        window.focus(&confirm.delete, cx);
                    }
                });
            });
            return;
        }
        if matches!(
            action,
            Action::Rename
                | Action::NewFolder
                | Action::NewFile
                | Action::GroupSelection
                | Action::BatchRename
                | Action::SuggestNames
        ) {
            if self.files_pending != 0 {
                self.message = Some("Wait for the current file operation to finish.".into());
                cx.notify();
                return;
            }
            let (path, folder, name) = if matches!(action, Action::Rename) {
                let Some(path) = path else {
                    return;
                };
                let folder = path.parent().unwrap_or(&path).to_path_buf();
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                (Some(path), folder, name)
            } else {
                let folder = if matches!(
                    action,
                    Action::GroupSelection | Action::BatchRename | Action::SuggestNames
                ) {
                    let Some(folder) = selected_paths
                        .first()
                        .and_then(|path| path.parent())
                        .map(std::path::Path::to_path_buf)
                    else {
                        return;
                    };
                    if selected_paths
                        .iter()
                        .any(|path| path.parent() != Some(folder.as_path()))
                    {
                        self.message =
                            Some("Select items from the same folder before grouping them.".into());
                        cx.notify();
                        return;
                    }
                    folder
                } else {
                    let Some(folder) = folder else {
                        return;
                    };
                    folder
                };
                (
                    None,
                    folder,
                    if matches!(action, Action::BatchRename | Action::SuggestNames) {
                        String::new()
                    } else if matches!(action, Action::NewFile) {
                        "New text document.txt".into()
                    } else {
                        "New folder".into()
                    },
                )
            };
            let is_file = matches!(action, Action::NewFile)
                || path.as_ref().is_some_and(|path| {
                    self.table
                        .read(cx)
                        .delegate()
                        .rows
                        .iter()
                        .any(|r| r.file.path == *path && r.file.kind & 3 == seek_engine::walk::KIND_FILE)
                });
            let name_part = is_file.then(|| name_end(&name)).flatten();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .context_menu(false)
                    .placeholder("File or folder name")
                    .default_value(name)
            });
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                // The name without its extension, as in Explorer, so typing
                // doesn't change what kind of file it is.
                match name_part {
                    Some(end) => input.set_selected_range(0..end, cx),
                    None => input.select_all(window, cx),
                }
            });
            let subscription = cx.subscribe(&input, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(edit) = &mut this.edit {
                        edit.error = None;
                    }
                    this.refresh_batch_preview(cx);
                    cx.notify();
                }
            });
            self.edit = Some(Edit {
                batch: None,
                file: matches!(action, Action::NewFile),
                grouping: if matches!(action, Action::GroupSelection) {
                    selected_paths.clone()
                } else {
                    vec![]
                },
                pending: false,
                error: None,
                _subscription: subscription,
                input,
                path,
                folder,
                root_focus: cx.focus_handle(),
                cancel_focus: cx.focus_handle(),
                save_focus: cx.focus_handle(),
            });
            if matches!(action, Action::BatchRename) {
                self.install_batch_rename(selected_paths, window, cx);
            } else if matches!(action, Action::SuggestNames) {
                self.install_batch_rename(selected_paths, window, cx);
                self.batch_suggest(window, cx);
            }
            cx.notify();
            return;
        }
        let op = match action {
            Action::Paste => {
                let Some(folder) = folder else {
                    self.message = Some("Open a folder before pasting files.".into());
                    cx.notify();
                    return;
                };
                Operation::Paste { folder }
            }
            action => {
                let Some(path) = path else {
                    return;
                };
                match action {
                    Action::Open | Action::Reveal => {
                        if matches!(action, Action::Open)
                            && self.table.read(cx).delegate().rows.iter().any(|r| {
                                r.file.path == path
                                    && r.file.kind & 3 == seek_engine::walk::KIND_DIR
                            })
                        {
                            self.scope_to(Some(path), window, cx);
                        } else {
                            self.backend.open(path, matches!(action, Action::Reveal));
                        }
                        return;
                    }
                    Action::Copy | Action::Cut => Operation::Clipboard {
                        paths: selected_paths,
                        cut: matches!(action, Action::Cut),
                    },
                    Action::Recycle => Operation::Recycle {
                        paths: selected_paths,
                    },
                    Action::QuickLook => return,
                    Action::OpenWith | Action::Properties => Operation::Dialog {
                        path,
                        properties: matches!(action, Action::Properties),
                    },
                    Action::Path | Action::Name => {
                        let paths = if selected_paths.is_empty() {
                            vec![path]
                        } else {
                            selected_paths
                        };
                        let count = paths.len();
                        let value = paths
                            .into_iter()
                            .map(|path| match action {
                                Action::Name => path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                                _ => path.to_string_lossy().into_owned(),
                            })
                            .collect::<Vec<_>>()
                            .join("\r\n");
                        cx.write_to_clipboard(ClipboardItem::new_string(value));
                        let label = match action {
                            Action::Name => {
                                if count == 1 {
                                    "Copied name".into()
                                } else {
                                    format!("Copied {count} names")
                                }
                            }
                            _ => {
                                if count == 1 {
                                    "Copied path".into()
                                } else {
                                    format!("Copied {count} paths")
                                }
                            }
                        };
                        self.show_quiet_toast(label, window, cx);
                        return;
                    }
                    _ => return,
                }
            }
        };
        self.run_file_op(op, window, cx);
    }
    pub(super) fn run_file_op(&mut self, op: Operation, window: &Window, cx: &mut Context<Self>) {
        let owner = self.next_op_owner.take();
        // Drives, the user's folders and Windows' known folders are never
        // moved, however the move was asked for: a drop, cut and paste, or
        // the shelf. They can still be copied.
        if let Operation::Move { paths, .. } = &op
            && let Some(kept) = crate::file_ops::kept_in_place(paths)
        {
            let name = kept
                .file_name()
                .map_or_else(|| kept.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
            let error = format!("{name} stays where it is. Copy it instead.");
            if let Some(job) = &owner {
                crate::mcp::owner::started(job, Some(error.clone()));
            }
            self.message = Some(error);
            cx.notify();
            return;
        }
        // What the operation works on, for "See what's using it" if it fails.
        let paths = match &op {
            Operation::Recycle { paths }
            | Operation::DeletePermanently { paths }
            | Operation::Move { paths, .. }
            | Operation::GroupSelection { paths, .. } => paths.clone(),
            Operation::Rename { path, .. } => vec![path.clone()],
            Operation::BatchRename { entries } => entries.iter().map(|(p, _)| p.clone()).collect(),
            _ => vec![],
        };
        let pending_toast = if owner.is_none() {
            self.toast_for_op(&op)
        } else {
            None
        };
        let verb = super::transfer_view::verb(&op);
        match self.files.send(
            op,
            crate::instance::hwnd(window).unwrap_or(std::ptr::null_mut()) as usize,
        ) {
            Ok(()) => {
                self.files_pending = self.files_pending.saturating_add(1);
                self.message = None;
                if let Some(job) = &owner {
                    crate::mcp::owner::started(job, None);
                }
                self.op_owners.push_back(owner);
                self.op_toasts.push_back(pending_toast);
                self.op_paths.push_back(paths);
                self.op_verbs.push_back(verb);
            }
            Err(error) => {
                if let Some(job) = &owner {
                    crate::mcp::owner::started(job, Some(error.clone()));
                }
                self.message = Some(error);
                self.history_loading = false;
            }
        }
        cx.notify();
    }

    fn toast_for_op(&self, op: &Operation) -> Option<OpToast> {
        let count_word = |n: usize| format!("{n} {}", if n == 1 { "item" } else { "items" });
        match op {
            Operation::Clipboard { paths, cut } => Some(OpToast::Text(format!(
                "{} {}",
                if *cut { "Cut" } else { "Copied" },
                count_word(paths.len())
            ))),
            Operation::Paste { .. } => Some(OpToast::Paste),
            Operation::UndoRename { redo } => Some(OpToast::Text(if *redo {
                "Redid rename".into()
            } else {
                "Undid rename".into()
            })),
            Operation::UndoBatchRename { redo } => Some(OpToast::Text(if *redo {
                "Redid batch rename".into()
            } else {
                "Undid batch rename".into()
            })),
            Operation::UndoCopy { redo } => Some(OpToast::Text(if *redo {
                "Redid copy".into()
            } else {
                "Undid copy".into()
            })),
            Operation::UndoMove { redo } => {
                let organized = !redo
                    && self
                        .operation_history
                        .as_ref()
                        .ok()
                        .and_then(|h| h.latest_action(None))
                        .is_some_and(|job| job.label == crate::file_ops::ORGANIZE_LABEL);
                Some(OpToast::Text(if *redo {
                    "Redid move".into()
                } else if organized {
                    "Undid organize".into()
                } else {
                    "Undid move".into()
                }))
            }
            Operation::BatchRename { entries } => Some(OpToast::Undoable(format!(
                "Renamed {}",
                count_word(entries.len())
            ))),
            Operation::RedoRecycle => Some(OpToast::Text("Redid recycle".into())),
            Operation::PutBack { .. } => {
                Some(OpToast::Text("Restored from Recycle Bin".into()))
            }
            _ => None,
        }
    }

    pub(super) fn finish_op_toast(
        &mut self,
        toast: OpToast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = match toast {
            OpToast::Text(text) => text,
            OpToast::Undoable(text) => {
                self.show_toast(text, true, window, cx);
                return;
            }
            OpToast::Paste => {
                let pasted = self
                    .operation_history
                    .as_ref()
                    .ok()
                    .and_then(|h| h.jobs.last())
                    .filter(|j| j.label == "Paste files")
                    .map(|j| {
                        j.outcomes
                            .iter()
                            .filter(|e| {
                                matches!(
                                    e,
                                    crate::operation_journal::Event::After { hresult, .. }
                                        if crate::operation_journal::item_completed(*hresult)
                                )
                            })
                            .count()
                    })
                    .unwrap_or(0);
                if pasted > 0 {
                    format!("Pasted {pasted} {}", if pasted == 1 { "item" } else { "items" })
                } else {
                    "Pasted".into()
                }
            }
        };
        self.show_quiet_toast(text, window, cx);
    }

    /// Runs a waiting agent undo once the file worker is idle, reloading the
    /// undo history once first if it has nothing to reverse (a just-started
    /// window hasn't read it yet).
    pub(super) fn try_agent_undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.pending_agent_undo.clone() else {
            return;
        };
        if self.files_pending != 0 {
            return; // Tried again when the worker finishes.
        }
        if self.can_reverse_rename(false) {
            self.pending_agent_undo = None;
            self.agent_undo_refreshed = false;
            self.next_op_owner = Some(job.clone());
            self.reverse_file_operation(false, window, cx);
            if self.next_op_owner.take().is_some() {
                crate::mcp::owner::started(&job, Some("Nothing to undo.".into()));
            }
        } else if !self.agent_undo_refreshed {
            self.agent_undo_refreshed = true;
            self.run_file_op(Operation::History, window, cx);
        } else {
            self.pending_agent_undo = None;
            self.agent_undo_refreshed = false;
            crate::mcp::owner::started(&job, Some("Nothing to undo.".into()));
        }
    }

    /// A change an agent asked for, run as the person's would be.
    pub(super) fn run_agent_request(
        &mut self,
        request: crate::mcp::owner::Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::mcp::owner::Request;
        let job = match request {
            Request::File { op, job } => {
                self.next_op_owner = Some(job.clone());
                self.run_file_op(op, window, cx);
                job
            }
            Request::Undo { job } => {
                if let Some(earlier) = self.pending_agent_undo.replace(job) {
                    crate::mcp::owner::started(&earlier, Some("Replaced by a newer undo.".into()));
                }
                self.agent_undo_refreshed = false;
                self.try_agent_undo(window, cx);
                return;
            }
        };
        // Nothing reached the worker (nothing to undo, or refused early).
        if self.next_op_owner.take().is_some() {
            crate::mcp::owner::started(
                &job,
                Some(self.message.clone().unwrap_or_else(|| "Nothing to undo.".into())),
            );
        }
    }
    pub(super) fn cancel_file_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.as_ref().is_some_and(|edit| edit.pending) {
            self.cancel_file_operations(cx);
            return;
        }
        self.table.read(cx).focus_handle(cx).focus(window, cx);
        self.edit = None;
        cx.notify();
    }
    pub(super) fn cancel_file_operations(&mut self, cx: &mut Context<Self>) {
        if self.files_pending == 0 {
            return;
        }
        self.files.cancel();
        self.message =
            Some("Stopping file operations. Completed items are preserved in history.".into());
        if let Some(edit) = &mut self.edit
            && edit.pending
        {
            edit.error = Some("Stopping the operation...".into());
        }
        cx.notify();
    }
    pub(super) fn finish_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.as_ref().is_some_and(|edit| edit.batch.is_some()) {
            self.finish_batch_rename(window, cx);
            return;
        }
        let Some(edit) = &mut self.edit else {
            return;
        };
        if edit.pending {
            return;
        }
        let name = edit.input.read(cx).value().to_string();
        if !crate::file_ops::valid_name(&name) {
            edit.error =
                Some("Enter a valid Windows name without slashes or reserved characters.".into());
            cx.notify();
            return;
        }
        if edit
            .path
            .as_ref()
            .is_some_and(|path| path.file_name() == Some(std::ffi::OsStr::new(&name)))
        {
            self.cancel_file_edit(window, cx);
            return;
        }
        let op = match &edit.path {
            Some(path) => Operation::Rename {
                path: path.clone(),
                name,
            },
            None if edit.file => Operation::NewFile {
                folder: edit.folder.clone(),
                name,
            },
            None if !edit.grouping.is_empty() => Operation::GroupSelection {
                paths: edit.grouping.clone(),
                folder: edit.folder.clone(),
                name,
            },
            None => Operation::NewFolder {
                folder: edit.folder.clone(),
                name,
            },
        };
        edit.pending = true;
        edit.error = None;
        self.run_file_op(op, window, cx);
        if let Some(error) = self.message.clone()
            && let Some(edit) = &mut self.edit
        {
            edit.pending = false;
            edit.error = Some(error);
        }
        cx.notify();
    }
    pub(super) fn choose_kind(
        &mut self,
        filter: &str,
        replace_name: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = if replace_name {
            String::new()
        } else {
            self.input.read(cx).value().to_string()
        };
        let text = crate::kinds::replace_kind(&text, filter);
        self.input.update(cx, |input, cx| {
            input.set_value(text, window, cx);
            input.focus(window, cx);
        });
        self.suggestions = None;
        self.largest = None;
        self.content_mode = false;
        self.decorate_filters(window, cx);
        self.submit(cx);
        cx.notify();
    }
    pub(super) fn refresh_suggestions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let word = text.trim();
        if crate::location::address(word).is_some() {
            let owner = cx.entity().downgrade();
            // What the typed address could go on to, as Tab would complete
            // it. Network paths are left out: listing a slow share would
            // hold up typing.
            let mut completions: Vec<String> = if word.starts_with(r"\\") || word.starts_with("//") {
                vec![]
            } else {
                crate::location::tab_complete_candidates(word, None, self.show_hidden)
                    .map(|(_, all)| all)
                    .unwrap_or_default()
            };
            // The menu draws every row it holds, so a huge folder shows its
            // first few hundred and says how many more typing would narrow.
            const SHOWN: usize = 300;
            let more = completions.len().saturating_sub(SHOWN);
            let completions_capped = completions.len() >= 2_000;
            completions.truncate(SHOWN);
            let menu = PopupMenu::build(window, cx, move |menu, window, _| {
                let open = owner.clone();
                let mut menu = menu_style(menu, window).item(
                    PopupMenuItem::new(format!("Open folder {word}")).on_click(
                        move |_, window, cx| {
                            let _ = open.update(cx, |this, cx| {
                                this.open_address(window, cx);
                            });
                        },
                    ),
                );
                if !completions.is_empty() {
                    menu = menu.separator();
                }
                // All of them, in a menu that scrolls past its usual height.
                if completions.len() > 8 {
                    menu = menu.scrollable(true).max_h(px(380.));
                }
                for full in completions {
                    let slash = if full.ends_with('/') { "/" } else { "\\" };
                    let name = std::path::Path::new(full.trim_end_matches(['\\', '/']))
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| full.clone());
                    let folder = full.ends_with(['\\', '/']);
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(if folder { format!("{name}{slash}") } else { name })
                            .icon(icon(if folder { "menu/open-folder.svg" } else { "menu/open-file.svg" }))
                            .on_click(move |_, window, cx| {
                                let full = full.clone();
                                let _ = owner.update(cx, |this, cx| {
                                    this.input.update(cx, |input, cx| {
                                        input.set_value(full, window, cx);
                                        input.focus(window, cx);
                                    });
                                });
                            }),
                    );
                }
                if more > 0 {
                    menu = menu.item(
                        PopupMenuItem::new(if completions_capped { "More: type to narrow them down".to_string() } else { format!("{more} more: type to narrow them down") })
                            .disabled(true),
                    );
                }
                menu
            });
            self.suggestion_width = px(420.);
            self.attach_suggestions(menu, Point::default(), window, cx);
            self.suggestions_at_search = true;
            return;
        }
        if self.content_mode
            || word.is_empty()
            || word.contains(':')
            || !self.input.read(cx).focus_handle(cx).is_focused(window)
        {
            self.suggestions = None;
            return;
        }
        let owner = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |mut menu, window, _| {
            menu = menu_style(menu, window);
            let literal = word.to_string();
            let owner_name = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(format!("Name contains “{word}”")).on_click(
                    move |_, window, cx| {
                        let _ = owner_name.update(cx, |this, cx| {
                            this.input.update(cx, |input, cx| {
                                input.set_value(
                                    crate::kinds::name_contains_query(&literal),
                                    window,
                                    cx,
                                )
                            });
                            this.suggestions = None;
                            this.submit(cx);
                        });
                    },
                ),
            );
            let contents_owner = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(format!("Content contains \u{201c}{word}\u{201d}")).on_click(
                    move |_, window, cx| {
                        let _ = contents_owner
                            .update(cx, |this, cx| this.set_content_mode(true, window, cx));
                    },
                ),
            );
            for (label, filter) in crate::kinds::suggestions(word) {
                let owner = owner.clone();
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                    let _ =
                        owner.update(cx, |this, cx| this.choose_kind(&filter, true, window, cx));
                }));
            }
            menu
        });
        self.suggestion_width = px(420.);
        self.attach_suggestions(menu, Point::default(), window, cx);
        self.suggestions_at_search = true;
    }
    pub(super) fn set_content_mode(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if enabled && self.open_address(window, cx) {
            return;
        }
        self.content_mode = enabled;
        self.largest = None;
        self.suggestions = None;
        self.normal_results = None;
        self.table.update(cx, |table, _| {
            table.delegate_mut().sort = None;
            table.delegate_mut().expanded.clear();
            table.delegate_mut().children.clear();
        });
        if enabled {
            self.set_view(View::List, cx);
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
        self.submit(cx);
        cx.notify();
    }
    fn attach_suggestions(
        &mut self,
        menu: Entity<PopupMenu>,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.suggestion_dismiss =
            Some(
                cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
                    this.suggestions = None;
                    // Back to the search box only when the menu itself had
                    // the keyboard (Escape, a choice) or nothing has it. A
                    // click on a result has already focused the list: taking
                    // focus back made Space type into the box and reopen
                    // this menu instead of opening Quick Look.
                    if menu.focus_handle(cx).contains_focused(window, cx) || window.focused(cx).is_none() {
                        this.input.update(cx, |input, cx| input.focus(window, cx));
                    }
                    cx.notify();
                }),
            );
        self.suggestions_at_search = false;
        self.suggestion_origin = origin;
        self.suggestions = Some(menu);
        cx.notify();
    }
    pub(super) fn kind_popup(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| kind_menu(menu, owner));
        menu.focus_handle(cx).focus(window, cx);
        self.suggestion_width = px(160.);
        self.attach_suggestions(
            menu,
            point(bounds.origin.x, bounds.bottom() + px(4.)),
            window,
            cx,
        );
    }
    pub(super) fn leave_largest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.largest.take().is_none() {
            return;
        }
        if let Some((query, sort, view)) = self.normal_results.take() {
            self.view = view;
            self.table
                .update(cx, |table, _| table.delegate_mut().sort = sort);
            self.input
                .update(cx, |input, cx| input.set_value(query, window, cx));
            self.decorate_filters(window, cx);
        }
        self.submit(cx);
        cx.notify();
    }
    pub(super) fn daily_controls(
        &self,
        p: crate::appearance::Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let active = self.largest;
        let content = self.content_mode;
        Button::new("file-actions")
            .ghost()
            .w(px(30.))
            .h(crate::tokens::button_height())
            .p_0()
            .rounded(px(6.))
            .child(Icon::new(gpui_component::IconName::Ellipsis).size(px(14.)))
            .custom(
                gpui_component::button::ButtonCustomVariant::new(cx)
                    .foreground(p.muted)
                    .hover(p.hover)
                    .active(p.accent.opacity(0.14)),
            )
            .tooltip("File actions and result modes")
            .accessibility_label("File actions")
            .dropdown_menu(move |mut menu, window, cx| {
                menu = menu_style(menu, window);
                let normal = view.clone();
                menu = menu.item(
                    PopupMenuItem::new("All items")
                        .checked(active.is_none() && !content)
                        .on_click(move |_, window, cx| {
                            let _ = normal.update(cx, |this, cx| {
                                if this.content_mode {
                                    this.set_content_mode(false, window, cx);
                                } else {
                                    this.leave_largest(window, cx);
                                }
                            });
                        }),
                );
                for (folders, label) in [(false, "Largest files"), (true, "Largest folders")] {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(active == Some(folders))
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if this.largest.is_none() {
                                        this.normal_results = Some((
                                            this.input.read(cx).value().to_string(),
                                            this.table.read(cx).delegate().sort,
                                            this.view,
                                        ));
                                    }
                                    this.content_mode = false;
                                    this.set_view(View::List, cx);
                                    this.largest = Some(folders);
                                    this.input
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                    this.table.update(cx, |table, _| {
                                        table.delegate_mut().sort =
                                            Some((2, ColumnSort::Descending))
                                    });
                                    this.submit(cx);
                                });
                            }),
                    );
                }
                let contents = view.clone();
                menu = menu.item(
                    PopupMenuItem::new("Search file contents")
                        .checked(content)
                        .on_click(move |_, window, cx| {
                            let _ = contents.update(cx, |this, cx| {
                                this.set_content_mode(!this.content_mode, window, cx)
                            });
                        }),
                );
                let types = view.clone();
                menu = menu.submenu("Type", window, cx, move |menu, _, _| {
                    kind_menu(menu, types.clone())
                });
                menu = menu.separator();
                // Icon and thumbnail size, spacing and labels for the Icons
                // view (Ctrl+J), shown while that view is on screen.
                if view.upgrade().is_some_and(|entity| entity.read(cx).view == View::Icons) {
                    let options = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new("Icon size and layout…").on_click(move |_, window, cx| {
                            let options = options.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = options.update(cx, |this, cx| this.toggle_icon_options(window, cx));
                            });
                        }),
                    );
                }
                if let Some(entity) = view.upgrade() {
                    let this = entity.read(cx);
                    for (label, action, visible) in [
                        // A folder full to the bottom (Downloads) leaves no
                        // empty space to right-click for New.
                        ("New folder", Action::NewFolder, this.scope.is_some()),
                        (
                            "Organize this folder…",
                            Action::Organize,
                            this.scope.is_some(),
                        ),
                        (
                            "Save current search",
                            Action::SaveSearch,
                            !this.input.read(cx).value().trim().is_empty(),
                        ),
                        (
                            "Undo last operation",
                            Action::UndoRename,
                            this.can_reverse_rename(false),
                        ),
                        (
                            "Redo last operation",
                            Action::RedoRename,
                            this.can_reverse_rename(true),
                        ),
                        (
                            if this.transfer_paused() == Some(true) { "Resume file operations" } else { "Pause file operations" },
                            Action::PauseOperations,
                            this.transfer_paused().is_some(),
                        ),
                        (
                            "Stop file operations",
                            Action::CancelOperations,
                            this.files_pending != 0,
                        ),
                    ] {
                        if !visible {
                            continue;
                        }
                        let owner = view.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.file_action(action, None, window, cx)
                                });
                            }));
                    }
                }
                for (label, action) in [
                    ("Operation history", Action::History),
                    ("Keyboard shortcuts", Action::Shortcuts),
                    ("Report a bug…", Action::ReportBug),
                ] {
                    let owner = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ =
                            owner.update(cx, |this, cx| this.file_action(action, None, window, cx));
                    }));
                }
                let owner = view.clone();
                menu.item(
                    PopupMenuItem::new("All commands...").on_click(move |_, window, cx| {
                        let owner = owner.clone();
                        window.defer(cx, move |window, cx| {
                            let _ =
                                owner.update(cx, |this, cx| this.open_command_palette(window, cx));
                        });
                    }),
                )
            })
            .into_any_element()
    }
    pub(super) fn search_suggestions(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.suggestions_at_search
            && let Some(menu) = &self.suggestions
            && (self.input.read(cx).focus_handle(cx).is_focused(window)
                || menu.focus_handle(cx).contains_focused(window, cx))
        {
            // The parent is the actual search field. Flex centering, sidebar and
            // window resizing therefore move this popup in the same layout pass.
            return deferred(
                div()
                    .absolute()
                    .top(px(36.))
                    .left_0()
                    .w_full()
                    .max_w(px(420.))
                    .child(menu.clone()),
            )
            .with_priority(gpui_base::POPUP_PRIORITY)
            .into_any_element();
        }
        div().into_any_element()
    }
    pub(super) fn daily_overlays(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // Size the overlay to the window, not the zero-height trailing flex
        // child. Otherwise the edit sheet can land below a restored window.
        if self.suggestions.is_none()
            && self.edit.is_none()
            && self.permanent_delete.is_none()
            && self.unlock.is_none()
            && self.organize.is_none()
            && self.toast.is_none()
            && self.shelf.is_empty()
            && !self.shelf_moving(cx)
            && !self.transfer_shown()
        {
            return div().into_any_element();
        }
        let mut layer = div().absolute().inset_0();
        if let Some(menu) = &self.suggestions
            && !self.suggestions_at_search
            && (self.input.read(cx).focus_handle(cx).is_focused(window)
                || menu.focus_handle(cx).contains_focused(window, cx))
        {
            layer = layer.child(
                div()
                    .absolute()
                    .top(self.suggestion_origin.y)
                    .left(self.suggestion_origin.x)
                    .w(self.suggestion_width)
                    .child(menu.clone()),
            );
        }
        if let Some(edit) = &self.edit {
            let p = crate::appearance::palette(&self.preferences, cx);
            layer = layer.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x00000055))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("file-name-sheet")
                            .track_focus(&edit.root_focus)
                            .role(Role::Dialog)
                            .aria_label(if edit.batch.is_some() { "Batch rename" } else { "File name" })
                            .w(px(if edit.batch.as_ref().is_some_and(|b| b.advanced.is_some()) {
                                960.
                            } else if edit.batch.is_some() {
                                680.
                            } else {
                                380.
                            }))
                            .max_w(relative(0.95))
                            .max_h(relative(0.9))
                            .overflow_y_scroll()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .rounded(px(12.))
                            .bg(crate::appearance::modal_surface(p))
                            .border_1()
                            .border_color(crate::appearance::float_edge(p)).shadow(crate::liquid::float_shadow(p))
                            .text_color(p.text)
                            .child(div().text_size(crate::tokens::TEXT_TITLE).font_weight(FontWeight::SEMIBOLD).child(if edit.batch.as_ref().is_some_and(|b| b.suggesting()) {
                                "Suggest names"
                            } else if edit.batch.is_some() {
                                "Batch rename"
                            } else if edit.path.is_some() {
                                "Rename"
                            } else if !edit.grouping.is_empty() {
                                "New folder with selection"
                            } else if edit.file {
                                "New file"
                            } else {
                                "New folder"
                            }))
                            .child(
                                if edit.batch.is_some() { self.batch_name_fields(cx) }
                                else { Input::new(&edit.input).readonly(edit.pending).min_h(crate::tokens::FIELD_HEIGHT).into_any_element() },
                            )
                            .when(!edit.grouping.is_empty(), |dialog| {
                                dialog.child(div().text_size(px(12.)).text_color(p.muted)
                                    .child(format!("Move {} selected items into this folder. Undo returns the items and keeps the folder.", edit.grouping.len())))
                            })
                            .when(edit.input.read(cx).value().starts_with(' '), |dialog| {
                                dialog.child(div().text_size(px(12.)).text_color(p.muted).child(
                                    "This name begins with a space, so it is a different filename.",
                                ))
                            })
                            .when_some(edit.error.clone(), |dialog, error| {
                                dialog.child(
                                    div()
                                        .id("file-edit-error")
                                        .role(Role::Status)
                                        .aria_label(error.clone())
                                        .text_size(px(13.))
                                        .child(error),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        Button::new("cancel-file-edit")
                                            .map(|b| crate::liquid::button(b, crate::liquid::Pane::Plain, p, cx))
                                            .h(crate::tokens::button_height())
                                            .px(px(12.))
                                            .rounded(crate::tokens::RADIUS_CONTROL)
                                            .track_focus(&edit.cancel_focus)
                                            .accessibility_label(if edit.pending {
                                                "Stop operation"
                                            } else {
                                                "Cancel"
                                            })
                                            .child(edit_button_text(if edit.pending {
                                                "Stop"
                                            } else {
                                                "Cancel"
                                            }))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.cancel_file_edit(window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("save-file-edit")
                                            .h(crate::tokens::button_height())
                                            .px(px(12.))
                                            .rounded(crate::tokens::RADIUS_CONTROL)
                                            .map(|b| crate::liquid::button(b, crate::liquid::Pane::Main, p, cx))
                                            .track_focus(&edit.save_focus)
                                            .accessibility_label(if edit.batch.is_some() { "Apply renames" } else { "Save" })
                                            .disabled(edit.pending || !self.batch_apply_ready())
                                            .child(edit_button_text(if edit.pending {
                                                "Saving..."
                                            } else if edit.batch.is_some() { "Apply renames" }
                                            else { "Save" }))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.finish_edit(window, cx)
                                            })),
                                    ),
                            ),
                    ),
            );
        }
        if self.permanent_delete.is_some() {
            layer = layer.child(self.permanent_delete_view(window, cx));
        }
        if self.unlock.is_some() {
            layer = layer.child(self.unlock_view(window, cx));
        }
        if self.organize.is_some() {
            layer = layer.child(self.organize_view(window, cx));
        }
        // Over the files, not the whole window: the undo pill, and the shelf
        // in the corner.
        let p = crate::appearance::palette(&self.preferences, cx);
        let toast = self.toast_view(cx);
        let transfer = self.transfer_view(p, cx);
        let shelf = if self.settings || self.preview_enlarged { None } else { self.shelf_view(p, cx) };
        if toast.is_some() || transfer.is_some() || shelf.is_some() {
            let left = if self.settings || self.preview_enlarged {
                0.
            } else {
                f32::from_bits(self.sidebar_width.load(Ordering::Relaxed))
            };
            let width = if left == 0. {
                f32::from(window.viewport_size().width)
            } else {
                self.panes_width(window, cx)
            };
            // The cleanup bar has the same place on the Storage page.
            let bottom = if self.storage_page.is_some() { 84. } else { 44. };
            layer = layer.child(
                div()
                    .absolute()
                    .bottom(px(bottom))
                    .left(px(left))
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.))
                    .children(shelf.map(|shelf| div().w_full().px(px(16.)).flex().justify_end().child(shelf)))
                    .children(toast)
                    .children(transfer),
            );
        }
        deferred(layer)
            // Under the menus that open from it, over everything else.
            .with_priority(gpui_base::POPUP_PRIORITY - if self.edit.is_some() { 10 } else { 0 })
            .into_any_element()
    }
    pub(super) fn hover_drop_folder(
        &mut self,
        path: PathBuf,
        event: &DragMoveEvent<FilesDrag>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !event.bounds.contains(&event.event.position)
            || !drop_allowed(&event.drag(cx).paths, &path)
        {
            if self.drag_hover.as_ref() == Some(&path) {
                self.drag_hover = None;
                self.drag_hover_task = Task::ready(());
            }
            return;
        }
        if self.drag_hover.as_ref() == Some(&path) {
            return;
        }
        self.drag_hover = Some(path.clone());
        let bounds = event.bounds;
        let delay = self.preferences.drag_hover_ms as u64;
        self.drag_hover_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(delay))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.drag_hover.as_ref() == Some(&path)
                    && cx.has_active_drag()
                    && bounds.contains(&window.mouse_position())
                    && window.is_window_active()
                    && !this.table.read(cx).delegate().expanded.contains(&path)
                {
                    this.expand_folder(path, true, cx);
                }
            });
        });
    }
    pub(super) fn drop_files(
        &mut self,
        drag: &FilesDrag,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_hover = None;
        self.drag_hover_task = Task::ready(());
        if self.edit.is_some() || self.history_open || self.settings {
            return;
        }
        if !drop_allowed(&drag.paths, &folder) {
            self.message = Some("Choose a different folder outside the selected items.".into());
            cx.notify();
            return;
        }
        self.run_file_op(
            Operation::Move {
                paths: drag.paths.as_ref().clone(),
                folder,
            },
            window,
            cx,
        );
    }
    /// Files dropped from another app: Explorer, a browser (pictures and
    /// links) or Outlook (attachments and emails). Those last arrive as
    /// copies Windows' drop handler saved in a staging folder (see the
    /// platform's virtual_drop.rs) and are moved in from there; anything
    /// else is copied, so a drop never takes a file away from its owner.
    pub(super) fn drop_external(
        &mut self,
        paths: &ExternalPaths,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag_hover = None;
        self.drag_hover_task = Task::ready(());
        if self.edit.is_some() || self.history_open || self.settings {
            return;
        }
        let Some(folder) = folder else {
            self.message = Some("Open a folder to drop files into it.".into());
            cx.notify();
            return;
        };
        let paths: Vec<PathBuf> = paths.paths().to_vec();
        let staging = std::env::temp_dir().join("Seek drops");
        let staged = !paths.is_empty() && paths.iter().all(|p| p.starts_with(&staging));
        let present: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
        if present.is_empty() {
            self.show_toast("Nothing in that drop could be saved".into(), false, window, cx);
            return;
        }
        if !drop_allowed(&present, &folder) {
            self.message = Some("Choose a different folder outside the dropped items.".into());
            cx.notify();
            return;
        }
        // Saved from a browser or Outlook: renamed in at once and shown,
        // rather than waiting on the Shell's move. Anything left (another
        // drive) goes through the worker below.
        let present = if staged {
            let (moved, rest) = crate::file_ops::move_staged(&present, &folder);
            if let Some(first) = moved.first() {
                let _ = self.backend.tx.send(Command::FolderChanged(folder.clone()));
                self.columns.invalidate(std::slice::from_ref(&folder));
                self.refresh_inactive_panes(std::slice::from_ref(&folder), &[], cx);
                self.pending_reveal_path = Some((first.clone(), folder.clone()));
                cx.notify();
            }
            if rest.is_empty() {
                return;
            }
            rest
        } else {
            present
        };
        // Seek's own drag, taken out of the window and back: a move, as
        // any drag inside Seek.
        let own = crate::ole_drag::is_outgoing(&present);
        let op = if staged || own {
            Operation::Move { paths: present, folder }
        } else {
            Operation::Copy { paths: present, folder }
        };
        self.run_file_op(op, window, cx);
    }
}

#[cfg(test)]
mod drop_tests {
    use super::drop_allowed;
    use std::path::{Path, PathBuf};
    #[test]
    fn folder_drop_rejects_aliases_descendants_and_no_ops() {
        let paths = vec![PathBuf::from(r"C:\Owned\Folder")];
        assert!(!drop_allowed(&paths, Path::new(r"\\?\c:\owned\folder")));
        assert!(!drop_allowed(&paths, Path::new(r"C:\Owned\Folder\child")));
        assert!(!drop_allowed(&paths, Path::new(r"C:\Owned")));
        assert!(drop_allowed(&paths, Path::new(r"C:\Owned\Folder-two")));
        assert!(!drop_allowed(&[], Path::new(r"C:\Owned")));
    }
}

/// Where a file's name ends and its extension begins, when it has both.
fn name_end(name: &str) -> Option<usize> {
    name.rfind('.').filter(|&dot| dot > 0 && dot + 1 < name.len())
}

#[cfg(test)]
mod rename_tests {
    #[test]
    fn rename_selects_the_name_and_leaves_the_extension() {
        assert_eq!(super::name_end("Tax letter.txt"), Some(10));
        assert_eq!(super::name_end("Überblick.v2.pdf"), Some("Überblick.v2".len()));
        assert_eq!(super::name_end(".gitignore"), None);
        assert_eq!(super::name_end("Makefile"), None);
        assert_eq!(super::name_end("odd."), None);
    }
}
