//! A text field of the sidebar: the search boxes, the fields of the forms
//! that add and edit commands and hosts, the API key in the settings, and
//! the AI view's input box. It edits as text boxes do on Windows and macOS:
//! a selection that Shift with the moving keys or the mouse makes, select
//! all, copy, cut and paste (261214). It draws as the AI view's input box
//! does: wrapped text, the selection, the caret, what the input method
//! composes.

use super::ai::wrap;
use super::{Kit, SidebarItem};
use crate::termwindow::box_model::*;
use crate::termwindow::UIItemType;
use config::Dimension;
use std::hash::Hash;
use termwiz::input::KeyCode;
use window::color::LinearRgba;
use window::{Modifiers, RectF};

#[derive(Debug, Clone, Default, Hash)]
pub(super) struct TextField {
    pub text: String,
    /// A byte offset into text
    pub caret: usize,
    /// Where the selection started, a byte offset into text: the selection
    /// is from here to the caret. None, or the caret itself, is none
    pub anchor: Option<usize>,
    /// What the input method is composing
    pub composing: Option<String>,
    /// Shown as dots: passwords, the API key
    pub secret: bool,
    /// Enter is a new line, Ctrl+Enter saves
    pub multiline: bool,
}

/// What a key did to a field
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FieldKey {
    /// It changed the field or moved the caret
    Edited,
    /// Enter in a field of one line, Ctrl+Enter in one of many: done
    Submit,
    /// Gives the keyboard back
    Escape,
    /// To the next field, or the previous one with Shift
    Next,
    Previous,
    /// The clipboard is to be pasted
    Paste,
    /// The selection is to be copied; and then, for Cut, deleted
    /// (`selected_text()`, `delete_selection()`)
    Copy,
    Cut,
    /// Not a key for the field
    Ignored,
}

/// The keys of a text box that act on the selection or the clipboard
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shortcut {
    SelectAll,
    Copy,
    Cut,
    Paste,
}

/// Which of the selection and clipboard keys this is: Ctrl+A, C, X, V on
/// Windows and Linux (Ctrl+Insert, Shift+Delete, Shift+Insert too), Cmd on
/// macOS, where Ctrl+A stays the start of the text as in its text fields
pub(super) fn shortcut(key: &KeyCode, mods: Modifiers) -> Option<Shortcut> {
    let mods = mods.remove_positional_mods();
    let ctrl = mods.contains(Modifiers::CTRL);
    let cmd = mods.contains(Modifiers::SUPER);
    let opt = mods.contains(Modifiers::ALT);
    let shift = mods.contains(Modifiers::SHIFT);
    let primary = if cfg!(target_os = "macos") {
        cmd && !ctrl && !opt
    } else {
        ctrl && !cmd && !opt
    };
    let letter = match key {
        KeyCode::Char(c) => Some(c.to_ascii_lowercase()),
        _ => None,
    };
    match (letter, key) {
        (Some('a'), _) if primary && !shift => Some(Shortcut::SelectAll),
        (Some('c'), _) if primary && !shift => Some(Shortcut::Copy),
        (Some('x'), _) if primary && !shift => Some(Shortcut::Cut),
        (Some('v'), _) if primary => Some(Shortcut::Paste),
        // Pasting with Ctrl+V works on macOS too, as it always did here
        (Some('v'), _) if ctrl && !cmd && !opt => Some(Shortcut::Paste),
        (_, KeyCode::Insert) if ctrl && !shift && !opt => Some(Shortcut::Copy),
        (_, KeyCode::Insert) if shift && !ctrl && !opt => Some(Shortcut::Paste),
        (_, KeyCode::Delete) if shift && !ctrl && !opt && !cmd => Some(Shortcut::Cut),
        _ => None,
    }
}

/// Byte ranges of `text` for a double and a triple click at `offset`: the
/// word (a run of ASCII letters, digits and `_`; a run of other letters such
/// as Chinese, up to a punctuation mark; a run of spaces; or one mark) and
/// the line between line breaks
pub(super) fn word_at(text: &str, offset: usize) -> (usize, usize) {
    #[derive(PartialEq)]
    enum Class {
        Word,
        Wide,
        Space,
        Mark,
    }
    let class = |c: char| {
        if c.is_ascii_alphanumeric() || c == '_' {
            Class::Word
        } else if c.is_whitespace() {
            Class::Space
        } else if !c.is_ascii() && c.is_alphanumeric() {
            Class::Wide
        } else {
            Class::Mark
        }
    };
    let offset = offset.min(text.len());
    // The char at the offset, or the one before it at the end of a line
    let (at, c) = match text[offset..].chars().next().filter(|c| *c != '\n') {
        Some(c) => (offset, c),
        None => match text[..offset].char_indices().next_back() {
            Some((i, c)) if c != '\n' => (i, c),
            _ => return (offset, offset),
        },
    };
    let which = class(c);
    if which == Class::Mark {
        return (at, at + c.len_utf8());
    }
    let start = text[..at]
        .char_indices()
        .rev()
        .find(|(_, c)| class(*c) != which || *c == '\n')
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| class(*c) != which || *c == '\n')
        .map(|(i, _)| at + i)
        .unwrap_or(text.len());
    (start, end)
}

pub(super) fn line_at(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = text[offset..]
        .find('\n')
        .map(|i| offset + i)
        .unwrap_or(text.len());
    (start, end)
}

impl TextField {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            caret: text.len(),
            ..Self::default()
        }
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn multiline(mut self) -> Self {
        self.multiline = true;
        self
    }

    pub fn set(&mut self, text: &str) {
        self.text = text.to_string();
        self.caret = self.text.len();
        self.anchor = None;
        self.composing = None;
    }

    pub fn clear(&mut self) {
        self.set("");
    }

    /// Text typed or pasted, in place of the selection
    pub fn insert(&mut self, text: &str) {
        let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
        if !self.multiline {
            // A pasted line break would make it two lines
            text = text.trim_end_matches('\n').replace('\n', " ");
            text = text.replace('\t', " ");
        }
        self.delete_selection();
        self.text.insert_str(self.caret, &text);
        self.caret += text.len();
    }

    /// The selected byte range, if anything is selected
    pub fn selection(&self) -> Option<std::ops::Range<usize>> {
        let anchor = self.anchor?.min(self.text.len());
        let caret = self.caret.min(self.text.len());
        match anchor.cmp(&caret) {
            std::cmp::Ordering::Less => Some(anchor..caret),
            std::cmp::Ordering::Greater => Some(caret..anchor),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// The selected text, to copy; never that of a secret
    pub fn selected_text(&self) -> Option<String> {
        if self.secret {
            return None;
        }
        self.selection().map(|r| self.text[r].to_string())
    }

    /// Deletes the selection; true if there was one
    pub fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some(range) => {
                self.caret = range.start;
                self.text.replace_range(range, "");
                self.anchor = None;
                true
            }
            None => {
                self.anchor = None;
                false
            }
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    /// Selects a byte range, the caret at its end
    pub fn select(&mut self, start: usize, end: usize) {
        self.anchor = Some(start.min(self.text.len()));
        self.caret = end.min(self.text.len());
    }

    /// Moves the caret; with `extend`, the selection goes along, as with
    /// Shift or a drag of the mouse
    pub fn move_to(&mut self, to: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
        self.caret = to.min(self.text.len());
    }

    pub fn set_composing(&mut self, composing: Option<String>) {
        self.composing = composing.filter(|s| !s.is_empty());
    }

    fn prev_boundary(&self) -> usize {
        self.text[..self.caret]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_boundary(&self) -> usize {
        self.text[self.caret..]
            .chars()
            .next()
            .map(|c| self.caret + c.len_utf8())
            .unwrap_or(self.caret)
    }

    fn word_start(&self) -> usize {
        let before = &self.text[..self.caret];
        let trimmed = before.trim_end();
        let ascii_word = |c: char| c.is_alphanumeric() && c.is_ascii();
        match trimmed.char_indices().next_back() {
            Some((i, c)) if ascii_word(c) => trimmed[..i]
                .char_indices()
                .rev()
                .find(|(_, c)| !ascii_word(*c))
                .map(|(j, c)| j + c.len_utf8())
                .unwrap_or(0),
            Some((i, _)) => i,
            None => 0,
        }
    }

    fn word_end(&self) -> usize {
        let after = &self.text[self.caret..];
        let skipped = after.len() - after.trim_start().len();
        let rest = &after[skipped..];
        let ascii_word = |c: char| c.is_alphanumeric() && c.is_ascii();
        let len = match rest.chars().next() {
            Some(c) if ascii_word(c) => rest
                .char_indices()
                .find(|(_, c)| !ascii_word(*c))
                .map(|(j, _)| j)
                .unwrap_or(rest.len()),
            Some(c) => c.len_utf8(),
            None => 0,
        };
        self.caret + skipped + len
    }

    fn line_start(&self) -> usize {
        self.text[..self.caret].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    fn line_end(&self) -> usize {
        self.text[self.caret..]
            .find('\n')
            .map(|i| self.caret + i)
            .unwrap_or(self.text.len())
    }

    /// The caret one line up or down, at about the same column (in chars)
    fn vertical(&self, down: bool) -> usize {
        let start = self.line_start();
        let column = self.text[start..self.caret].chars().count();
        let target_start = if down {
            match self.text[self.caret..].find('\n') {
                Some(i) => self.caret + i + 1,
                None => return self.text.len(),
            }
        } else {
            if start == 0 {
                return 0;
            }
            self.text[..start - 1].rfind('\n').map(|i| i + 1).unwrap_or(0)
        };
        let line_end = self.text[target_start..]
            .find('\n')
            .map(|i| target_start + i)
            .unwrap_or(self.text.len());
        self.text[target_start..line_end]
            .char_indices()
            .nth(column)
            .map(|(i, _)| target_start + i)
            .unwrap_or(line_end)
    }

    /// The selection in the text as drawn (`shown()`): none while the input
    /// method composes, which takes the selection's place when it is done
    pub fn shown_selection(&self) -> Option<(usize, usize)> {
        if self.composing.is_some() {
            return None;
        }
        let range = self.selection()?;
        if self.secret {
            let dots = |offset: usize| self.text[..offset].chars().count() * '•'.len_utf8();
            Some((dots(range.start), dots(range.end)))
        } else {
            Some((range.start, range.end))
        }
    }

    /// The text as drawn, and where the caret is in it: what the input
    /// method composes is in it, dots stand for a secret
    pub fn shown(&self) -> (String, usize) {
        let (text, caret) = match &self.composing {
            Some(composing) => {
                let mut s = self.text.clone();
                s.insert_str(self.caret, composing);
                (s, self.caret + composing.len())
            }
            None => (self.text.clone(), self.caret),
        };
        if self.secret {
            let dot = '•';
            let before = text[..caret].chars().count();
            let all = text.chars().count();
            (
                std::iter::repeat(dot).take(all).collect(),
                before * dot.len_utf8(),
            )
        } else {
            (text, caret)
        }
    }

    /// A key that is no key assignment, while the field has the keyboard
    pub fn key(&mut self, key: &KeyCode, mods: Modifiers) -> FieldKey {
        if let Some(shortcut) = shortcut(key, mods) {
            return match shortcut {
                Shortcut::SelectAll => {
                    self.select_all();
                    FieldKey::Edited
                }
                Shortcut::Copy => FieldKey::Copy,
                Shortcut::Cut => FieldKey::Cut,
                Shortcut::Paste => FieldKey::Paste,
            };
        }
        let mods = mods.remove_positional_mods();
        let ctrl = mods.contains(Modifiers::CTRL);
        let cmd = mods.contains(Modifiers::SUPER);
        let opt = mods.contains(Modifiers::ALT);
        let alt = opt || cmd;
        let shift = mods.contains(Modifiers::SHIFT);
        let selection = self.selection();
        // Where a moving key takes the caret; with Shift, the selection
        // goes along
        let to = match key {
            KeyCode::LeftArrow if cmd => Some(self.line_start()),
            KeyCode::RightArrow if cmd => Some(self.line_end()),
            KeyCode::LeftArrow if opt || ctrl => Some(self.word_start()),
            KeyCode::RightArrow if opt || ctrl => Some(self.word_end()),
            KeyCode::UpArrow if cmd => Some(0),
            KeyCode::DownArrow if cmd => Some(self.text.len()),
            // Left and Right without Shift go to that side of a selection
            KeyCode::LeftArrow if !shift && selection.is_some() => selection.as_ref().map(|r| r.start),
            KeyCode::RightArrow if !shift && selection.is_some() => selection.as_ref().map(|r| r.end),
            KeyCode::LeftArrow => Some(self.prev_boundary()),
            KeyCode::RightArrow => Some(self.next_boundary()),
            KeyCode::UpArrow if self.multiline => Some(self.vertical(false)),
            KeyCode::DownArrow if self.multiline => Some(self.vertical(true)),
            KeyCode::Home => Some(self.line_start()),
            KeyCode::End => Some(self.line_end()),
            // The start and the end as in macOS text fields; on Windows,
            // Ctrl+A selects all (`shortcut()`)
            KeyCode::Char('a') | KeyCode::Char('A') if ctrl && !alt => Some(0),
            KeyCode::Char('e') | KeyCode::Char('E') if ctrl && !alt => Some(self.text.len()),
            _ => None,
        };
        if let Some(to) = to {
            self.move_to(to, shift);
            return FieldKey::Edited;
        }
        match key {
            KeyCode::Enter if self.multiline && !(ctrl || cmd) => self.insert("\n"),
            KeyCode::Enter => return FieldKey::Submit,
            KeyCode::Escape => return FieldKey::Escape,
            KeyCode::Tab => {
                return if shift {
                    FieldKey::Previous
                } else {
                    FieldKey::Next
                }
            }
            KeyCode::Backspace if self.delete_selection() => {}
            KeyCode::Backspace => {
                let to = if cmd {
                    self.line_start()
                } else if ctrl || opt {
                    self.word_start()
                } else {
                    self.prev_boundary()
                };
                self.text.replace_range(to..self.caret, "");
                self.caret = to;
            }
            KeyCode::Delete if self.delete_selection() => {}
            KeyCode::Delete => {
                let to = self.next_boundary();
                self.text.replace_range(self.caret..to, "");
            }
            KeyCode::UpArrow | KeyCode::DownArrow => return FieldKey::Ignored,
            KeyCode::Char('u') | KeyCode::Char('U') if ctrl && !alt => self.clear(),
            KeyCode::Char(c)
                if !c.is_control()
                    && ((!ctrl && !alt) || (alt && !c.is_ascii_alphanumeric())) =>
            {
                let mut buf = [0u8; 4];
                self.insert(c.encode_utf8(&mut buf));
            }
            _ => return FieldKey::Ignored,
        }
        FieldKey::Edited
    }
}

/// How tall a field's box is for its text at a width, in lines: one for a
/// field of one line, `min..=max` for one of many
pub(super) fn field_lines(
    kit: &Kit,
    window: &::window::Window,
    field: &TextField,
    text_width: f32,
    min: usize,
    max: usize,
) -> usize {
    if !field.multiline {
        return 1;
    }
    let (shown, _) = field.shown();
    wrap(&kit.font, window, &shown, text_width)
        .lines
        .len()
        .clamp(min.max(1), max.max(min).max(1))
}

pub(super) struct DrawnField {
    pub elements: Vec<ComputedElement>,
    /// Where the caret is, while the field has the keyboard
    pub caret: Option<RectF>,
}

impl crate::TermWindow {
    /// Draws a field in `rect`: a rounded box, outlined in the accent color
    /// while it has the keyboard, its text wrapped and scrolled to
    /// the caret, or the placeholder when it is empty
    pub(super) fn draw_field(
        &mut self,
        kit: &Kit,
        rect: RectF,
        field: &TextField,
        focused: bool,
        placeholder: &str,
        item: SidebarItem,
        left_inset: f32,
    ) -> anyhow::Result<DrawnField> {
        let window = match self.window.clone() {
            Some(window) => window,
            None => {
                return Ok(DrawnField {
                    elements: vec![],
                    caret: None,
                })
            }
        };
        let colors = &kit.colors;
        let cell_height = kit.cell_height();
        let line = (cell_height + kit.px(5.)).round();
        let pad_x = kit.px(10.);
        let text_width = (rect.width() - 2. * pad_x - left_inset).max(kit.px(20.));
        let visible = (((rect.height() - kit.px(4.)) / line).floor() as usize).max(1);
        let pad_y = ((rect.height() - visible as f32 * line) / 2.).floor().max(0.);
        let mut out = vec![];

        let bg = colors.hover;
        let border = if focused { colors.accent } else { bg };
        let radius = kit.px(super::RADIUS);
        out.push(kit.layout(self, &rounded(kit, &rect, border, radius), rect)?);
        let inner = rect.inflate(-1., -1.);
        out.push(kit.layout(
            self,
            &rounded(kit, &inner, bg, radius - 1.).item_type(UIItemType::Sidebar(item)),
            inner,
        )?);

        let (shown, caret) = field.shown();
        let text_left = rect.min_x() + pad_x + left_inset;
        let text_top = rect.min_y() + pad_y;
        let text_color = |color: LinearRgba| ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::TRANSPARENT.into(),
            text: color.into(),
        };
        if shown.is_empty() && !placeholder.is_empty() {
            let mut element = Element::new(&kit.font, ElementContent::Text(placeholder.to_string()))
                .max_width(Some(Dimension::Pixels(text_width)))
                .colors(text_color(colors.dim));
            element.ellipsis = true;
            out.push(kit.layout(
                self,
                &element,
                euclid::rect(
                    text_left,
                    text_top + ((line - cell_height) / 2.).floor(),
                    text_width + kit.px(4.),
                    line,
                ),
            )?);
        }
        let wrapped = wrap(&kit.font, &window, &shown, text_width);
        let caret_line = wrapped
            .lines
            .iter()
            .rposition(|l| l.start <= caret)
            .unwrap_or(0);
        let first_line = (caret_line + 1).saturating_sub(visible);
        let mut caret_rect = None;
        let selection = field.shown_selection();
        for (i, l) in wrapped
            .lines
            .iter()
            .enumerate()
            .skip(first_line)
            .take(visible)
        {
            let y = text_top + (i - first_line) as f32 * line;
            if let Some(rect) = selection_rect(kit, &shown, l, selection, text_left, y, line) {
                out.push(kit.layout(self, &kit.block(&rect, colors.selection, None), rect)?);
            }
            let text = shown[l.start..l.end].to_string();
            if !text.is_empty() {
                out.push(kit.layout(
                    self,
                    &Element::new(&kit.font, ElementContent::Text(text))
                        .colors(text_color(colors.bright)),
                    euclid::rect(
                        text_left,
                        y + ((line - cell_height) / 2.).floor(),
                        text_width + kit.px(8.),
                        line,
                    ),
                )?);
            }
            if i == caret_line {
                let x = text_left + l.x_of(caret);
                caret_rect = Some(euclid::rect(
                    x,
                    y + kit.px(3.),
                    kit.px(1.5).max(1.),
                    line - kit.px(6.),
                ));
            }
        }
        let caret = if focused { caret_rect } else { None };
        if let Some(rect) = caret {
            out.push(kit.layout(self, &kit.block(&rect, colors.bright, None), rect)?);
        }
        Ok(DrawnField {
            elements: out,
            caret,
        })
    }
}

/// Where the selected part of a wrapped line is drawn, the line's text
/// starting at `left`, the line `top` to `top + height`: `selection` is a
/// byte range of `text`, which the line was wrapped from; its end may be
/// past the text, when the selection goes on after it. A selected line
/// break shows as a bit of selection after the line's text.
pub(super) fn selection_rect(
    kit: &Kit,
    text: &str,
    line: &super::ai::WrappedLine,
    selection: Option<(usize, usize)>,
    left: f32,
    top: f32,
    height: f32,
) -> Option<RectF> {
    let (start, end) = selection?;
    let from = start.max(line.start);
    let to = end.min(line.end);
    // The selection goes on past the line break at this line's end, not
    // past where a long line was wrapped
    let breaks = line.end >= text.len() || text.as_bytes()[line.end] == b'\n';
    let past_end = end > line.end && start <= line.end && breaks;
    if from > to || (from == to && !past_end) {
        return None;
    }
    let x0 = line.x_of(from);
    let mut x1 = line.x_of(to);
    if past_end {
        x1 += kit.px(5.);
    }
    Some(euclid::rect(
        left + x0,
        top + kit.px(1.),
        (x1 - x0).max(1.),
        height - kit.px(2.),
    ))
}

/// A rounded box in a color: the outline of a field is one in the border
/// color with one in the background inside it, as rounded corners are
/// filled with the border color
pub(super) fn rounded(kit: &Kit, rect: &RectF, color: LinearRgba, radius: f32) -> Element {
    let mut c = ElementColors {
        border: BorderColor::default(),
        bg: color.into(),
        text: kit.colors.text.into(),
    };
    super::border_follows_bg(&mut c);
    let mut element = Element::new(&kit.font, ElementContent::Text(String::new()))
        .display(DisplayType::Block)
        .min_width(Some(Dimension::Pixels(rect.width() - 2.)))
        .min_height(Some(Dimension::Pixels(rect.height() - 2.)))
        .border(BoxDimension::new(Dimension::Pixels(1.)))
        .colors(c);
    element.border_corners = Some(super::rounded_corners(Dimension::Pixels(radius)));
    element
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn edits() {
        let mut f = TextField::new("ssh root");
        assert_eq!(f.key(&KeyCode::Backspace, Modifiers::CTRL), FieldKey::Edited);
        assert_eq!(f.text, "ssh ");
        f.insert("a\nb");
        assert_eq!(f.text, "ssh a b", "one line: a line break is a space");
        let mut m = TextField::new("ab\ncdef").multiline();
        m.caret = 5; // c d|e
        m.key(&KeyCode::UpArrow, Modifiers::NONE);
        assert_eq!(m.caret, 2, "up keeps the column, or the line's end");
        assert_eq!(m.key(&KeyCode::Enter, Modifiers::NONE), FieldKey::Edited);
        assert_eq!(m.text, "ab\n\ncdef");
        assert_eq!(m.key(&KeyCode::Enter, Modifiers::CTRL), FieldKey::Submit);
        let s = TextField::new("密碼x").secret();
        let (shown, caret) = s.shown();
        assert_eq!(shown, "•••");
        assert_eq!(caret, 3 * '•'.len_utf8());
    }

    #[test]
    fn words() {
        let mut f = TextField::new("git  status 中文。x");
        f.caret = 0;
        let stops: Vec<usize> = std::iter::from_fn(|| {
            let end = f.word_end();
            (end != f.caret).then(|| {
                f.caret = end;
                end
            })
        })
        .collect();
        // "git", "  status", "中", "文", "。", "x"
        assert_eq!(stops, vec![3, 11, 15, 18, 21, 22]);
        let back: Vec<usize> = std::iter::from_fn(|| {
            let start = f.word_start();
            (start != f.caret).then(|| {
                f.caret = start;
                start
            })
        })
        .collect();
        assert_eq!(back, vec![21, 18, 15, 12, 5, 0]);
    }

    /// The primary modifier of the selection and clipboard keys
    fn primary() -> Modifiers {
        if cfg!(target_os = "macos") {
            Modifiers::SUPER
        } else {
            Modifiers::CTRL
        }
    }

    #[test]
    fn selections() {
        let mut f = TextField::new("ssh root@host");
        assert_eq!(f.key(&KeyCode::Char('a'), primary()), FieldKey::Edited);
        assert_eq!(f.selected_text().as_deref(), Some("ssh root@host"));
        assert_eq!(f.key(&KeyCode::Char('c'), primary()), FieldKey::Copy);
        // Typing replaces the selection
        f.key(&KeyCode::Char('x'), Modifiers::NONE);
        assert_eq!((f.text.as_str(), f.caret, f.selection()), ("x", 1, None));

        let mut f = TextField::new("ssh root@host");
        f.caret = 3;
        f.key(&KeyCode::RightArrow, Modifiers::SHIFT);
        f.key(&KeyCode::RightArrow, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!(f.selected_text().as_deref(), Some(" root"));
        // Left without Shift goes to the selection's start
        f.key(&KeyCode::LeftArrow, Modifiers::NONE);
        assert_eq!((f.caret, f.selection()), (3, None));
        f.key(&KeyCode::End, Modifiers::SHIFT);
        assert_eq!(f.key(&KeyCode::Char('x'), primary()), FieldKey::Cut);
        assert_eq!(f.selected_text().as_deref(), Some(" root@host"));
        f.delete_selection();
        assert_eq!(f.text, "ssh");
        // Backspace deletes the selection, not a char before it
        f.key(&KeyCode::Home, Modifiers::SHIFT);
        f.key(&KeyCode::Backspace, Modifiers::NONE);
        assert_eq!((f.text.as_str(), f.caret), ("", 0));

        // Pasted text replaces the selection
        let mut f = TextField::new("a b c");
        f.select(2, 3);
        f.insert("中");
        assert_eq!(f.text, "a 中 c");

        // A secret is selected as dots, and never copied
        let mut s = TextField::new("密碼x").secret();
        s.select_all();
        assert_eq!(s.selected_text(), None);
        assert_eq!(s.shown_selection(), Some((0, 3 * '•'.len_utf8())));

        assert_eq!(shortcut(&KeyCode::Insert, Modifiers::SHIFT), Some(Shortcut::Paste));
        assert_eq!(shortcut(&KeyCode::Insert, Modifiers::CTRL), Some(Shortcut::Copy));
        assert_eq!(shortcut(&KeyCode::Char('c'), Modifiers::CTRL | Modifiers::SHIFT), None);
    }

    #[test]
    fn words_and_lines_to_select() {
        let text = "git status 中文。x\n第二行";
        let at = |s: &str| text.find(s).unwrap();
        let word = |offset| {
            let (a, b) = word_at(text, offset);
            &text[a..b]
        };
        assert_eq!(word(at("tus")), "status");
        assert_eq!(word(at(" status")), " ");
        assert_eq!(word(at("文")), "中文");
        assert_eq!(word(at("。")), "。");
        // At the end of a line, the word before it
        assert_eq!(word(at("\n")), "x");
        assert_eq!(word(text.len()), "第二行");
        let (a, b) = line_at(text, at("二"));
        assert_eq!(&text[a..b], "第二行");
        let (a, b) = line_at(text, 0);
        assert_eq!(&text[a..b], "git status 中文。x");
    }
}
