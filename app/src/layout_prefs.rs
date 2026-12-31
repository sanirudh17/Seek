//! Which toolbar buttons and sidebar sections show, and in what order.
//! The person arranges them in Settings > Appearance > Layout.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolbarItem {
    /// Back and Forward.
    Navigation,
    /// List, Icons, Gallery, Columns, Photos.
    Views,
    Hidden,
    Sort,
    Info,
    Settings,
}

impl ToolbarItem {
    pub const ALL: [ToolbarItem; 6] = [
        ToolbarItem::Navigation,
        ToolbarItem::Views,
        ToolbarItem::Hidden,
        ToolbarItem::Sort,
        ToolbarItem::Info,
        ToolbarItem::Settings,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ToolbarItem::Navigation => "Back and forward",
            ToolbarItem::Views => "Views",
            ToolbarItem::Hidden => "Hidden files",
            ToolbarItem::Sort => "Sort",
            ToolbarItem::Info => "Info panel",
            ToolbarItem::Settings => "Settings",
        }
    }
    /// Buttons that sit together at the right of the toolbar, in the order
    /// the person chose. Back/Forward and Views keep their own places.
    pub fn in_tool_group(self) -> bool {
        !matches!(self, ToolbarItem::Navigation | ToolbarItem::Views)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SidebarSection {
    Favorites,
    Locations,
    Tools,
}

impl SidebarSection {
    pub const ALL: [SidebarSection; 3] = [
        SidebarSection::Favorites,
        SidebarSection::Locations,
        SidebarSection::Tools,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SidebarSection::Favorites => "Favorites",
            SidebarSection::Locations => "This PC, Network and WSL",
            SidebarSection::Tools => "Tools",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot<T> {
    pub item: T,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub toolbar: Vec<Slot<ToolbarItem>>,
    pub sidebar: Vec<Slot<SidebarSection>>,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            toolbar: ToolbarItem::ALL.iter().map(|&item| Slot { item, shown: true }).collect(),
            sidebar: SidebarSection::ALL.iter().map(|&item| Slot { item, shown: true }).collect(),
        }
    }
}

/// Each item once, in the saved order, with any item the saved list lacks
/// (added in a later version) shown at the end.
fn complete<T: Copy + PartialEq>(saved: &[Slot<T>], all: &[T]) -> Vec<Slot<T>> {
    let mut out: Vec<Slot<T>> = Vec::with_capacity(all.len());
    for slot in saved {
        if all.contains(&slot.item) && !out.iter().any(|s| s.item == slot.item) {
            out.push(*slot);
        }
    }
    for &item in all {
        if !out.iter().any(|s| s.item == item) {
            out.push(Slot { item, shown: true });
        }
    }
    out
}

/// Move the item at `from` to `to`, shifting the ones between.
pub fn move_slot<T>(slots: &mut Vec<Slot<T>>, from: usize, to: usize) -> bool {
    if from == to || from >= slots.len() || to >= slots.len() {
        return false;
    }
    let slot = slots.remove(from);
    slots.insert(to, slot);
    true
}

impl Layout {
    pub fn toolbar(&self) -> Vec<Slot<ToolbarItem>> {
        complete(&self.toolbar, &ToolbarItem::ALL)
    }
    pub fn sidebar(&self) -> Vec<Slot<SidebarSection>> {
        complete(&self.sidebar, &SidebarSection::ALL)
    }
    pub fn shows(&self, item: ToolbarItem) -> bool {
        self.toolbar().iter().any(|s| s.item == item && s.shown)
    }
    /// The right-hand tool buttons to draw, in order.
    pub fn tool_group(&self) -> Vec<ToolbarItem> {
        self.toolbar()
            .into_iter()
            .filter(|s| s.shown && s.item.in_tool_group())
            .map(|s| s.item)
            .collect()
    }
    /// The sidebar sections to draw, in order.
    pub fn sections(&self) -> Vec<SidebarSection> {
        self.sidebar().into_iter().filter(|s| s.shown).map(|s| s.item).collect()
    }
    pub fn is_default(&self) -> bool {
        self.toolbar() == Layout::default().toolbar && self.sidebar() == Layout::default().sidebar
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_layout_keeps_its_order_and_gains_new_items() {
        let saved = Layout {
            toolbar: vec![
                Slot { item: ToolbarItem::Settings, shown: true },
                Slot { item: ToolbarItem::Sort, shown: false },
                Slot { item: ToolbarItem::Settings, shown: false },
            ],
            sidebar: vec![Slot { item: SidebarSection::Tools, shown: true }],
        };
        let toolbar = saved.toolbar();
        assert_eq!(toolbar.len(), ToolbarItem::ALL.len());
        assert_eq!(toolbar[0], Slot { item: ToolbarItem::Settings, shown: true });
        assert_eq!(toolbar[1], Slot { item: ToolbarItem::Sort, shown: false });
        assert_eq!(
            saved.tool_group(),
            vec![ToolbarItem::Settings, ToolbarItem::Hidden, ToolbarItem::Info]
        );
        assert!(!saved.shows(ToolbarItem::Sort));
        assert_eq!(
            saved.sections(),
            vec![SidebarSection::Tools, SidebarSection::Favorites, SidebarSection::Locations]
        );
    }

    #[test]
    fn moving_shifts_the_items_between() {
        let mut slots = Layout::default().sidebar;
        assert!(move_slot(&mut slots, 2, 0));
        assert_eq!(
            slots.iter().map(|s| s.item).collect::<Vec<_>>(),
            vec![SidebarSection::Tools, SidebarSection::Favorites, SidebarSection::Locations]
        );
        assert!(!move_slot(&mut slots, 0, 0));
        assert!(!move_slot(&mut slots, 0, 9));
    }

    #[test]
    fn old_settings_without_a_layout_read_as_the_default() {
        let layout: Layout = serde_json::from_str("{}").unwrap();
        assert!(layout.is_default());
    }
}
