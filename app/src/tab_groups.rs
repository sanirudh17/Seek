//! Pinned tabs, named groups of tabs, and the card a tab shows on hover.
//! Pinned tabs come first; a group's tabs always sit together behind its
//! name, which folds them away. Both live in the tabs themselves, so they
//! are saved and restored with the session.
use super::tabs::Tab;
use super::*;
use crate::appearance::Palette;
use crate::pane_layout::{PaneId, TabGroup};
use gpui_component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};

const TINTS: u8 = 6;
/// The hover card's pictures.
const SHOWN: usize = 6;

/// What the group's name being typed belongs to.
pub(super) struct NameEdit {
    group: u64,
    input: Entity<InputState>,
    _subscription: Subscription,
}

fn tint(group: &TabGroup, p: Palette) -> Hsla {
    match group.tint % TINTS {
        0 => p.tints.blue,
        1 => p.tints.orange,
        2 => p.tints.green,
        3 => p.tints.purple,
        4 => p.tints.pink,
        _ => p.tints.cyan,
    }
}

/// Pinned tabs first, then the rest in order with each group's tabs together
/// where its first one is. Every member carries the first one's name, colour
/// and fold.
pub(super) fn arrange(tabs: &mut Vec<Tab>) {
    let (mut out, rest): (Vec<Tab>, Vec<Tab>) = std::mem::take(tabs).into_iter().partition(|t| t.pinned);
    for tab in &mut out {
        tab.group = None;
    }
    let mut rest: Vec<Option<Tab>> = rest.into_iter().map(Some).collect();
    for index in 0..rest.len() {
        let Some(tab) = rest[index].take() else { continue };
        let group = tab.group.clone();
        out.push(tab);
        if let Some(group) = group {
            for later in rest[index + 1..].iter_mut() {
                if later.as_ref().is_some_and(|t| t.group.as_ref().is_some_and(|g| g.id == group.id)) {
                    let mut tab = later.take().unwrap();
                    tab.group = Some(group.clone());
                    out.push(tab);
                }
            }
        }
    }
    *tabs = out;
}

/// After `tab` was dropped somewhere: between two tabs of one group it joins
/// them; away from its own group it leaves it.
pub(super) fn settle(tabs: &mut Vec<Tab>, tab: usize) {
    if let Some(index) = tabs.iter().position(|t| t.id == tab)
        && !tabs[index].pinned
    {
        let of = |index: Option<usize>| index.and_then(|i| tabs.get(i)).and_then(|t| t.group.clone());
        let (left, right) = (of(index.checked_sub(1)), of(Some(index + 1)));
        let own = tabs[index].group.clone();
        let id = |g: &Option<TabGroup>| g.as_ref().map(|g| g.id);
        let next = if left.is_some() && id(&left) == id(&right) {
            left
        } else if own.is_some()
            && (id(&own) == id(&left)
                || id(&own) == id(&right)
                || tabs.iter().filter(|t| id(&t.group) == id(&own)).count() == 1)
        {
            own
        } else {
            None
        };
        tabs[index].group = next;
    }
    arrange(tabs);
}

/// Whether a tab is folded away inside its group. The open tab never is.
pub(super) fn folded(tab: &Tab, active: bool) -> bool {
    !active && tab.group.as_ref().is_some_and(|g| g.folded)
}

/// The group starting at `index`, with how many tabs it has.
pub(super) fn starts(tabs: &[Tab], index: usize) -> Option<(TabGroup, usize)> {
    let group = tabs[index].group.as_ref()?;
    let same = |t: &Tab| t.group.as_ref().is_some_and(|g| g.id == group.id);
    if index > 0 && same(&tabs[index - 1]) {
        return None;
    }
    Some((group.clone(), tabs.iter().filter(|t| same(t)).count()))
}

/// The groups in a list of tabs, in order.
fn groups(tabs: &[Tab]) -> Vec<TabGroup> {
    let mut found: Vec<TabGroup> = vec![];
    for group in tabs.iter().filter_map(|t| t.group.as_ref()) {
        if !found.iter().any(|g| g.id == group.id) {
            found.push(group.clone());
        }
    }
    found
}

/// The thin line under a grouped tab, in its group's colour.
pub(super) fn underline(tab: &Tab, p: Palette) -> Option<AnyElement> {
    let group = tab.group.as_ref()?;
    Some(
        div()
            .absolute()
            .left(px(8.))
            .right(px(8.))
            .bottom_0()
            .h(px(2.))
            .rounded_full()
            .bg(tint(group, p))
            .into_any_element(),
    )
}

impl Seek {
    /// Re-sorts the open pane's tabs, keeping the open one open.
    fn arrange_tabs(&mut self, cx: &mut Context<Self>) {
        let active = self.tabs[self.active_tab].id;
        arrange(&mut self.tabs);
        self.active_tab = self.tabs.iter().position(|t| t.id == active).unwrap_or(0);
        self.remember_session(cx);
        cx.notify();
    }

    pub(super) fn toggle_pinned(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tabs[self.active_tab] = self.capture_tab(cx);
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.pinned = !tab.pinned;
        tab.group = None;
        self.arrange_tabs(cx);
    }

    /// Puts a tab in a new group and starts naming it.
    pub(super) fn new_tab_group(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs[self.active_tab] = self.capture_tab(cx);
        let Some(id) = self.allocate_id() else { return };
        // The first colour not in use, so neighbours tell apart.
        let used: Vec<u8> = groups(&self.tabs).iter().map(|g| g.tint).collect();
        let tint = (0..TINTS).find(|t| !used.contains(t)).unwrap_or(used.len() as u8 % TINTS);
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.pinned = false;
        tab.group = Some(TabGroup { id, name: "New group".into(), tint, folded: false });
        self.arrange_tabs(cx);
        self.name_tab_group(id, window, cx);
    }

    fn join_tab_group(&mut self, index: usize, group: TabGroup, cx: &mut Context<Self>) {
        self.tabs[self.active_tab] = self.capture_tab(cx);
        let Some(tab) = self.tabs.get_mut(index) else { return };
        tab.pinned = false;
        tab.group = Some(group);
        self.arrange_tabs(cx);
    }

    fn change_group(&mut self, id: u64, change: impl Fn(&mut TabGroup), cx: &mut Context<Self>) {
        for tab in self.tabs.iter_mut().chain(self.panes.iter_mut().flat_map(|slot| slot.tabs.iter_mut())) {
            if let Some(group) = tab.group.as_mut().filter(|g| g.id == id) {
                change(group);
            }
        }
        self.remember_session(cx);
        cx.notify();
    }

    fn leave_group(&mut self, id: u64, cx: &mut Context<Self>) {
        for tab in &mut self.tabs {
            if tab.group.as_ref().is_some_and(|g| g.id == id) {
                tab.group = None;
            }
        }
        self.arrange_tabs(cx);
    }

    fn close_group(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        for index in (0..self.tabs.len()).rev() {
            // The last tab stays: closing it would close the pane.
            if self.tabs.len() > 1 && self.tabs[index].group.as_ref().is_some_and(|g| g.id == id) {
                self.close_tab(index, window, cx);
            }
        }
        self.leave_group(id, cx);
    }

    fn name_tab_group(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = groups(&self.tabs).into_iter().find(|g| g.id == id) else { return };
        let input = cx.new(|cx| InputState::new(window, cx).context_menu(false).default_value(group.name));
        let subscription = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                && this.tab_group_edit.as_ref().is_some_and(|edit| edit.input == *input)
            {
                let name: String = input.read(cx).value().trim().chars().take(40).collect();
                this.tab_group_edit = None;
                if !name.is_empty() {
                    this.change_group(id, |group| group.name.clone_from(&name), cx);
                }
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.table.read(cx).focus_handle(cx).focus(window, cx);
                }
                cx.notify();
            }
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.tab_group_edit = Some(NameEdit { group: id, input, _subscription: subscription });
        cx.notify();
    }

    pub(super) fn cancel_group_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let editing = self.tab_group_edit.take().is_some();
        if editing {
            self.table.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
        }
        editing
    }

    /// A group's name before its first tab: press to fold or unfold it.
    pub(super) fn tab_group_chip(
        &self,
        pane: PaneId,
        group: &TabGroup,
        count: usize,
        vertical: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = group.id;
        if let Some(edit) = self.tab_group_edit.as_ref().filter(|edit| edit.group == id) {
            return div()
                .flex_shrink_0()
                .h(crate::tokens::button_height())
                .w(if vertical { relative(1.).into() } else { DefiniteLength::from(px(140.)) })
                .child(Input::new(&edit.input).min_h(px(28.)))
                .into_any_element();
        }
        let color = tint(group, p);
        let is_folded = group.folded;
        let chip = gpui_base::Button::new(("tab-group", id as usize))
            .accessibility_label(format!(
                "{}, group of {count}, {}",
                group.name,
                if is_folded { "folded" } else { "unfolded" }
            ))
            .h(px(if vertical { 28. } else { 24. }))
            .px(px(8.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .rounded(px(6.))
            .bg(color.opacity(0.18))
            .hover(move |s| s.bg(color.opacity(0.28)))
            .text_color(p.text)
            .child(
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(
                        div()
                            .max_w(px(140.))
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(group.name.clone()),
                    )
                    .when(is_folded, |d| d.child(div().text_color(p.muted).child(count.to_string()))),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.focus_pane(pane, window, cx) {
                    this.change_group(id, |group| group.folded = !is_folded, cx);
                }
            }));
        let owner = cx.entity().downgrade();
        div()
            .id(("tab-group-menu", id as usize))
            .flex_shrink_0()
            .child(chip)
            .context_menu(move |menu, window, _| {
                let run = |item: PopupMenuItem, act: fn(&mut Seek, u64, &mut Window, &mut Context<Seek>)| {
                    let owner = owner.clone();
                    item.on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            if this.focus_pane(pane, window, cx) {
                                act(this, id, window, cx);
                            }
                        });
                    })
                };
                use super::daily::icon_item;
                super::daily::menu_style(menu, window)
                    .item(run(icon_item("Rename group…", "menu/rename.svg"), |this, id, window, cx| {
                        this.name_tab_group(id, window, cx)
                    }))
                    .item(run(icon_item("Change colour", "icons/sun.svg"), |this, id, _, cx| {
                        this.change_group(id, |g| g.tint = (g.tint + 1) % TINTS, cx)
                    }))
                    .separator()
                    .item(run(icon_item("Ungroup tabs", "seek/tab-ungroup.svg"), |this, id, _, cx| {
                        this.leave_group(id, cx)
                    }))
                    .item(run(icon_item("Close group", "menu/close.svg"), |this, id, window, cx| {
                        this.close_group(id, window, cx)
                    }))
            })
            .into_any_element()
    }

    /// Pinning and grouping, in a tab's own menu.
    pub(super) fn tab_group_items(
        menu: PopupMenu,
        owner: &WeakEntity<Seek>,
        index: usize,
        pinned: bool,
        own: Option<TabGroup>,
        others: Vec<TabGroup>,
    ) -> PopupMenu {
        use super::daily::icon_item;
        let on = |item: PopupMenuItem, run: Box<dyn Fn(&mut Seek, &mut Window, &mut Context<Seek>)>| {
            let owner = owner.clone();
            item.on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| run(this, window, cx));
            })
        };
        let mut menu = menu.item(on(
            if pinned { icon_item("Unpin tab", "seek/pin-off.svg") } else { icon_item("Pin tab", "seek/pin.svg") },
            Box::new(move |this, _, cx| this.toggle_pinned(index, cx)),
        ));
        if own.is_some() {
            menu = menu.item(on(
                icon_item("Remove from group", "seek/tab-ungroup.svg"),
                Box::new(move |this, _, cx| {
                    if let Some(tab) = this.tabs.get_mut(index) {
                        tab.group = None;
                    }
                    this.arrange_tabs(cx);
                }),
            ));
        } else {
            menu = menu.item(on(
                icon_item("Add to new group", "seek/tab-group.svg"),
                Box::new(move |this, window, cx| this.new_tab_group(index, window, cx)),
            ));
        }
        for group in others.into_iter().filter(|g| own.as_ref().is_none_or(|own| own.id != g.id)).take(6) {
            menu = menu.item(on(
                PopupMenuItem::new(format!("Move to “{}”", group.name))
                    .icon(Icon::empty().path("seek/tab-group.svg").size(px(16.))),
                Box::new(move |this, _, cx| this.join_tab_group(index, group.clone(), cx)),
            ));
        }
        menu
    }

    pub(super) fn tab_groups(&self) -> Vec<TabGroup> {
        groups(&self.tabs)
    }

    /// The card shown while the pointer rests on a tab that isn't open.
    pub(super) fn tab_peek(&self, tab: &Tab, p: Palette) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let title: SharedString = tab.label().into();
        let path = tab.scope.as_ref().map(|path| {
            SharedString::from(path.to_string_lossy().trim_start_matches(r"\\?\").to_owned())
        });
        let snapshot = tab.snapshot.clone();
        let (atlas, cache) = (self.atlas.clone(), self.cache.clone());
        move |_, cx| {
            let (count, rows) = snapshot.as_ref().map_or((0, vec![]), |s| (s.base_rows.len(), newest(&s.rows)));
            let card = TabPeek {
                title: title.clone(),
                path: path.clone(),
                count,
                rows,
                atlas: atlas.clone(),
                cache: cache.clone(),
                p,
            };
            cx.new(|_| card).into()
        }
    }
}

impl Tab {
    /// Whether the card would show something the window doesn't already: a
    /// folder or search with items in it, other than the folder on screen.
    pub(super) fn worth_a_peek(&self, on_screen: Option<&std::path::Path>) -> bool {
        !self.is_all_locations()
            && (self.scope.is_none() || self.scope.as_deref() != on_screen)
            && self.snapshot.as_ref().is_some_and(|s| !s.rows.is_empty())
    }
}

/// The items changed last, newest first.
fn newest(rows: &[Row]) -> Vec<Row> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    let by_time = |i: &usize| std::cmp::Reverse(rows[*i].file.mtime);
    if order.len() > SHOWN {
        order.select_nth_unstable_by_key(SHOWN, by_time);
        order.truncate(SHOWN);
    }
    order.sort_by_key(by_time);
    order.into_iter().map(|i| rows[i].clone()).collect()
}

/// How long ago `mtime` was, as short as it can be said.
fn age(mtime: u32, now: i64) -> String {
    let minutes = (now - mtime as i64).max(0) / 60;
    match minutes {
        0 => "now".into(),
        m if m < 60 => format!("{m} min"),
        m if m < 60 * 24 => format!("{} h", m / 60),
        m if m < 60 * 24 * 30 => format!("{} d", m / (60 * 24)),
        m if m < 60 * 24 * 365 => format!("{} mo", m / (60 * 24 * 30)),
        m => format!("{} y", m / (60 * 24 * 365)),
    }
}

struct TabPeek {
    title: SharedString,
    path: Option<SharedString>,
    count: usize,
    /// The newest first.
    rows: Vec<Row>,
    atlas: Atlas,
    cache: Arc<Mutex<media::Cache>>,
    p: Palette,
}
impl Render for TabPeek {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let now = chrono::Local::now().timestamp();
        crate::liquid::float(div(), p)
            .mt(px(8.))
            .w(px(292.))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(12.))
            .text_color(p.text)
            .child(
                div()
                    .flex()
                    .flex_col()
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
                                    .text_size(crate::tokens::TEXT_BODY)
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(self.title.clone()),
                            )
                            .child({
                                let n = self.count;
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .child(format!(
                                        "{} {}",
                                        super::interface::thousands(n),
                                        if n == 1 { "item" } else { "items" }
                                    ))
                            }),
                    )
                    .children(self.path.clone().map(|path| {
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(p.muted)
                            .child(path)
                    })),
            )
            .child(div().flex().flex_col().children(self.rows.iter().map(|row| {
                div()
                    .h(px(30.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .text_size(crate::tokens::TEXT_SMALL)
                    .line_height(px(18.))
                    .child(
                        div()
                            .size(px(24.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(super::interface::file_image(row, 24., &self.atlas, &self.cache, true)),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(crate::tokens::FONT_MONO)
                            .text_size(crate::tokens::TEXT_CAPTION)
                            .text_color(p.muted)
                            .child(age(row.file.mtime, now)),
                    )
            })))
    }
}

#[cfg(test)]
mod tests {
    use super::{Tab, TabGroup, View, arrange, settle, starts};
    fn tabs(list: &[(usize, bool, u64)]) -> Vec<Tab> {
        list.iter()
            .map(|(id, pinned, group)| {
                let mut tab = Tab::initial(View::List);
                tab.id = *id;
                tab.pinned = *pinned;
                tab.group = (*group > 0).then(|| TabGroup {
                    id: *group,
                    name: format!("g{group}"),
                    tint: 0,
                    folded: false,
                });
                tab
            })
            .collect()
    }
    fn ids(tabs: &[Tab]) -> Vec<usize> {
        tabs.iter().map(|t| t.id).collect()
    }
    #[test]
    fn the_card_lists_the_newest_items_and_says_how_old_they_are() {
        let row = |name: &str, mtime: u32| {
            super::Row::new(seek_engine::Found { path: name.into(), kind: 0, mtime, size: 1, score: 0 })
        };
        let rows: Vec<_> = [5u32, 90, 30, 70, 10, 60, 80, 20].iter().map(|t| row(&format!("{t}.txt"), *t)).collect();
        let names: Vec<_> = super::newest(&rows).iter().map(|r| r.file.mtime).collect();
        assert_eq!(names, [90, 80, 70, 60, 30, 20]);
        assert_eq!(super::newest(&rows[..2]).len(), 2);
        let ago = |seconds: i64| super::age(1_000_000, 1_000_000 + seconds);
        assert_eq!((ago(20), ago(600), ago(7200)), ("now".into(), "10 min".into(), "2 h".into()));
        assert_eq!((ago(86_400 * 3), ago(86_400 * 800)), ("3 d".into(), "2 y".into()));
        assert_eq!(ago(-50), "now", "a clock set ahead");
    }
    #[test]
    fn a_tab_showing_the_folder_on_screen_has_no_card() {
        let mut tab = Tab::initial(View::List);
        assert!(!tab.worth_a_peek(None), "All locations");
        tab.scope = Some(r"C:\a".into());
        assert!(!tab.worth_a_peek(None), "nothing read yet");
    }
    #[test]
    fn pinned_tabs_lead_and_groups_stay_together() {
        let mut list = tabs(&[(1, false, 7), (2, false, 0), (3, true, 7), (4, false, 7), (5, false, 8)]);
        arrange(&mut list);
        assert_eq!(ids(&list), [3, 1, 4, 2, 5]);
        assert!(list[0].group.is_none(), "a pinned tab has no group");
        assert_eq!(starts(&list, 1).unwrap().1, 2);
        assert!(starts(&list, 2).is_none() && starts(&list, 3).is_none());
    }
    #[test]
    fn dropping_a_tab_joins_or_leaves_a_group() {
        // Between two of a group: it joins.
        let mut list = tabs(&[(1, false, 7), (9, false, 0), (2, false, 7)]);
        settle(&mut list, 9);
        assert_eq!(ids(&list), [1, 9, 2]);
        assert!(list[1].group.as_ref().is_some_and(|g| g.id == 7));
        // Away from its group: it leaves. Beside it: it stays.
        let mut list = tabs(&[(1, false, 7), (2, false, 7), (3, false, 0), (4, false, 7)]);
        settle(&mut list, 4);
        assert_eq!(ids(&list), [1, 2, 3, 4]);
        assert!(list[3].group.is_none());
        let mut list = tabs(&[(3, false, 0), (4, false, 7), (1, false, 7)]);
        settle(&mut list, 4);
        assert!(list[1].group.is_some());
        // A group of one moves whole.
        let mut list = tabs(&[(3, false, 0), (4, false, 7)]);
        settle(&mut list, 4);
        assert!(list[1].group.is_some());
    }
}
