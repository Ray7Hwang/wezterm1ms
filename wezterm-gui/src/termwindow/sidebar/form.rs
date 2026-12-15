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
use config::Dimension;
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
        let margin = kit.px(14.);
        let width = area.width() - 2. * margin;
        let line = (cell_height + kit.px(5.)).round();
        let label_height = (cell_height + kit.px(6.)).round();
        let one_line = (cell_height + kit.px(12.)).round();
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
            out.push(kit.layout(
                self,
                &Element::new(&kit.font, ElementContent::Text(form.title.clone()))
                    .colors(text_colors(colors.bright)),
                euclid::rect(area.min_x() + margin, y + kit.px(2.), width, label_height),
            )?);
        }
        y += label_height + kit.px(4.);

        for (idx, field) in form.fields.iter().enumerate() {
            // The label, and the hint after it, dim
            if visible(y, label_height) {
                let label_w = self.sidebar_measure(kit, &field.label);
                out.push(kit.layout(
                    self,
                    &Element::new(&kit.font, ElementContent::Text(field.label.clone()))
                        .colors(text_colors(colors.text)),
                    euclid::rect(area.min_x() + margin, y, label_w + kit.px(4.), label_height),
                )?);
                if !field.hint.is_empty() {
                    let hint_w = (width - label_w - kit.px(10.)).max(0.);
                    let mut hint = Element::new(&kit.font, ElementContent::Text(field.hint.clone()))
                        .max_width(Some(Dimension::Pixels(hint_w)))
                        .colors(text_colors(colors.dim));
                    hint.ellipsis = true;
                    out.push(kit.layout(
                        self,
                        &hint,
                        euclid::rect(
                            area.min_x() + margin + label_w + kit.px(8.),
                            y,
                            hint_w + kit.px(4.),
                            label_height,
                        ),
                    )?);
                }
            }
            y += label_height;
            match &field.kind {
                FieldKind::Text(text) => {
                    let lines = field_lines(kit, &window, text, width - kit.px(16.), 4, 12);
                    let h = if text.multiline {
                        (lines as f32 * line + kit.px(10.)).round()
                    } else {
                        one_line
                    };
                    if visible(y, h) {
                        let drawn = self.draw_field(
                            kit,
                            euclid::rect(area.min_x() + margin, y, width, h),
                            text,
                            focus == Some(idx),
                            "",
                            item(ListItem::Form(FormItem::Field(idx))),
                            0.,
                        )?;
                        out.extend(drawn.elements);
                        if drawn.caret.is_some() {
                            caret = drawn.caret;
                        }
                    }
                    y += h + kit.px(8.);
                }
                FieldKind::Choice { options, value } => {
                    // Chips that wrap onto more lines
                    let chip_h = (cell_height + kit.px(8.)).round();
                    let mut x = area.min_x() + margin;
                    for (o, label) in options.iter().enumerate() {
                        let w = self.sidebar_measure(kit, label) + kit.px(16.) + 2.;
                        if x + w > area.max_x() - margin && x > area.min_x() + margin {
                            x = area.min_x() + margin;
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
                    y += chip_h + kit.px(10.);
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
                            .colors(text_colors(colors.ansi[9])),
                        euclid::rect(area.min_x() + margin, y, width + kit.px(4.), line),
                    )?);
                }
                y += line;
            }
            y += kit.px(4.);
        }

        // The buttons
        let button_h = (cell_height + kit.px(12.)).round();
        let mut buttons: Vec<(String, bool, FormItem)> = vec![
            ("保存".to_string(), true, FormItem::Save),
            ("取消".to_string(), false, FormItem::Cancel),
        ];
        if form.editing.is_some() {
            buttons.push((
                if form.armed_delete {
                    "再点一次删除".to_string()
                } else {
                    "删除".to_string()
                },
                false,
                FormItem::Delete,
            ));
        }
        let mut x = area.min_x() + margin;
        for (label, primary, which) in buttons {
            let w = self.sidebar_measure(kit, &label) + kit.px(24.) + 2.;
            if visible(y, button_h) {
                let danger = which == FormItem::Delete;
                let element = self.sidebar_button(kit, &label, primary, danger && form.armed_delete, button_h, w, fi(which));
                out.push(kit.layout(self, &element, kit.pill_rect(x, y, w, button_h))?);
            }
            x += w + kit.px(6.);
        }
        y += button_h + kit.px(6.);
        let hint = "Tab 下一项   Enter 保存（命令框里 Ctrl+Enter）   Esc 键盘还给终端";
        if visible(y, line) {
            let mut element = Element::new(&kit.font, ElementContent::Text(hint.to_string()))
                .max_width(Some(Dimension::Pixels(width)))
                .colors(text_colors(colors.dim));
            element.ellipsis = true;
            out.push(kit.layout(self, &element, euclid::rect(area.min_x() + margin, y, width + kit.px(4.), line))?);
        }
        y += line;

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
        // White of the palette on a filled one: the tab bar's bright text
        // may be a color, like the green of Termius Dark
        let (bg, fg) = if on {
            super::filled(colors, colors.accent, 0.45)
        } else {
            (super::mix(colors.bg, colors.text, 0.08), colors.text)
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
        let mut c = ElementColors {
            border: BorderColor::default(),
            bg: bg.into(),
            text: fg.into(),
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: super::mix(bg, kit.colors.ansi[15], 0.1).into(),
            text: fg.into(),
        };
        super::border_follows_bg(&mut c);
        super::border_follows_bg(&mut hover);
        let mut element = Element::new(&kit.font, ElementContent::Text(label.to_string()))
            .display(DisplayType::Block)
            .min_height(Some(Dimension::Pixels(height - 2.)))
            .border(BoxDimension::new(Dimension::Pixels(1.)))
            .padding(BoxDimension {
                left: Dimension::Pixels(pad),
                right: Dimension::Pixels(pad),
                top: Dimension::Pixels(((height - 2. - cell_height) / 2.).floor().max(0.)),
                ..BoxDimension::default()
            })
            .colors(c)
            .hover_colors(Some(hover))
            .item_type(item);
        element.border_corners = Some(super::rounded_corners(Dimension::Pixels(kit.px(5.))));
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
        let (bg, fg) = if danger {
            super::filled(colors, colors.ansi[1], 1.0)
        } else if primary {
            super::filled(colors, colors.accent, 0.55)
        } else {
            (super::mix(colors.bg, colors.text, 0.1), colors.text)
        };
        self.sidebar_pill(kit, label, bg, fg, height, kit.px(12.), item)
    }
}
