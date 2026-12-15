//! Behavior shared by the menus drawn as overlays: the InputSelector and
//! the launcher. Both show one line of help text on row 0 followed by one
//! entry per row, can be driven from the keyboard or the mouse, and need
//! the two not to get in each other's way.
use termwiz::input::MouseButtons;

/// What a mouse event means for a menu
#[derive(Debug, PartialEq, Eq)]
pub enum MouseAction {
    Nothing,
    /// Select the entry under the mouse
    Highlight,
    /// Activate the entry under the mouse
    Activate,
    /// Scroll one row (up when `up`), then select the entry under the mouse
    Scroll {
        up: bool,
    },
}

/// Turns the raw mouse reports of an overlay into menu actions.
///
/// An overlay receives a press, a drag with the button held, and a plain
/// move all as the same kind of report, and a release as a report with no
/// buttons (see `TermWizTerminalPane::mouse_event`); this keeps the state
/// needed to tell them apart.
#[derive(Debug, Default)]
pub struct MenuMouse {
    /// The cell the mouse was last seen in. Hovering only moves the
    /// selection when the mouse moves to another cell, so a mouse resting
    /// over the list neither fights the arrow keys nor picks an entry in a
    /// menu that just opened beneath it.
    cell: Option<(u16, u16)>,
    /// The left button went down in this menu. Its release activates the
    /// entry under the mouse, as in a menu of any other program; a release
    /// whose press happened elsewhere (in the menu this one replaced, on the
    /// tab bar) is ignored.
    left_down: bool,
}

impl MenuMouse {
    pub fn action(&mut self, x: u16, y: u16, buttons: MouseButtons) -> MouseAction {
        let moved = self.cell.map_or(false, |cell| cell != (x, y));
        self.cell = Some((x, y));

        if buttons.contains(MouseButtons::VERT_WHEEL) {
            MouseAction::Scroll {
                up: buttons.contains(MouseButtons::WHEEL_POSITIVE),
            }
        } else if buttons == MouseButtons::LEFT {
            // A press, or a drag with the button held: follow the mouse
            self.left_down = true;
            MouseAction::Highlight
        } else if buttons == MouseButtons::NONE {
            if std::mem::take(&mut self.left_down) {
                MouseAction::Activate
            } else if moved {
                MouseAction::Highlight
            } else {
                MouseAction::Nothing
            }
        } else {
            // Right and middle buttons do nothing; Esc closes the menu
            MouseAction::Nothing
        }
    }
}

/// The index of the entry shown on screen row `y`, if any.
/// Rows `1..=max_items + 1` show entries from `top_row` on.
pub fn entry_at_row(y: u16, top_row: usize, max_items: usize, len: usize) -> Option<usize> {
    let row = (y as usize).checked_sub(1)?;
    if row > max_items {
        return None;
    }
    let idx = top_row + row;
    (idx < len).then_some(idx)
}

/// The first row to show when scrolling one row from `top_row`
pub fn scroll(top_row: usize, up: bool, max_items: usize, len: usize) -> usize {
    if up {
        top_row.saturating_sub(1)
    } else {
        (top_row + 1).min(len.saturating_sub(max_items + 1))
    }
}

/// Select entry `idx`, clamped to the list, and scroll so that it is shown.
/// Returns the new `(active_idx, top_row)`.
pub fn select(idx: usize, top_row: usize, max_items: usize, len: usize) -> (usize, usize) {
    let active = idx.min(len.saturating_sub(1));
    let top = if active < top_row {
        active
    } else if active > top_row + max_items {
        active - max_items
    } else {
        top_row
    };
    (active, top)
}

/// Add the key `c` to the label typed so far. A key that neither is a
/// label nor starts one (say, pressed by mistake) starts over from that
/// key, rather than leaving every later key appended to a selection that
/// can never match. Returns the position of the label now typed, if any.
pub fn type_label_key(selection: &mut String, labels: &[String], c: char) -> Option<usize> {
    selection.push(c);
    if !labels.iter().any(|l| l.starts_with(selection.as_str())) {
        *selection = c.to_string();
    }
    labels.iter().position(|l| *l == *selection)
}

/// How far PageUp/PageDown move
pub fn page_size(max_items: usize) -> usize {
    max_items.max(1)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn hover_needs_movement() {
        let mut m = MenuMouse::default();
        // The first report only tells where the mouse is
        assert_eq!(m.action(3, 2, MouseButtons::NONE), MouseAction::Nothing);
        // Moving within the same cell changes nothing
        assert_eq!(m.action(3, 2, MouseButtons::NONE), MouseAction::Nothing);
        assert_eq!(m.action(4, 2, MouseButtons::NONE), MouseAction::Highlight);
    }

    #[test]
    fn click_activates_on_release() {
        let mut m = MenuMouse::default();
        assert_eq!(m.action(3, 2, MouseButtons::LEFT), MouseAction::Highlight);
        assert_eq!(m.action(3, 3, MouseButtons::LEFT), MouseAction::Highlight);
        assert_eq!(m.action(3, 3, MouseButtons::NONE), MouseAction::Activate);
        // The next move is a plain move again
        assert_eq!(m.action(3, 4, MouseButtons::NONE), MouseAction::Highlight);
    }

    #[test]
    fn release_without_press_is_ignored() {
        let mut m = MenuMouse::default();
        assert_eq!(m.action(3, 2, MouseButtons::NONE), MouseAction::Nothing);
    }

    #[test]
    fn other_buttons_do_nothing() {
        let mut m = MenuMouse::default();
        assert_eq!(m.action(3, 2, MouseButtons::RIGHT), MouseAction::Nothing);
        assert_eq!(m.action(3, 2, MouseButtons::MIDDLE), MouseAction::Nothing);
        assert_eq!(m.action(3, 2, MouseButtons::NONE), MouseAction::Nothing);
    }

    #[test]
    fn rows() {
        // 4 entries, room for 10
        assert_eq!(entry_at_row(0, 0, 9, 4), None);
        assert_eq!(entry_at_row(1, 0, 9, 4), Some(0));
        assert_eq!(entry_at_row(4, 0, 9, 4), Some(3));
        assert_eq!(entry_at_row(5, 0, 9, 4), None);
        // 20 entries scrolled by 5, rows 1..=10 shown
        assert_eq!(entry_at_row(1, 5, 9, 20), Some(5));
        assert_eq!(entry_at_row(10, 5, 9, 20), Some(14));
        assert_eq!(entry_at_row(11, 5, 9, 20), None);
    }

    #[test]
    fn scrolling() {
        assert_eq!(scroll(0, true, 9, 20), 0);
        assert_eq!(scroll(0, false, 9, 20), 1);
        assert_eq!(scroll(10, false, 9, 20), 10);
        assert_eq!(scroll(0, false, 9, 4), 0);
    }

    #[test]
    fn selecting() {
        assert_eq!(select(3, 0, 9, 20), (3, 0));
        assert_eq!(select(12, 0, 9, 20), (12, 3));
        assert_eq!(select(2, 5, 9, 20), (2, 2));
        assert_eq!(select(usize::MAX, 0, 9, 20), (19, 10));
        assert_eq!(select(1, 0, 9, 0), (0, 0));
    }

    #[test]
    fn label_keys() {
        let labels: Vec<String> = ["1", "2", "3"].iter().map(|s| s.to_string()).collect();
        let mut sel = String::new();
        assert_eq!(type_label_key(&mut sel, &labels, '9'), None);
        // A mistaken key does not get in the way of the next one
        assert_eq!(type_label_key(&mut sel, &labels, '2'), Some(1));

        let labels: Vec<String> = ["aa", "ab"].iter().map(|s| s.to_string()).collect();
        let mut sel = String::new();
        assert_eq!(type_label_key(&mut sel, &labels, 'a'), None);
        assert_eq!(type_label_key(&mut sel, &labels, 'b'), Some(1));
    }
}
