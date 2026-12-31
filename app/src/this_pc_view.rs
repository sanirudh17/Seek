//! This PC: every drive with its space, what is plugged in, network drives,
//! phones and cameras. It keeps itself up to date while it is open.
use super::*;
use crate::appearance::Palette;
use crate::drives::{Device, Kind};
use crate::tokens::*;
use gpui_component::menu::ContextMenuExt;

/// A tile's width; two fit side by side in the page's column.
const TILE: f32 = 434.;

pub(super) struct ThisPcPage {
    /// The tile the arrow keys are on.
    at: Option<usize>,
    scroll: ScrollHandle,
}

#[derive(Clone)]
enum Place {
    Folder { path: PathBuf, name: String, icon: &'static str },
    Device(Device),
}

impl Seek {
    /// Whether a page of its own (Storage, Worktrees, This PC) is in the
    /// place of the files.
    pub(super) fn on_page(&self) -> bool {
        self.storage_page.is_some() || self.worktrees_page.is_some() || self.this_pc.is_some()
    }

    pub(super) fn open_this_pc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.this_pc.is_some() {
            return;
        }
        self.close_storage();
        self.close_worktrees();
        self.view_motion = self.view_motion.wrapping_add(1);
        self.this_pc = Some(ThisPcPage { at: None, scroll: ScrollHandle::new() });
        self.page_focus.focus(window, cx);
        self.look_at_drives(cx);
        self.refresh_capacity(cx);
        cx.notify();
    }

    /// Listens for drives coming and going, from the first look on.
    pub(super) fn watch_drives(&mut self, cx: &mut Context<Self>) {
        if self.places.watching.is_some() {
            return;
        }
        let heard = crate::drives::changes();
        self.places.watching = Some(cx.spawn(async move |this, cx| {
            while heard.recv().await.is_ok() {
                // Windows sends several at once, some before the letter is there.
                cx.background_executor().timer(std::time::Duration::from_millis(350)).await;
                let _ = heard.try_recv();
                if this.update(cx, |this, cx| this.look_at_drives(cx)).is_err() {
                    return;
                }
            }
        }));
        self.look_at_drives(cx);
    }

    fn look_at_drives(&mut self, cx: &mut Context<Self>) {
        // Phones are shown on the page only, so they are looked for there.
        let page = self.this_pc.is_some();
        self.places.drives_task = cx.spawn(async move |this, cx| {
            let (drives, devices) = cx
                .background_executor()
                .spawn(async move { (crate::drives::list(), if page { crate::drives::devices() } else { vec![] }) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let known = this.places.drives.as_ref() == Some(&drives);
                if !known {
                    this.places.drives = Some(drives);
                    this.refresh_capacity(cx);
                }
                if !known || this.places.devices != devices {
                    this.places.devices = devices;
                    cx.notify();
                }
            });
        });
    }

    /// Drives that are here now but not among the indexed locations, such as
    /// a USB stick plugged in since Seek started.
    pub(super) fn other_drives(&self) -> impl Iterator<Item = &PathBuf> {
        self.places.drives.iter().flatten().map(|drive| &drive.path).filter(|path| {
            !self.roots.iter().any(|root| root.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase().starts_with(&path.to_string_lossy().to_lowercase()))
        })
    }
    /// Whether an indexed location is a drive that has been taken out.
    pub(super) fn drive_gone(&self, path: &std::path::Path) -> bool {
        crate::drives::is_drive(path)
            && !self.is_network_drive(path)
            && self.places.drives.as_ref().is_some_and(|drives| !drives.iter().any(|drive| drive.path == path))
    }
    /// A location as Windows names it: "Windows (C:)".
    pub(super) fn location_name(&self, path: &std::path::Path) -> String {
        match self.places.drives.iter().flatten().find(|drive| drive.path == path) {
            Some(drive) => drive.name.clone(),
            None => path.to_string_lossy().trim_start_matches(r"\\?\").to_owned(),
        }
    }
    pub(super) fn location_icon(&self, path: &std::path::Path) -> &'static str {
        match self.places.drives.iter().flatten().find(|drive| drive.path == path).map(|drive| drive.kind) {
            Some(Kind::Plugged) => "seek/usb.svg",
            Some(Kind::Disc) => "seek/disc.svg",
            _ => "icons/hard-drive.svg",
        }
    }

    fn this_pc_places(&self) -> Vec<(&'static str, Vec<Place>)> {
        let folder = |path: &PathBuf| Place::Folder { path: path.clone(), name: self.location_name(path), icon: self.location_icon(path) };
        let of = |plugged: bool| {
            let drives = self.places.drives.iter().flatten();
            drives.filter(|drive| (drive.kind != Kind::Disk) == plugged).map(|drive| folder(&drive.path)).collect::<Vec<_>>()
        };
        let network = self.places.found.drives.iter();
        let mut groups = vec![
            ("Drives", of(false)),
            ("Plugged in", of(true)),
            (
                "Network drives",
                network.map(|(name, path)| Place::Folder { path: path.clone(), name: name.clone(), icon: "seek/server.svg" }).collect(),
            ),
            ("Phones and cameras", self.places.devices.iter().cloned().map(Place::Device).collect()),
        ];
        groups.retain(|(_, places)| !places.is_empty());
        groups
    }

    fn open_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            Place::Folder { path, .. } => self.scope_to(Some(path), window, cx),
            Place::Device(device) => {
                if let Err(error) = device.open() {
                    self.message = Some(format!("{} could not be opened: {error}", device.name));
                    cx.notify();
                }
            }
        }
    }

    fn this_pc_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.shift || modifiers.platform {
            return;
        }
        let places: Vec<Place> = self.this_pc_places().into_iter().flat_map(|(_, places)| places).collect();
        let Some(page) = &mut self.this_pc else { return };
        let last = places.len().saturating_sub(1);
        page.at = match (event.keystroke.key.as_str(), page.at) {
            (_, _) if places.is_empty() => return,
            ("enter", Some(at)) => {
                if let Some(place) = places.get(at).cloned() {
                    cx.stop_propagation();
                    self.open_place(place, window, cx);
                }
                return;
            }
            ("left" | "right" | "up" | "down", None) => Some(0),
            ("left" | "up", Some(at)) => Some(at.saturating_sub(1)),
            ("right" | "down", Some(at)) => Some((at + 1).min(last)),
            _ => return,
        };
        cx.stop_propagation();
        cx.notify();
    }

    fn place_tile(&self, index: usize, place: Place, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.this_pc.as_ref().is_some_and(|page| page.at == Some(index));
        let (name, icon, path) = match &place {
            Place::Folder { path, name, icon } => (name.clone(), *icon, Some(path.clone())),
            Place::Device(device) => (device.name.clone(), "seek/phone.svg", None),
        };
        let space = path.as_ref().and_then(|path| self.places.capacity.get(path)).cloned();
        let below = match (&space, &path) {
            (Some(space), _) => {
                format!("{} free of {}", super::storage_view::human(space.free), super::storage_view::human(space.total))
            }
            (None, None) => "Opens in File Explorer".into(),
            (None, Some(_)) => String::new(),
        };
        let tile = div()
            .id(("this-pc-place", index))
            .role(Role::Button)
            .aria_label(if below.is_empty() { name.clone() } else { format!("{name}, {below}") })
            .w(px(TILE))
            .max_w_full()
            .min_h(px(84.))
            .px(px(18.))
            .py(px(16.))
            .flex()
            .items_center()
            .gap(px(16.))
            .cursor_pointer()
            .map(|d| crate::liquid::pressable(d, crate::liquid::Pane::Plain, p))
            .rounded(RADIUS_CARD)
            .when(chosen, |d| d.border_color(p.accent))
            .child(Icon::empty().path(icon).size(px(28.)).flex_shrink_0().text_color(p.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .truncate()
                            .text_size(TEXT_BODY)
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text)
                            .child(name),
                    )
                    .when_some(space, |d, space| {
                        d.child(super::interface::space_bar(space.total.saturating_sub(space.free), space.total, p))
                    })
                    .when(!below.is_empty(), |d| {
                        d.child(div().truncate().text_size(TEXT_SMALL).line_height(px(16.)).text_color(p.muted).child(below))
                    }),
            )
            .on_click(cx.listener({
                let place = place.clone();
                move |this, _, window, cx| this.open_place(place.clone(), window, cx)
            }));
        let Some(path) = path else { return tile.into_any_element() };
        let owner = cx.entity().downgrade();
        let (over, drop, external) = (path.clone(), path.clone(), path.clone());
        tile.drag_over::<super::daily::FilesDrag>(move |style, drag, _, _| {
            if super::daily::drop_allowed(&drag.paths, &over) { style.bg(p.accent.opacity(0.22)) } else { style }
        })
        .on_drop(cx.listener(move |this, drag: &super::daily::FilesDrag, window, cx| this.drop_files(drag, drop.clone(), window, cx)))
        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(p.accent.opacity(0.22)))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
            this.drop_external(paths, Some(external.clone()), window, cx)
        }))
        .context_menu(move |menu, window, _| super::daily::place_menu(menu, owner.clone(), path.clone(), window))
        .into_any_element()
    }

    pub(super) fn this_pc_view(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.this_pc else { return div().into_any_element() };
        let groups = self.this_pc_places();
        // One group needs no name of its own under the page's title.
        let named = groups.len() > 1;
        let mut body = div().flex().flex_col().gap_6();
        let mut index = 0;
        for (label, places) in groups {
            let mut tiles = div().flex().flex_wrap().gap_3();
            for place in places {
                tiles = tiles.child(self.place_tile(index, place, p, cx));
                index += 1;
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .when(named, |d| {
                        d.child(div().px_1().text_size(TEXT_BODY).font_weight(FontWeight::MEDIUM).text_color(p.muted).child(label))
                    })
                    .child(tiles),
            );
        }
        let back = format!("Back to {} (Alt+Left / Esc)", self.return_folder_label());
        div()
            .id("this-pc-page")
            .track_focus(&self.page_focus)
            .role(Role::Region)
            .aria_label("This PC")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&page.scroll)
            .on_key_down(cx.listener(Self::this_pc_key))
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
                            .id("this-pc-return")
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
                            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(back.clone()).build(window, cx))
                            .child(Icon::new(gpui_component_assets::IconName::ChevronLeft).size(px(16.)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_tool_pages(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(TILE * 2. + 12.))
                            .flex()
                            .flex_col()
                            .gap_6()
                            .child(
                                div()
                                    .h(px(32.))
                                    .flex()
                                    .items_center()
                                    .text_size(TEXT_PAGE)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("This PC"),
                            )
                            .child(body),
                    )
                    .child(div().w(px(32.)).flex_shrink_0()),
            )
            .into_any_element()
    }
}
