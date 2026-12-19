//! The form that adds or edits a command or a host, in the place of the
//! rows: a label over each field, fields of text and fields with options,
//! then save, cancel and, for one that exists, delete, which wants a
//! second click. Tab goes to the next field; Enter in a field of one
//! line, or Ctrl+Enter in one of many, saves.

use super::field::{field_lines, TextField};
use super::list::{FormItem, ListItem};
use super::{Kit, SidebarItem};
use crate::termwindow::box_model::*;
use crate::termwindow::UIItemType;
use config::{t, Dimension};
use std::hash::{Hash, Hasher};
use window::color::LinearRgba;
use window::RectF;

#[derive(Debug, Clone, Hash)]
pub(super) enum FieldKind {
    Text(TextField),
    Choice { options: Vec<String>, value: usize },
}

#[derive(Debug, Clone, Hash)]
pub(super) struct FormField {
    pub label: String,
    pub hint: String,
    pub kind: FieldKind,
}

impl FormField {
    /// Whether its label goes above it: it takes the whole width
    fn above(&self) -> bool {
        matches!(&self.kind, FieldKind::Text(text) if text.multiline)
    }

    pub fn text(label: &str, value: &str, hint: &str) -> Self {
        Self {
            label: label.to_string(),
            hint: hint.to_string(),
            kind: FieldKind::Text(TextField::new(value)),
        }
    }

    pub fn secret(label: &str, value: &str, hint: &str) -> Self {
        Self {
            label: label.to_string(),
            hint: hint.to_string(),
            kind: FieldKind::Text(TextField::new(value).secret()),
        }
    }

    pub fn multiline(label: &str, value: &str, hint: &str) -> Self {
        Self {
            label: label.to_string(),
            hint: hint.to_string(),
            kind: FieldKind::Text(TextField::new(value).multiline()),
        }
    }

    pub fn choice(label: &str, options: &[&str], value: usize, hint: &str) -> Self {
        Self {
            label: label.to_string(),
            hint: hint.to_string(),
            kind: FieldKind::Choice {
                options: options.iter().map(|s| s.to_string()).collect(),
                value: value.min(options.len().saturating_sub(1)),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Form {
    pub title: String,
    pub fields: Vec<FormField>,
    /// The id of what is edited; None adds a new one
    pub editing: Option<String>,
    /// Delete was clicked once
    pub armed_delete: bool,
    pub error: Option<String>,
    /// Pixels scrolled
    pub scroll: f32,
    pub max_scroll: f32,
}

impl Hash for Form {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.title.hash(h);
        self.fields.hash(h);
        self.editing.hash(h);
        self.armed_delete.hash(h);
        self.error.hash(h);
        self.scroll.to_bits().hash(h);
    }
}

impl Form {
    pub fn new(title: &str, editing: Option<String>, fields: Vec<FormField>) -> Self {
        Self {
            title: title.to_string(),
            fields,
            editing,
            armed_delete: false,
            error: None,
            scroll: 0.,
            max_scroll: 0.,
        }
    }

    pub fn text_field(&mut self, idx: usize) -> Option<&mut TextField> {
        match &mut self.fields.get_mut(idx)?.kind {
            FieldKind::Text(field) => Some(field),
            FieldKind::Choice { .. } => None,
        }
    }

    pub fn text_field_ref(&self, idx: usize) -> Option<&TextField> {
        match &self.fields.get(idx)?.kind {
            FieldKind::Text(field) => Some(field),
            FieldKind::Choice { .. } => None,
        }
    }

    pub fn text(&self, idx: usize) -> String {
        match self.fields.get(idx).map(|f| &f.kind) {
            Some(FieldKind::Text(field)) => field.text.clone(),
            _ => String::new(),
        }
    }

    pub fn choice(&self, idx: usize) -> usize {
        match self.fields.get(idx).map(|f| &f.kind) {
            Some(FieldKind::Choice { value, .. }) => *value,
            _ => 0,
        }
    }

    /// The text field after (or before) `from`, around the end
    pub fn next_text_field(&self, from: Option<usize>, back: bool) -> Option<usize> {
        let texts: Vec<usize> = self
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| matches!(f.kind, FieldKind::Text(_)))
            .map(|(i, _)| i)
            .collect();
        if texts.is_empty() {
            return None;
        }
        let pos = from.and_then(|f| texts.iter().position(|&i| i == f));
        Some(match (pos, back) {
            (None, false) => texts[0],
            (None, true) => texts[texts.len() - 1],
            (Some(p), false) => texts[(p + 1) % texts.len()],
            (Some(p), true) => texts[(p + texts.len() - 1) % texts.len()],
        })
    }
}

fn text_colors(color: LinearRgba) -> ElementColors {
    ElementColors {
        border: BorderColor::default(),
        bg: LinearRgba::TRANSPARENT.into(),
        text: color.into(),
    }
}

pub(super) struct BuiltForm {
    pub elements: Vec<ComputedElement>,
    pub caret: Option<RectF>,
    pub max_scroll: f32,
}

impl crate::TermWindow {
    /// Draws the form in `area`, scrolled by its `scroll`
    pub(super) fn build_form(
        &mut self,
        kit: &Kit,
        area: RectF,
        form: &Form,
        focus: Option<usize>,
        item: fn(ListItem) -> SidebarItem,
    ) -> anyhow::Result<BuiltForm> {
        let window = match self.window.clone() {
            Some(window) => window,
            None => {
                return Ok(BuiltForm {
                    elements: vec![],
                    caret: None,
                    max_scroll: 0.,
                })
            }
        };
        let colors = kit.colors.clone();
        let cell_height = kit.cell_height();
        let small = kit.small();
        let margin = kit.px(16.);
        let left = area.min_x() + margin;
        let width = area.width() - 2. * margin;
        let line = (cell_height + kit.px(5.)).round();
        let label_height = (cell_height + kit.px(8.)).round();
        // As in the settings: a row takes one line, its name on the left,
        // the names in one column
        let one_line = kit.px(30.).max(cell_height + kit.px(10.)).round();
        let row_height = kit.px(36.).max(one_line + kit.px(4.)).round();
        let name_w = form
            .fields
            .iter()
            .filter(|f| !f.above())
            .map(|f| self.sidebar_measure(kit, &f.label))
            .fold(0., f32::max);
        // f32::clamp panics when its min is over its max: at the narrowest
        // sidebar 40% of the width is under 56 (261219)
        let name_w = (name_w + kit.px(16.)).clamp(kit.px(56.), (width * 0.4).max(kit.px(56.)));
        let fi = |f: FormItem| UIItemType::Sidebar(item(ListItem::Form(f)));
        let mut out = vec![];
        let mut caret = None;

        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None).item_type(fi(FormItem::Background)),
            area,
        )?);

        // Everything is laid out from the top, scrolled up by form.scroll;
        // only what fits whole is drawn, as the box model doesn't clip
        let mut y = area.min_y() + kit.px(4.) - form.scroll;
        let visible = |top: f32, h: f32| top >= area.min_y() - 0.5 && top + h <= area.max_y() + 0.5;

        // The title
        if visible(y, label_height) {
            out.push(kit.text(self, &form.title, colors.bright, left, y, width, label_height)?);
        }
        y += label_height + kit.px(2.);

        for (idx, field) in form.fields.iter().enumerate() {
            if field.above() {
                // The label, and the hint after it in small print
                if visible(y, label_height) {
                    let label_w = self.sidebar_measure(kit, &field.label);
                    out.push(kit.text(self, &field.label, colors.icon, left, y, label_w, label_height)?);
                    let x = left + label_w + kit.px(10.);
                    out.push(small.text(
                        self,
                        &field.hint,
                        colors.dim,
                        x,
                        y,
                        left + width - x,
                        label_height,
                    )?);
                }
                y += label_height;
            } else if visible(y, row_height) {
                let room = name_w - kit.px(8.);
                out.push(kit.text(self, &field.label, colors.icon, left, y, room, row_height)?);
            }
            match &field.kind {
                FieldKind::Text(text) => {
                    let lines = field_lines(kit, &window, text, width - kit.px(20.), 4, 12);
                    let (rect, h) = if text.multiline {
                        let h = (lines as f32 * line + kit.px(10.)).round();
                        (euclid::rect(left, y, width, h), h + kit.px(6.))
                    } else {
                        let top = y + ((row_height - one_line) / 2.).round();
                        let rect = euclid::rect(left + name_w, top, width - name_w, one_line);
                        (rect, row_height)
                    };
                    if visible(rect.min_y(), rect.height()) {
                        let drawn = self.draw_field(
                            kit,
                            rect,
                            text,
                            focus == Some(idx),
                            if field.above() { "" } else { &field.hint },
                            item(ListItem::Form(FormItem::Field(idx))),
                            0.,
                        )?;
                        out.extend(drawn.elements);
                        if drawn.caret.is_some() {
                            caret = drawn.caret;
                        }
                    }
                    y += h;
                }
                FieldKind::Choice { options, value } => {
                    // Chips that wrap onto more lines
                    let chip_h = (cell_height + kit.px(8.)).round();
                    let start = left + name_w;
                    let mut x = start;
                    y += ((row_height - chip_h) / 2.).round();
                    for (o, label) in options.iter().enumerate() {
                        let w = self.sidebar_measure(kit, label) + kit.px(16.) + 2.;
                        if x + w > area.max_x() - margin && x > start {
                            x = start;
                            y += chip_h + kit.px(4.);
                        }
                        if visible(y, chip_h) {
                            let chip = self.sidebar_chip(
                                kit,
                                label,
                                o == *value,
                                chip_h,
                                w,
                                fi(FormItem::Choice(idx, o)),
                            );
                            out.push(kit.layout(self, &chip, kit.pill_rect(x, y, w, chip_h))?);
                        }
                        x += w + kit.px(4.);
                    }
                    y += chip_h + kit.px(6.);
                }
            }
        }

        // What went wrong saving
        if let Some(error) = &form.error {
            let wrapped = super::ai::wrap(&kit.font, &window, error, width);
            for l in &wrapped.lines {
                if visible(y, line) {
                    out.push(kit.layout(
                        self,
                        &Element::new(&kit.font, ElementContent::Text(error[l.start..l.end].to_string()))
                            .colors(text_colors(colors.danger)),
                        euclid::rect(area.min_x() + margin, y, width + kit.px(4.), line),
                    )?);
                }
                y += line;
            }
            y += kit.px(4.);
        }

        // The buttons
        y += kit.px(8.);
        let button_h = kit.px(28.).max(cell_height + kit.px(8.)).round();
        let mut buttons: Vec<(String, bool, FormItem)> = vec![
            (t!("Save", "儲存", "保存").to_string(), true, FormItem::Save),
            (t!("Cancel", "取消", "取消").to_string(), false, FormItem::Cancel),
        ];
        if form.editing.is_some() {
            buttons.push((
                if form.armed_delete {
                    t!("Click again to delete", "再點一次刪除", "再点一次删除").to_string()
                } else {
                    t!("Delete", "刪除", "删除").to_string()
                },
                false,
                FormItem::Delete,
            ));
        }
        let mut x = left;
        for (label, primary, which) in buttons {
            let w = self.sidebar_measure(kit, &label) + kit.px(24.) + 2.;
            let delete = which == FormItem::Delete;
            if delete {
                // Away from the others, at the right end
                x = x.max(left + width - w);
            }
            if visible(y, button_h) {
                let element = if primary || (delete && form.armed_delete) {
                    self.sidebar_button(kit, &label, primary, delete, button_h, w, fi(which))
                } else {
                    self.sidebar_text_button(kit, &label, button_h, fi(which))
                };
                out.push(kit.layout(self, &element, kit.pill_rect(x, y, w, button_h))?);
            }
            x += w + kit.px(4.);
        }
        y += button_h + kit.px(10.);

        let content = y + form.scroll - area.min_y();
        let max_scroll = (content - area.height()).max(0.);
        Ok(BuiltForm {
            elements: out,
            caret,
            max_scroll,
        })
    }

    /// An option of a field: a rounded chip, filled when chosen. It is
    /// as wide as its label with 8 pixels on each side and a border of 1:
    /// what sidebar_measure gives plus px(16) plus 2
    pub(super) fn sidebar_chip(
        &self,
        kit: &Kit,
        label: &str,
        on: bool,
        height: f32,
        _width: f32,
        item: UIItemType,
    ) -> Element {
        let colors = &kit.colors;
        let (bg, fg) = if on {
            (colors.selected, colors.bright)
        } else {
            (colors.hover, colors.icon)
        };
        self.sidebar_pill(kit, label, bg, fg, height, kit.px(8.), item)
    }

    /// A rounded box with a label, as wide as the label and `pad` on each
    /// side, and a border of 1 for the corners
    #[allow(clippy::too_many_arguments)]
    fn sidebar_pill(
        &self,
        kit: &Kit,
        label: &str,
        bg: LinearRgba,
        fg: LinearRgba,
        height: f32,
        pad: f32,
        item: UIItemType,
    ) -> Element {
        let cell_height = kit.cell_height();
        let top = ((height - 2. - cell_height) / 2.).round().max(0.);
        let mut c = ElementColors {
            border: BorderColor::default(),
            bg: bg.into(),
            text: fg.into(),
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: super::mix(bg, kit.colors.text, 0.1).into(),
            text: fg.into(),
        };
        super::border_follows_bg(&mut c);
        super::border_follows_bg(&mut hover);
        let mut element = Element::new(&kit.font, ElementContent::Text(label.to_string()))
            .display(DisplayType::Block)
            .border(BoxDimension::new(Dimension::Pixels(1.)))
            .padding(BoxDimension {
                left: Dimension::Pixels(pad),
                right: Dimension::Pixels(pad),
                top: Dimension::Pixels(top),
                bottom: Dimension::Pixels((height - 2. - cell_height - top).max(0.)),
            })
            .colors(c)
            .hover_colors(Some(hover))
            .item_type(item);
        element.border_corners = Some(super::rounded_corners(Dimension::Pixels(kit.px(super::RADIUS))));
        element
    }

    /// A button with a label: the main one filled with the accent color.
    /// It is as wide as its label with 12 pixels on each side and a
    /// border of 1: what sidebar_measure gives plus px(24) plus 2
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sidebar_button(
        &self,
        kit: &Kit,
        label: &str,
        primary: bool,
        danger: bool,
        height: f32,
        _width: f32,
        item: UIItemType,
    ) -> Element {
        let colors = &kit.colors;
        let (bg, fg) = if primary {
            (colors.accent, colors.accent_text)
        } else if danger {
            (colors.selected, colors.danger)
        } else {
            (colors.selected, colors.text)
        };
        self.sidebar_pill(kit, label, bg, fg, height, kit.px(12.), item)
    }

    /// An option of a few that stand side by side in one box, as wide as
    /// a chip
    pub(super) fn sidebar_segment(
        &self,
        kit: &Kit,
        label: &str,
        on: bool,
        height: f32,
        item: UIItemType,
    ) -> Element {
        let colors = &kit.colors;
        let (bg, fg) = if on {
            (colors.selected, colors.bright)
        } else {
            (LinearRgba::TRANSPARENT, colors.icon)
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: bg.into(),
            text: colors.bright.into(),
        };
        super::border_follows_bg(&mut hover);
        self.sidebar_pill(kit, label, bg, fg, height, kit.px(8.), item)
            .hover_colors(Some(hover))
    }

    /// A button that is a label alone until the mouse is over it
    pub(super) fn sidebar_text_button(
        &self,
        kit: &Kit,
        label: &str,
        height: f32,
        item: UIItemType,
    ) -> Element {
        let colors = &kit.colors;
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: colors.hover.into(),
            text: colors.bright.into(),
        };
        super::border_follows_bg(&mut hover);
        self.sidebar_pill(
            kit,
            label,
            LinearRgba::TRANSPARENT,
            colors.icon,
            height,
            kit.px(12.),
            item,
        )
        .hover_colors(Some(hover))
    }
}
