//! What the commands and hosts views have in common: a header with a title
//! and buttons, the bar of the pane the sidebar works on, a search box,
//! then groups that fold, with rows of two lines whose buttons show under
//! the mouse; a line for a message at the bottom.

use super::field::{rounded, TextField};
use super::icons::*;
use super::{Kit, SidebarItem};
use crate::customglyph::Poly;
use crate::termwindow::box_model::*;
use crate::termwindow::UIItemType;
use config::Dimension;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;
use window::color::LinearRgba;
use window::RectF;

/// Sizes in pixels at 96 dpi
pub(super) const HEADER_HEIGHT: f32 = 36.;
const SECTION_HEIGHT: f32 = 26.;
const MARGIN: f32 = 8.;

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

/// A small colored square with a letter before a row's title: a host's
/// system
#[derive(Debug, Clone, Hash)]
pub(super) struct Badge {
    pub letter: String,
    pub color: LinearRgba,
}

#[derive(Debug, Clone)]
pub(super) enum Row {
    Section {
        key: String,
        title: String,
        count: usize,
        open: bool,
        /// A note on the right: "适合当前", "● 2 已连接"
        badge: Option<(String, LinearRgba)>,
        dim: bool,
    },
    Item {
        id: String,
        title: String,
        sub: String,
        badge: Option<Badge>,
        /// On the right, when the mouse isn't over it
        tag: Option<(String, LinearRgba)>,
        actions: Vec<(&'static [Poly], u8)>,
        selected: bool,
        /// A bar on the left: the pane the sidebar works on is this one
        current: bool,
    },
}

impl Hash for Row {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            Row::Section {
                key,
                count,
                open,
                badge,
                dim,
                ..
            } => {
                key.hash(h);
                count.hash(h);
                open.hash(h);
                badge.as_ref().map(|b| &b.0).hash(h);
                dim.hash(h);
            }
            Row::Item {
                id,
                title,
                sub,
                tag,
                selected,
                current,
                ..
            } => {
                id.hash(h);
                title.hash(h);
                sub.hash(h);
                tag.as_ref().map(|t| &t.0).hash(h);
                selected.hash(h);
                current.hash(h);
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
    pub title: &'a str,
    /// Icon, number, shown as on
    pub header_buttons: Vec<(&'static [Poly], u8, bool)>,
    pub search_placeholder: &'a str,
    pub search_focused: bool,
    pub empty: &'a str,
    pub footer: &'a str,
    pub item: fn(ListItem) -> SidebarItem,
}

pub(super) struct BuiltList {
    pub elements: Vec<ComputedElement>,
    pub caret: Option<RectF>,
    pub max_scroll: usize,
    /// Where rows may go, for a form in their place
    pub body: RectF,
}

fn text_colors(color: LinearRgba) -> ElementColors {
    ElementColors {
        border: BorderColor::default(),
        bg: LinearRgba::TRANSPARENT.into(),
        text: color.into(),
    }
}

impl crate::TermWindow {
    /// The header, the bar of the pane, the search box and, below them,
    /// the rows from `state.scroll`; or, with `form_only`, the room for a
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
        let header_height = kit.px(HEADER_HEIGHT).max(cell_height + kit.px(12.));
        let item = spec.item;
        let mut out = vec![];

        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None)
                .item_type(UIItemType::Sidebar(item(ListItem::Background))),
            area,
        )?);

        // ---- The header
        let button = kit.px(26.);
        let gap = kit.px(2.);
        let buttons_width = spec.header_buttons.len() as f32 * (button + gap);
        let title_width = (area.width() - buttons_width - 2. * margin).max(0.);
        let mut title = Element::new(&kit.font, ElementContent::Text(spec.title.to_string()))
            .display(DisplayType::Block)
            .max_width(Some(Dimension::Pixels(title_width)))
            .min_height(Some(Dimension::Pixels(header_height)))
            .padding(BoxDimension {
                left: Dimension::Pixels(margin + kit.px(6.)),
                top: Dimension::Pixels(((header_height - cell_height) / 2.).floor()),
                ..BoxDimension::default()
            })
            .colors(text_colors(colors.bright));
        title.ellipsis = true;
        out.push(kit.layout(
            self,
            &title,
            euclid::rect(area.min_x(), area.min_y(), title_width + margin, header_height),
        )?);
        let mut x = area.max_x() - margin - buttons_width;
        let button_y = area.min_y() + ((header_height - button) / 2.).round();
        for (poly, n, on) in &spec.header_buttons {
            out.push(kit.layout(
                self,
                &kit.button(
                    poly,
                    button,
                    kit.px(16.),
                    if *on { colors.accent } else { colors.dim },
                    *on,
                    item(ListItem::Header(*n)),
                ),
                euclid::rect(x, button_y, button, button),
            )?);
            x += button + gap;
        }
        let mut y = area.min_y() + header_height;

        // ---- The bar of the pane
        let bar_height = (cell_height + kit.px(10.)).round();
        let bar = euclid::rect(
            area.min_x() + margin,
            y,
            area.width() - 2. * margin,
            bar_height,
        );
        out.extend(self.build_context_bar(kit, bar, item(ListItem::Context))?);
        y += bar_height + kit.px(6.);

        // ---- The search box
        let search_height = (cell_height + kit.px(12.)).round();
        let search_rect = euclid::rect(
            area.min_x() + margin,
            y,
            area.width() - 2. * margin,
            search_height,
        );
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
        y += search_height + kit.px(6.);

        // ---- The message and the hint at the bottom
        let line = (cell_height + kit.px(8.)).round();
        let mut bottom = area.max_y() - kit.px(4.);
        let footer = match &state.message {
            Some((text, error)) => Some((text.clone(), if *error { colors.ansi[9] } else { colors.ansi[10] }, true)),
            None if !spec.footer.is_empty() && !form_only => {
                Some((spec.footer.to_string(), colors.dim, false))
            }
            None => None,
        };
        if let Some((text, color, is_message)) = footer {
            let rect = euclid::rect(area.min_x(), bottom - line, area.width(), line);
            let mut element = Element::new(&kit.font, ElementContent::Text(text))
                .display(DisplayType::Block)
                .max_width(Some(Dimension::Pixels(area.width() - kit.px(4.))))
                .min_height(Some(Dimension::Pixels(line)))
                .padding(BoxDimension {
                    left: Dimension::Pixels(margin + kit.px(6.)),
                    top: Dimension::Pixels(((line - cell_height) / 2.).floor()),
                    ..BoxDimension::default()
                })
                .colors(text_colors(color));
            element.ellipsis = true;
            if is_message {
                element = element.item_type(UIItemType::Sidebar(item(ListItem::Message)));
            }
            out.push(kit.layout(self, &element, rect)?);
            // The rule above it
            let rule = euclid::rect(area.min_x() + margin, rect.min_y(), area.width() - 2. * margin, 1.);
            out.push(kit.layout(self, &kit.block(&rule, colors.edge, None), rule)?);
            bottom = rect.min_y() - kit.px(2.);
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
        let section_height = kit.px(SECTION_HEIGHT).max(cell_height + kit.px(6.));
        let item_height = (2. * cell_height + kit.px(12.)).round();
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
            let element = Element::new(&kit.font, ElementContent::Text(spec.empty.to_string()))
                .display(DisplayType::Block)
                .max_width(Some(Dimension::Pixels(body.width())))
                .padding(BoxDimension {
                    left: Dimension::Pixels(margin + kit.px(6.)),
                    top: Dimension::Pixels(kit.px(6.)),
                    ..BoxDimension::default()
                })
                .colors(text_colors(colors.dim));
            out.push(kit.layout(self, &element, body)?);
        }

        let inset = kit.px(6.);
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
                    badge,
                    dim,
                    ..
                } => {
                    out.extend(self.list_section(
                        kit, rect, idx, title, *count, *open, badge, *dim, item,
                    )?);
                }
                Row::Item {
                    title,
                    sub,
                    badge,
                    tag,
                    actions,
                    selected,
                    current,
                    ..
                } => {
                    out.extend(self.list_item(
                        kit, rect, idx, title, sub, badge, tag, actions, *selected, *current,
                        hovered, item,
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
        rect: RectF,
        idx: usize,
        title: &str,
        count: usize,
        open: bool,
        badge: &Option<(String, LinearRgba)>,
        dim: bool,
        item: fn(ListItem) -> SidebarItem,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let colors = &kit.colors;
        let cell_height = kit.cell_height();
        let icon = kit.px(14.);
        let color = if dim {
            super::mix(colors.bg, colors.dim, 0.7)
        } else {
            colors.dim
        };
        let chevron = kit
            .icon(if open { CHEVRON_DOWN } else { CHEVRON_RIGHT }, icon, color)
            .padding(BoxDimension {
                right: Dimension::Pixels(kit.px(4.)),
                ..BoxDimension::default()
            });
        let badge_width = match badge {
            Some((text, _)) => {
                self.sidebar_measure(kit, text) + kit.px(12.)
            }
            None => 0.,
        };
        let count_text = format!("  {count}");
        let name_width = (rect.width() - kit.px(8.) - icon - kit.px(4.) - badge_width
            - self.sidebar_measure(kit, &count_text))
        .max(0.);
        let mut name = Element::new(&kit.font, ElementContent::Text(title.to_string()))
            .max_width(Some(Dimension::Pixels(name_width)))
            .vertical_align(VerticalAlign::Middle)
            .colors(text_colors(if dim { color } else { colors.text }));
        name.ellipsis = true;
        let count = Element::new(&kit.font, ElementContent::Text(count_text))
            .vertical_align(VerticalAlign::Middle)
            .colors(text_colors(color));
        let mut row_colors = ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::TRANSPARENT.into(),
            text: colors.text.into(),
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: colors.hover.into(),
            text: colors.bright.into(),
        };
        super::border_follows_bg(&mut row_colors);
        super::border_follows_bg(&mut hover);
        let mut element = Element::new(
            &kit.font,
            ElementContent::Children(vec![chevron, name, count]),
        )
        .display(DisplayType::Block)
        .min_width(Some(Dimension::Pixels(rect.width() - 2. - kit.px(4.))))
        .min_height(Some(Dimension::Pixels(rect.height() - 2.)))
        .border(BoxDimension::new(Dimension::Pixels(1.)))
        .padding(BoxDimension {
            left: Dimension::Pixels(kit.px(4.)),
            top: Dimension::Pixels(((rect.height() - 2. - icon.max(cell_height)) / 2.).floor()),
            ..BoxDimension::default()
        })
        .colors(row_colors)
        .hover_colors(Some(hover))
        .item_type(UIItemType::Sidebar(item(ListItem::Row(idx))));
        element.border_corners = Some(super::rounded_corners(Dimension::Pixels(kit.px(5.))));
        let mut out = vec![kit.layout(self, &element, rect)?];
        if let Some((text, color)) = badge {
            let r = euclid::rect(
                rect.max_x() - badge_width,
                rect.min_y(),
                badge_width,
                rect.height(),
            );
            out.push(kit.layout(
                self,
                &Element::new(&kit.font, ElementContent::Text(text.clone()))
                    .display(DisplayType::Block)
                    .padding(BoxDimension {
                        top: Dimension::Pixels(((rect.height() - cell_height) / 2.).floor()),
                        ..BoxDimension::default()
                    })
                    .colors(text_colors(*color)),
                r,
            )?);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn list_item(
        &mut self,
        kit: &Kit,
        rect: RectF,
        idx: usize,
        title: &str,
        sub: &str,
        badge: &Option<Badge>,
        tag: &Option<(String, LinearRgba)>,
        actions: &[(&'static [Poly], u8)],
        selected: bool,
        current: bool,
        hovered: bool,
        item: fn(ListItem) -> SidebarItem,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let colors = kit.colors.clone();
        let cell_height = kit.cell_height();
        let mut out = vec![];
        let bg = if selected {
            colors.selected
        } else {
            LinearRgba::TRANSPARENT
        };
        let mut row_colors = ElementColors {
            border: BorderColor::default(),
            bg: bg.into(),
            text: colors.text.into(),
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: if selected { colors.selected } else { colors.hover }.into(),
            text: colors.bright.into(),
        };
        super::border_follows_bg(&mut row_colors);
        super::border_follows_bg(&mut hover);
        let mut back = Element::new(&kit.font, ElementContent::Text(String::new()))
            .display(DisplayType::Block)
            .min_width(Some(Dimension::Pixels(rect.width() - 2.)))
            .min_height(Some(Dimension::Pixels(rect.height() - 2.)))
            .border(BoxDimension::new(Dimension::Pixels(1.)))
            .colors(row_colors)
            .hover_colors(Some(hover))
            .item_type(UIItemType::Sidebar(item(ListItem::Row(idx))));
        back.border_corners = Some(super::rounded_corners(Dimension::Pixels(kit.px(5.))));
        out.push(kit.layout(self, &back, rect)?);
        if current {
            let bar = euclid::rect(rect.min_x() + kit.px(1.), rect.min_y() + kit.px(6.), kit.px(2.5).max(2.), rect.height() - kit.px(12.));
            out.push(kit.layout(self, &kit.block(&bar, colors.accent, None), bar)?);
        }

        let left = rect.min_x() + kit.px(22.);
        let mut text_left = left;
        let line1 = rect.min_y() + kit.px(5.);
        let line2 = line1 + cell_height + kit.px(2.);
        if let Some(badge) = badge {
            let size = (cell_height * 0.95).round();
            let r = euclid::rect(left, line1 + ((cell_height - size) / 2.).round(), size, size);
            out.push(kit.layout(self, &rounded(kit, &r, badge.color, kit.px(3.)), r)?);
            if !badge.letter.is_empty() {
                let w = self.sidebar_measure(kit, &badge.letter);
                out.push(kit.layout(
                    self,
                    &Element::new(&kit.font, ElementContent::Text(badge.letter.clone()))
                        .colors(text_colors(colors.bg)),
                    euclid::rect(
                        r.min_x() + ((size - w) / 2.).round(),
                        line1,
                        w + kit.px(2.),
                        cell_height,
                    ),
                )?);
            }
            text_left = r.max_x() + kit.px(6.);
        }

        let action_size = (cell_height + kit.px(8.)).round();
        let right_reserved = if hovered {
            action_size * actions.len() as f32 + kit.px(6.)
        } else {
            match tag {
                Some((text, _)) => self.sidebar_measure(kit, text) + kit.px(12.),
                None => kit.px(6.),
            }
        };
        let width1 = (rect.max_x() - text_left - right_reserved).max(0.);
        let mut title_el = Element::new(&kit.font, ElementContent::Text(title.to_string()))
            .max_width(Some(Dimension::Pixels(width1)))
            .colors(text_colors(if selected { colors.bright } else { colors.text }));
        title_el.ellipsis = true;
        out.push(kit.layout(
            self,
            &title_el,
            euclid::rect(text_left, line1, width1 + kit.px(4.), cell_height),
        )?);
        let width2 = (rect.max_x() - left - kit.px(8.) - if hovered { right_reserved } else { 0. }).max(0.);
        let mut sub_el = Element::new(&kit.font, ElementContent::Text(sub.to_string()))
            .max_width(Some(Dimension::Pixels(width2)))
            .colors(text_colors(if selected { colors.text } else { colors.dim }));
        sub_el.ellipsis = true;
        out.push(kit.layout(
            self,
            &sub_el,
            euclid::rect(left, line2, width2 + kit.px(4.), cell_height),
        )?);

        if hovered {
            let mut x = rect.max_x() - kit.px(4.) - action_size * actions.len() as f32;
            let y = rect.min_y() + ((rect.height() - action_size) / 2.).round();
            for (poly, n) in actions {
                out.push(kit.layout(
                    self,
                    &kit.button(
                        poly,
                        action_size,
                        kit.px(15.),
                        colors.text,
                        false,
                        item(ListItem::Action(idx, *n)),
                    ),
                    euclid::rect(x, y, action_size, action_size),
                )?);
                x += action_size;
            }
        } else if let Some((text, color)) = tag {
            let w = self.sidebar_measure(kit, text);
            out.push(kit.layout(
                self,
                &Element::new(&kit.font, ElementContent::Text(text.clone()))
                    .colors(text_colors(*color)),
                euclid::rect(rect.max_x() - kit.px(8.) - w, line1, w + kit.px(2.), cell_height),
            )?);
        }
        Ok(out)
    }
}
