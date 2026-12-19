# Seek's changes to gpui-kit

Vendored from longbridge/gpui-kit 1.0.0 (commit `18cbaf6`, 2026-12-15): the
`assets`, `base`, `component` and `component-macros` crates, with the
Apache-2.0 license and original notices kept. The workspace manifest lists only
these four members. Every crate builds against GPUI 0.3.0 from crates.io, as
upstream does.

Seek's earlier 0.7.1 patches were ported by intent rather than applied blindly.
Upstream now covers several of them, so these were dropped:

- Static caret: replaced by kit 1.0's `Theme::cursor_blink`. Seek sets
  `CursorBlink::steady()`, so a focused field starts no timers.
- Task-list checkboxes: replaced by kit 1.0's `TextView::on_task_toggle`.
- Button `border`, table right-click row reset and the `gpui` crate-name lookup
  in `component-macros`.

Still carried, each marked `Seek:` in the source:

- `theme/mono_font.rs`: checks whether a family is installed by the family it
  resolves to, not by also resolving a family that cannot exist. On Windows a
  font miss rebuilt DirectWrite's system font collection, which cost 530 ms of
  every start-up.
- `InputBaseState::decorate_existing_text`: adds token chips without
  resetting the cursor, selection or undo history.
- Focus on mouse down in `input/base/state.rs`, so the first click can
  drag-select in read-only previews.
- Line-number gutter in `input/base/element.rs`:
  - 12 px fold column, numbers from one digit, centred in their column;
  - softer number colours;
  - a 1 px separator.
- Task checkbox tick and fill fade over 220 ms (`text/node.rs`).
- Checkbox fill springs in, not swaps (`checkbox.rs`).
- `PopupMenu`:
  - `item_height` and `scrollbar_visible` options;
  - 13 px text, 10 px row padding, 1 px separators, 12 px radius, 200 px
    minimum width;
  - a 70 ms settle as it opens, starting at 85% opacity;
  - the submenu chevron points to the side the submenu opened on;
  - submenus built outside a menu's own context (`PopupMenu::build`) are
    linked to their parent when the menu opens, so hovering keeps them open
    and clicking an item closes the whole menu;
  - 12 px gap between a row's icon and its label;
  - `handled()`: an empty menu so marked (the app showed another menu
    instead) ends the search for a menu, so no outer trigger's menu opens.
- Command palette: 34 px rows and a 48 px query field.
- Search panel: a 30 px field with 28 px toggle buttons.
- Input context menu: hides Go to Definition and Code Actions when the editor
  offers neither.
- Native menus: drawn by GPUI on Windows, so they match Seek's own menus.
- `DataTable::focus_indicator`: kept as a name for `focus_ring`.
- Small sizing and colour tweaks in `sizing.rs`, `button.rs`, `table/state.rs`
  and `table/delegate.rs` (a `background_menu` for empty table space).
- `TableDelegate::draws_row_states`: a delegate that draws its rows' selected
  and right-clicked states itself turns off the table's square right-click
  outline.
- `TableDelegate::trailing_rows`: blank rows after the last row, so a full
  list keeps empty space for the background menu.
