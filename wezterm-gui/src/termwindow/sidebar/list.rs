//! What the commands and hosts views have in common: a search box with a
//! button to add something next to it, a line of small print, then groups
//! that fold, with rows of two lines whose buttons show under the mouse; a
//! message at the bottom.

use super::field::{rounded, TextField};
use super::icons::*;
use super::{Kit, SidebarItem};
use crate::customglyph::Poly;
use crate::termwindow::box_model::*;
use crate::termwindow::UIItemType;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;
use window::color::LinearRgba;
use window::RectF;

/// Sizes in pixels at 96 dpi
/// With the space above it
const SECTION_HEIGHT: f32 = 36.;
const MARGIN: f32 = 12.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListItem {
    /// The empty part of the panel
    Background,
    /// A button of the header, by its number
    Header(u8),
    /// The bar of the pane: gives the keyboard back to the terminal
    Context,
    Search,
    SearchClear,
    Row(usize),
    /// A button of a row, by its number
    Action(usize, u8),
    Form(FormItem),
    /// The line of the message
    Message,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormItem {
    Background,
    Field(usize),
    /// An option of a field with options
    Choice(usize, usize),
    Save,
    Cancel,
    Delete,
}

#[derive(Debug, Clone)]
pub(super) enum Row {
    Section {
        key: String,
        title: String,
        count: usize,
        open: bool,
        /// A note before the count: the environment the group is for
        note: String,
    },
    Item {
        id: String,
        title: String,
        sub: String,
        /// On the right, when the mouse isn't over it
        tag: Option<(String, LinearRgba)>,
        actions: Vec<(&'static [Poly], u8)>,
        selected: bool,
    },
}

impl Hash for Row {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            Row::Section {
                key,
                count,
                open,
                note,
                ..
            } => {
                key.hash(h);
                count.hash(h);
                open.hash(h);
                note.hash(h);
            }
            Row::Item {
                id,
                title,
                sub,
                tag,
                selected,
                ..
            } => {
                id.hash(h);
                title.hash(h);
                sub.hash(h);
                tag.as_ref().map(|t| &t.0).hash(h);
                selected.hash(h);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ListState {
    pub search: TextField,
    /// Groups folded or unfolded by hand; the others as the view decides
    pub collapsed: HashMap<String, bool>,
    /// The first row shown
    pub scroll: usize,
    pub max_scroll: usize,
    pub hover: Option<usize>,
    pub selected: Option<String>,
    pub last_click: Option<(usize, Instant)>,
    /// A line at the bottom: what happened, or what went wrong (true)
    pub message: Option<(String, bool)>,
    /// The rows of the last layout, for the mouse
    pub rows: Vec<Row>,
    /// Scroll to the selected item once the rows are made again: after
    /// it was saved
    pub reveal: bool,
}

impl ListState {
    pub fn hash_state<H: Hasher>(&self, h: &mut H) {
        self.search.hash(h);
        self.scroll.hash(h);
        self.hover.hash(h);
        self.selected.hash(h);
        self.message.hash(h);
        self.rows.hash(h);
    }

    /// Whether a group shows its rows: searching shows all, then what was
    /// chosen by hand, then the default
    pub fn is_open(&self, key: &str, default: bool) -> bool {
        if !self.search.text.trim().is_empty() {
            return true;
        }
        match self.collapsed.get(key) {
            Some(collapsed) => !collapsed,
            None => default,
        }
    }

    /// The words of the search, lower case
    pub fn terms(&self) -> Vec<String> {
        self.search
            .text
            .split_whitespace()
            .map(|t| t.to_lowercase())
            .collect()
    }

    /// The ids of the items, in order, for moving with the arrow keys
    pub fn item_ids(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter_map(|r| match r {
                Row::Item { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Selects the item before or after the selected one, and scrolls to it
    pub fn move_selection(&mut self, down: bool) {
        let ids = self.item_ids();
        if ids.is_empty() {
            return;
        }
        let pos = self
            .selected
            .as_ref()
            .and_then(|s| ids.iter().position(|i| i == s));
        let next = match (pos, down) {
            (None, _) => 0,
            (Some(p), true) => (p + 1).min(ids.len() - 1),
            (Some(p), false) => p.saturating_sub(1),
        };
        self.selected = Some(ids[next].clone());
        if let Some(row) = self
            .rows
            .iter()
            .position(|r| matches!(r, Row::Item { id, .. } if *id == ids[next]))
        {
            if row < self.scroll {
                self.scroll = row;
            } else if row > self.scroll + 6 {
                // Roughly: keeps it in view without knowing the heights
                self.scroll = (row - 6).min(self.max_scroll.max(row - 6));
            }
        }
    }

    /// Shows the selected item, unfolded, with nothing searched
    pub fn reveal(&mut self, id: &str, group: &str) {
        self.search.clear();
        self.collapsed.insert(group.to_string(), false);
        self.selected = Some(id.to_string());
        self.reveal = true;
    }

    /// Takes new rows, scrolled to the selected item if asked to
    pub fn set_rows(&mut self, rows: Vec<Row>) {
        if std::mem::take(&mut self.reveal) {
            let selected = self.selected.clone();
            if let Some(pos) = rows
                .iter()
                .position(|r| matches!(r, Row::Item { id, .. } if Some(id) == selected.as_ref()))
            {
                self.scroll = pos.saturating_sub(2);
            }
        }
        self.rows = rows;
    }
}

/// Whether all the words are in one of the texts
pub(super) fn matches(terms: &[String], texts: &[&str]) -> bool {
    terms.iter().all(|t| {
        texts
            .iter()
            .any(|text| text.to_lowercase().contains(t.as_str()))
    })
}

/// The first line of a command that is not a comment, to show under its
/// name
pub(super) fn first_line(cmd: &str) -> String {
    let line = cmd
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .or_else(|| cmd.lines().map(|l| l.trim()).find(|l| !l.is_empty()))
        .unwrap_or("");
    line.chars().take(200).collect()
}

pub(super) struct ListSpec<'a> {
    /// Beside the search box: icon, number, shown as on
    pub header_buttons: Vec<(&'static [Poly], u8, bool)>,
    /// A line of small print under the search box
    pub hint: String,
    pub search_placeholder: &'a str,
    pub search_focused: bool,
    pub empty: &'a str,
    pub item: fn(ListItem) -> SidebarItem,
}

pub(super) struct BuiltList {
    pub elements: Vec<ComputedElement>,
    pub caret: Option<RectF>,
    pub max_scroll: usize,
    /// Where rows may go, for a form in their place
    pub body: RectF,
}

impl crate::TermWindow {
    /// The search box, the line of small print and, below them, the rows from `state.scroll`; or, with `form_only`, the room for a
    /// form instead of the rows
    pub(super) fn build_list(
        &mut self,
        kit: &Kit,
        area: RectF,
        spec: &ListSpec,
        state: &ListState,
        form_only: bool,
    ) -> anyhow::Result<BuiltList> {
        let colors = kit.colors.clone();
        let cell_height = kit.cell_height();
        let margin = kit.px(MARGIN);
        let small = kit.small();
        let item = spec.item;
        let mut out = vec![];

        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None)
                .item_type(UIItemType::Sidebar(item(ListItem::Background))),
            area,
        )?);

        // ---- The search box, with the buttons beside it
        let mut y = area.min_y() + kit.px(5.);
        let search_height = (cell_height + kit.px(12.)).round();
        let button = kit.px(28.);
        let gap = kit.px(4.);
        let buttons_width = spec.header_buttons.len() as f32 * (button + gap);
        let search_rect = euclid::rect(
            area.min_x() + margin,
            y,
            area.width() - 2. * margin - buttons_width + kit.px(4.),
            search_height,
        );
        let mut x = search_rect.max_x() + gap;
        for (poly, n, on) in &spec.header_buttons {
            out.push(kit.layout(
                self,
                &kit.button(
                    poly,
                    button,
                    kit.px(16.),
                    if *on { colors.accent } else { colors.icon },
                    *on,
                    item(ListItem::Header(*n)),
                ),
                euclid::rect(x, y + ((search_height - button) / 2.).round(), button, button),
            )?);
            x += button + gap;
        }
        let icon = kit.px(14.);
        let drawn = self.draw_field(
            kit,
            search_rect,
            &state.search,
            spec.search_focused,
            spec.search_placeholder,
            item(ListItem::Search),
            icon + kit.px(6.),
        )?;
        out.extend(drawn.elements);
        out.push(kit.layout(
            self,
            &kit.icon(SEARCH, icon, colors.dim),
            euclid::rect(
                search_rect.min_x() + kit.px(8.),
                search_rect.min_y() + ((search_height - icon) / 2.).round(),
                icon,
                icon,
            ),
        )?);
        if !state.search.text.is_empty() {
            let clear = (search_height - kit.px(6.)).round();
            out.push(kit.layout(
                self,
                &kit.button(
                    DISMISS,
                    clear,
                    kit.px(12.),
                    colors.dim,
                    false,
                    item(ListItem::SearchClear),
                ),
                euclid::rect(
                    search_rect.max_x() - kit.px(3.) - clear,
                    search_rect.min_y() + kit.px(3.),
                    clear,
                    clear,
                ),
            )?);
        }
        y += search_height + kit.px(4.);

        // ---- The small print; a click on it goes back to the terminal
        if !spec.hint.is_empty() && !form_only {
            let h = (small.cell_height() + kit.px(6.)).round();
            let rect = euclid::rect(area.min_x() + margin, y, area.width() - 2. * margin, h);
            out.push(kit.layout(
                self,
                &kit.block(&rect, LinearRgba::TRANSPARENT, None)
                    .item_type(UIItemType::Sidebar(item(ListItem::Context))),
                rect,
            )?);
            out.push(small.text(
                self,
                &spec.hint,
                colors.dim,
                rect.min_x() + kit.px(4.),
                y,
                rect.width() - kit.px(8.),
                h,
            )?);
            y += h;
        }

        // ---- The message at the bottom, in a box of its own
        let mut bottom = area.max_y() - kit.px(8.);
        if let (Some((text, error)), Some(window)) = (&state.message, self.window.clone()) {
            let line = (small.cell_height() + kit.px(3.)).round();
            let pad = kit.px(8.);
            let width = area.width() - 2. * margin - 2. * pad;
            let wrapped = super::ai::wrap(&small.font, &window, text, width);
            let lines = wrapped.lines.len().clamp(1, 4);
            let h = lines as f32 * line + 2. * kit.px(6.);
            let rect = euclid::rect(area.min_x() + margin, bottom - h, area.width() - 2. * margin, h);
            out.push(kit.layout(
                self,
                &rounded(kit, &rect, colors.hover, kit.px(super::RADIUS))
                    .item_type(UIItemType::Sidebar(item(ListItem::Message))),
                rect,
            )?);
            for (i, l) in wrapped.lines.iter().take(lines).enumerate() {
                out.push(small.text(
                    self,
                    &text[l.start..l.end],
                    if *error { colors.danger } else { colors.icon },
                    rect.min_x() + pad,
                    rect.min_y() + kit.px(6.) + i as f32 * line,
                    width + kit.px(2.),
                    line,
                )?);
            }
            bottom = rect.min_y() - kit.px(4.);
        }
        let body = euclid::rect(area.min_x(), y, area.width(), (bottom - y).max(0.));
        if form_only {
            return Ok(BuiltList {
                elements: out,
                caret: drawn.caret,
                max_scroll: 0,
                body,
            });
        }

        // ---- The rows
        let section_height = kit.px(SECTION_HEIGHT).max(small.cell_height() + kit.px(14.));
        let item_height =
            (cell_height + kit.code().cell_height() + kit.px(2.) + 2. * kit.px(6.)).round();
        let height_of = |row: &Row| match row {
            Row::Section { .. } => section_height,
            Row::Item { .. } => item_height,
        };
        let rows = &state.rows;
        let mut max_scroll = rows.len();
        let mut total = 0.;
        while max_scroll > 0 {
            let h = height_of(&rows[max_scroll - 1]);
            if total + h > body.height() {
                break;
            }
            total += h;
            max_scroll -= 1;
        }
        let first = state.scroll.min(max_scroll);

        if rows.is_empty() {
            // Wrapped to the panel, which can be narrow (261219)
            let x = body.min_x() + margin + kit.px(6.);
            let w = (body.max_x() - margin - x).max(0.);
            let line = (kit.cell_height() + kit.px(4.)).round();
            let mut ly = body.min_y() + kit.px(6.);
            match self.window.clone() {
                Some(window) => {
                    let wrapped = super::ai::wrap(&kit.font, &window, spec.empty, w);
                    for l in &wrapped.lines {
                        if ly + line > body.max_y() {
                            break;
                        }
                        out.push(kit.text(self, &spec.empty[l.start..l.end], colors.dim, x, ly, w, line)?);
                        ly += line;
                    }
                }
                None => {
                    out.push(kit.text(self, spec.empty, colors.dim, x, ly, w, line)?);
                }
            }
        }

        let inset = kit.px(8.);
        let mut y = body.min_y();
        for (idx, row) in rows.iter().enumerate().skip(first) {
            let h = height_of(row);
            if y + h > body.max_y() + 0.5 {
                break;
            }
            let rect = euclid::rect(area.min_x() + inset, y, area.width() - 2. * inset, h);
            let hovered = state.hover == Some(idx);
            match row {
                Row::Section {
                    title,
                    count,
                    open,
                    note,
                    ..
                } => {
                    out.extend(
                        self.list_section(kit, &small, rect, idx, title, *count, *open, note, item)?,
                    );
                }
                Row::Item {
                    title,
                    sub,
                    tag,
                    actions,
                    selected,
                    ..
                } => {
                    out.extend(self.list_item(
                        kit, &small, rect, idx, title, sub, tag, actions, *selected, hovered, item,
                    )?);
                }
            }
            y += h;
        }

        Ok(BuiltList {
            elements: out,
            caret: drawn.caret,
            max_scroll,
            body,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn list_section(
        &mut self,
        kit: &Kit,
        small: &Kit,
        rect: RectF,
        idx: usize,
        title: &str,
        count: usize,
        open: bool,
        note: &str,
        item: fn(ListItem) -> SidebarItem,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let colors = &kit.colors;
        let mut out = vec![];
        // The space above it is not part of the button
        let h = (rect.height() - kit.px(8.)).round();
        let y = rect.max_y() - h;
        let back = euclid::rect(rect.min_x(), y, rect.width(), h);
        let mut element = rounded(kit, &back, LinearRgba::TRANSPARENT, kit.px(super::RADIUS))
            .item_type(UIItemType::Sidebar(item(ListItem::Row(idx))));
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: colors.hover.into(),
            text: colors.text.into(),
        };
        super::border_follows_bg(&mut hover);
        element = element.hover_colors(Some(hover));
        out.push(kit.layout(self, &element, back)?);

        let icon = kit.px(12.);
        let x = rect.min_x() + kit.px(8.);
        out.push(kit.layout(
            self,
            &kit.icon(if open { CHEVRON_DOWN } else { CHEVRON_RIGHT }, icon, colors.dim),
            euclid::rect(x, y + ((h - icon) / 2.).round(), icon, icon),
        )?);
        let count = count.to_string();
        let count_width = self.sidebar_measure(small, &count);
        let mut right = rect.max_x() - kit.px(8.) - count_width;
        out.push(small.text(self, &count, colors.dim, right, y, count_width + kit.px(2.), h)?);
        right -= kit.px(10.);
        if !note.is_empty() {
            let w = self.sidebar_measure(small, note);
            right -= w;
            out.push(small.text(self, note, colors.dim, right, y, w + kit.px(2.), h)?);
            right -= kit.px(10.);
        }
        let left = x + icon + kit.px(6.);
        out.push(small.text(self, title, colors.icon, left, y, right - left, h)?);
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn list_item(
        &mut self,
        kit: &Kit,
        small: &Kit,
        rect: RectF,
        idx: usize,
        title: &str,
        sub: &str,
        tag: &Option<(String, LinearRgba)>,
        actions: &[(&'static [Poly], u8)],
        selected: bool,
        hovered: bool,
        item: fn(ListItem) -> SidebarItem,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let colors = kit.colors.clone();
        let code = kit.code();
        let mut out = vec![];
        let bg = if selected { colors.selected } else { LinearRgba::TRANSPARENT };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: if selected { colors.selected } else { colors.hover }.into(),
            text: colors.bright.into(),
        };
        super::border_follows_bg(&mut hover);
        let back = rounded(kit, &rect, bg, kit.px(super::RADIUS))
            .hover_colors(Some(hover))
            .item_type(UIItemType::Sidebar(item(ListItem::Row(idx))));
        out.push(kit.layout(self, &back, rect)?);

        let left = rect.min_x() + kit.px(8.);
        let line1 = rect.min_y() + kit.px(6.);
        let line2 = line1 + kit.cell_height() + kit.px(2.);
        let action_size = kit.px(26.);
        let right_reserved = if hovered {
            action_size * actions.len() as f32 + kit.px(10.)
        } else {
            match tag {
                Some((text, _)) => self.sidebar_measure(small, text) + kit.px(16.),
                None => kit.px(8.),
            }
        };
        out.push(kit.text(
            self,
            title,
            colors.text,
            left,
            line1,
            rect.max_x() - left - right_reserved,
            kit.cell_height(),
        )?);
        let sub_reserved = if hovered { right_reserved } else { kit.px(8.) };
        out.push(code.text(
            self,
            sub,
            if selected { colors.icon } else { colors.dim },
            left,
            line2,
            rect.max_x() - left - sub_reserved,
            code.cell_height(),
        )?);

        if hovered {
            let on_hover = if selected {
                let mut k = kit.clone();
                k.colors.hover = colors.hover;
                k
            } else {
                kit.on_hover()
            };
            let mut x = rect.max_x() - kit.px(6.) - action_size * actions.len() as f32;
            let y = rect.min_y() + ((rect.height() - action_size) / 2.).round();
            for (poly, n) in actions {
                out.push(kit.layout(
                    self,
                    &on_hover.button(
                        poly,
                        action_size,
                        kit.px(16.),
                        colors.icon,
                        false,
                        item(ListItem::Action(idx, *n)),
                    ),
                    euclid::rect(x, y, action_size, action_size),
                )?);
                x += action_size;
            }
        } else if let Some((text, color)) = tag {
            let w = self.sidebar_measure(small, text);
            out.push(small.text(
                self,
                text,
                *color,
                rect.max_x() - kit.px(8.) - w,
                line1,
                w + kit.px(2.),
                kit.cell_height(),
            )?);
        }
        Ok(out)
    }
}
