//! Settings > Appearance > Layout: drag the toolbar's buttons and the
//! sidebar's sections into the order you like, and hide what you don't use.
use super::*;
use crate::layout_prefs::{move_slot, Layout, SidebarSection, ToolbarItem};
use gpui_component::switch::Switch;
use gpui_component_assets::IconName as Glyph;

/// Which list a row belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    Toolbar,
    Sidebar,
}

#[derive(Clone)]
pub(super) struct LayoutDrag {
    area: Area,
    index: usize,
    label: SharedString,
}
impl Render for LayoutDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::ActiveTheme;
        div()
            .h(crate::tokens::button_height())
            .px_3()
            .flex()
            .items_center()
            .rounded(crate::tokens::RADIUS_CONTROL)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .text_size(crate::tokens::TEXT_SMALL)
            .shadow_md()
            .child(self.label.clone())
    }
}

fn toolbar_icon(item: ToolbarItem) -> Glyph {
    match item {
        ToolbarItem::Navigation => Glyph::ChevronLeft,
        ToolbarItem::Views => Glyph::LayoutGrid,
        ToolbarItem::Hidden => Glyph::Eye,
        ToolbarItem::Sort => Glyph::ArrowDownUp,
        ToolbarItem::Info => Glyph::Info,
        ToolbarItem::Settings => Glyph::Settings,
    }
}

fn sidebar_icon(section: SidebarSection) -> Glyph {
    match section {
        SidebarSection::Favorites => Glyph::Star,
        SidebarSection::Locations => Glyph::HardDrive,
        SidebarSection::Tools => Glyph::Wrench,
    }
}

impl Seek {
    /// Change the layout and save it. Both lists are written out whole, so
    /// the saved order is exactly what the person sees.
    fn edit_layout(
        &mut self,
        change: impl FnOnce(&mut Layout) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = &mut self.preferences.layout;
        layout.toolbar = layout.toolbar();
        layout.sidebar = layout.sidebar();
        if change(layout) {
            self.save_preferences(window, cx);
        }
    }

    fn move_in(area: Area, layout: &mut Layout, from: usize, to: usize) -> bool {
        match area {
            Area::Toolbar => move_slot(&mut layout.toolbar, from, to),
            Area::Sidebar => move_slot(&mut layout.sidebar, from, to),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_row(
        &self,
        area: Area,
        index: usize,
        count: usize,
        label: &'static str,
        icon: Glyph,
        shown: bool,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = match area {
            Area::Toolbar => index,
            Area::Sidebar => 100 + index,
        };
        let drag = LayoutDrag {
            area,
            index,
            label: label.into(),
        };
        let arrow = |id: &'static str, glyph: Glyph, name: &'static str, to: Option<usize>| {
            Button::new((id, key))
                .ghost()
                .h(px(24.))
                .w(px(24.))
                .p_0()
                .rounded(crate::tokens::RADIUS_CONTROL)
                .accessibility_label(format!("{name}: {label}"))
                .tooltip(name)
                .disabled(to.is_none())
                .child(Icon::new(glyph).size(px(12.)).text_color(p.muted))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(to) = to {
                        this.edit_layout(|l| Self::move_in(area, l, index, to), window, cx);
                    }
                }))
        };
        let up = arrow("layout-up", Glyph::ChevronUp, "Move up", index.checked_sub(1));
        let down = arrow(
            "layout-down",
            Glyph::ChevronDown,
            "Move down",
            (index + 1 < count).then_some(index + 1),
        );
        let switch = Switch::new(("layout-shown", key))
            .color(p.accent)
            .checked(shown)
            .accessibility_label(format!("Show {label}"))
            .on_change(cx.listener(move |this, on: &bool, window, cx| {
                let on = *on;
                this.edit_layout(
                    |l| {
                        match area {
                            Area::Toolbar => l.toolbar[index].shown = on,
                            Area::Sidebar => l.sidebar[index].shown = on,
                        }
                        true
                    },
                    window,
                    cx,
                );
            }));
        div()
            .id(("layout-row", key))
            .h(px(36.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(crate::tokens::RADIUS_ROW)
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(move |s| s.bg(p.hover))
            .on_drag(drag, |drag, offset, _, cx| {
                super::drag_preview::near_cursor(drag.clone(), offset, cx)
            })
            .drag_over::<LayoutDrag>(move |style, drag, _, _| {
                if drag.area == area {
                    style.border_color(p.accent).bg(p.accent.opacity(0.08))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, drag: &LayoutDrag, window, cx| {
                if drag.area == area {
                    let from = drag.index;
                    this.edit_layout(|l| Self::move_in(area, l, from, index), window, cx);
                }
            }))
            .child(
                div()
                    .cursor_grab()
                    .text_color(p.muted)
                    .child(Icon::new(Glyph::GripVertical).size(px(14.))),
            )
            .child(
                Icon::new(icon)
                    .size(px(14.))
                    .text_color(if shown { p.text } else { p.muted }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(if shown { p.text } else { p.muted })
                    .child(label),
            )
            .child(up)
            .child(down)
            .child(div().pl_2().child(switch))
            .into_any_element()
    }

    fn layout_list(
        &self,
        title: &'static str,
        rows: Vec<AnyElement>,
        p: crate::appearance::Palette,
    ) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .px_2()
                    .pb_1()
                    .text_size(crate::tokens::TEXT_SMALL)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .child(title),
            )
            .children(rows)
    }

    pub(super) fn layout_settings(
        &self,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = &self.preferences.layout;
        let toolbar = layout.toolbar();
        let sidebar = layout.sidebar();
        let toolbar_rows = toolbar
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                self.layout_row(
                    Area::Toolbar,
                    i,
                    toolbar.len(),
                    slot.item.label(),
                    toolbar_icon(slot.item),
                    slot.shown,
                    p,
                    cx,
                )
            })
            .collect();
        let sidebar_rows = sidebar
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                self.layout_row(
                    Area::Sidebar,
                    i,
                    sidebar.len(),
                    slot.item.label(),
                    sidebar_icon(slot.item),
                    slot.shown,
                    p,
                    cx,
                )
            })
            .collect();
        let reset = super::settings_view::control("layout-reset", "Reset", p, cx)
            .disabled(layout.is_default())
            .on_click(cx.listener(|this, _, window, cx| {
                this.edit_layout(
                    |l| {
                        *l = Layout::default();
                        true
                    },
                    window,
                    cx,
                );
            }));
        div()
            .w_full()
            .flex_shrink_0()
            .mb_3()
            .px_5()
            .py_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(crate::tokens::RADIUS_CARD)
            .border_1()
            .border_color(p.text.opacity(0.1))
            .bg(p.settings_card)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("setting-Layout")
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Layout"),
                    )
                    .child(reset),
            )
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(self.layout_list("Toolbar", toolbar_rows, p))
                    .child(self.layout_list("Sidebar", sidebar_rows, p)),
            )
            .into_any_element()
    }
}
