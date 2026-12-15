//! The settings view. What it shows comes from the Lua config, which knows
//! the themes, the AI's models and key, and the session: the
//! `sidebar-settings` event gets `(window, pane, request)`, the request
//! being JSON, `{"op": "state"}` or `{"op": "...", "value": "..."}` for
//! what was clicked or typed, and returns, as JSON, what to show:
//!
//! ```json
//! {"sections": [{"title": "外觀", "rows": [
//!    {"kind": "choice", "label": "主題", "op": "theme", "value": "dark",
//!     "options": [{"label": "深色", "value": "dark"}]},
//!    {"kind": "buttons", "label": "重啟", "note": "...",
//!     "buttons": [{"text": "空閒時重啟", "op": "restart", "value": "wait"}]},
//!    {"kind": "input", "label": "API Key", "op": "key", "secret": true,
//!     "placeholder": "貼上新的 key，Enter 儲存"},
//!    {"kind": "input", "label": "模型", "op": "model", "value": "gpt-4o-mini"},
//!    {"kind": "info", "label": "快捷鍵", "text": "Ctrl+Shift+,  設定\n..."}]}],
//!  "message": "已切換主題", "error": false}
//! ```
//!
//! An answer with `"taken": true` says the value typed in was saved
//! even though `error` is set, so its box is emptied all the same.
//!
//! The view draws it: chips for a choice, buttons, a box to type into
//! (starting with its `value` unless it is secret), lines of text.
//! Nothing of it is in Rust, so that a setting is added in the Lua
//! config alone.
//!
//! A box is saved when it is left (261215): a click elsewhere, Tab, Esc,
//! another view; Enter still saves at once. Nothing is sent when its
//! text is what the row shows. Requests made while one is under way
//! wait their turn, so that a box saved by the click on a button goes
//! first and the button after it.
//!
//! `{"kind": "models", "op": "ai_model", "value": "...", "options": [...]}`
//! is a long list of chips (the models of an AI service, there can be
//! dozens): a search box over at most two lines of chips, which the wheel
//! scrolls a line at a time, with a thin scroll bar. Enter in its search
//! box picks the first match.

use super::field::TextField;
use super::icons::*;
use super::{Focus, Kit, SidebarItem};
use crate::scripting::guiwin::GuiWin;
use crate::termwindow::box_model::*;
use crate::termwindow::{TermWindowNotif, UIItemType};
use config::Dimension;
use mux_lua::MuxPane;
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use window::color::LinearRgba;
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsItem {
    Background,
    Refresh,
    /// A row, an option of it
    Choice(usize, usize),
    Button(usize, usize),
    Input(usize),
    /// The chips of a models row, around them: the wheel scrolls them
    Models(usize),
    Message,
}

/// How many lines of chips a models row shows at most
const MODEL_LINES: usize = 2;

/// Where a models row is scrolled to
#[derive(Debug, Clone, Default, Hash)]
struct ModelScroll {
    /// The first line shown
    first: usize,
    /// How many lines the chips took when last laid out
    lines: usize,
    /// The search the lines were laid out for; a new one starts at the top
    search: String,
}

#[derive(Debug, Clone, Default, Hash, Deserialize)]
#[serde(default)]
struct Opt {
    label: String,
    value: String,
}

#[derive(Debug, Clone, Default, Hash, Deserialize)]
#[serde(default)]
struct Button {
    text: String,
    op: String,
    value: String,
    danger: bool,
    primary: bool,
}

#[derive(Debug, Clone, Default, Hash, Deserialize)]
#[serde(default)]
struct SettingRow {
    kind: String,
    label: String,
    note: String,
    op: String,
    value: String,
    options: Vec<Opt>,
    buttons: Vec<Button>,
    text: String,
    secret: bool,
    placeholder: String,
}

#[derive(Debug, Clone, Default, Hash, Deserialize)]
#[serde(default)]
struct Section {
    title: String,
    rows: Vec<SettingRow>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Answer {
    sections: Vec<Section>,
    message: Option<String>,
    error: bool,
    /// Whether the value typed in was taken, which empties its box; when
    /// not given, it was unless there was an error. An error can come
    /// after a value was saved, as a key saved while the model is missing
    taken: Option<bool>,
}

#[derive(Default)]
pub(super) struct SettingsView {
    sections: Vec<Section>,
    /// What is typed into the input rows, by their op
    inputs: HashMap<String, TextField>,
    /// What is being done, while the Lua config is at it
    busy: Option<String>,
    message: Option<(String, bool)>,
    /// The config generation the state was asked for at; None: to ask
    loaded: Option<usize>,
    scroll: f32,
    max_scroll: f32,
    /// Requests made while one was under way: op, value, what to show
    pending: VecDeque<(String, String, Option<String>)>,
    /// The models rows, by their op
    models: HashMap<String, ModelScroll>,
}

impl SettingsView {
    pub fn hash_state<H: Hasher>(&self, h: &mut H) {
        self.sections.hash(h);
        let mut inputs: Vec<_> = self.inputs.iter().collect();
        inputs.sort_by(|a, b| a.0.cmp(b.0));
        inputs.hash(h);
        self.busy.hash(h);
        self.message.hash(h);
        self.scroll.to_bits().hash(h);
        let mut models: Vec<_> = self.models.iter().map(|(k, m)| (k, m.first)).collect();
        models.sort();
        models.hash(h);
    }

    /// The key of a row's box in `inputs`: a models row's is its search
    fn input_key(row: &SettingRow) -> Option<String> {
        match row.kind.as_str() {
            "input" => Some(row.op.clone()),
            "models" => Some(format!("{}#search", row.op)),
            _ => None,
        }
    }

    /// Asks the Lua config again the next time the view is drawn
    pub fn reload(&mut self) {
        self.loaded = None;
    }

    fn row(&self, idx: usize) -> Option<&SettingRow> {
        self.sections.iter().flat_map(|s| s.rows.iter()).nth(idx)
    }

    /// The box of an input row, if it was made already
    pub fn input_ref(&self, idx: usize) -> Option<&TextField> {
        let key = Self::input_key(self.row(idx)?)?;
        self.inputs.get(&key)
    }

    pub fn input_mut(&mut self, idx: usize) -> Option<&mut TextField> {
        let row = self.row(idx)?;
        let key = Self::input_key(row)?;
        // A row's value is what the box starts with: what is set now, to
        // change in place (261204). Never for a secret, nor a search
        let secret = row.secret;
        let start = if secret || row.kind == "models" {
            String::new()
        } else {
            row.value.clone()
        };
        Some(self.inputs.entry(key).or_insert_with(|| {
            let field = TextField::new(&start);
            if secret {
                field.secret()
            } else {
                field
            }
        }))
    }
}

fn item(settings_item: SettingsItem) -> UIItemType {
    UIItemType::Sidebar(SidebarItem::Settings(settings_item))
}

/// A filled bar of any size, as a stretched icon: a block would be at
/// least a line of text high
fn bar(kit: &Kit, width: f32, height: f32, color: LinearRgba) -> Element {
    Element::new(
        &kit.font,
        ElementContent::Poly {
            line_width: 1,
            poly: SizedPoly {
                poly: RULE,
                width: Dimension::Pixels(width),
                height: Dimension::Pixels(height),
            },
        },
    )
    .colors(text_colors(color))
}

fn text_colors(color: LinearRgba) -> ElementColors {
    ElementColors {
        border: BorderColor::default(),
        bg: LinearRgba::TRANSPARENT.into(),
        text: color.into(),
    }
}

impl crate::TermWindow {
    /// Asks the Lua config for what to show when that wasn't done yet or
    /// the config changed, as after a new theme
    pub(super) fn settings_view_refresh(&mut self) {
        let generation = self.config.generation();
        let view = &self.file_sidebar.settings;
        if view.busy.is_none() && view.loaded != Some(generation) {
            self.file_sidebar.settings.loaded = Some(generation);
            self.settings_request("state", "", None);
        }
    }

    /// Sends a request to the Lua config's sidebar-settings event
    fn settings_request(&mut self, op: &str, value: &str, busy: Option<String>) {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        let pane_id = match self.get_active_pane_no_overlay() {
            Some(pane) => pane.pane_id(),
            None => return,
        };
        let view = &mut self.file_sidebar.settings;
        if view.busy.is_some() {
            // Its turn comes when the one under way is answered; reading
            // the state again is done by every answer anyway
            if op != "state" {
                view.pending.push_back((op.to_string(), value.to_string(), busy));
            }
            return;
        }
        view.busy = Some(busy.unwrap_or_else(|| "正在讀取設定…".to_string()));
        let gui_win = GuiWin::new(self);
        let request = serde_json::json!({ "op": op, "value": value }).to_string();
        let op = op.to_string();
        promise::spawn::spawn(async move {
            let result = config::with_lua_config_on_main_thread(move |lua| async move {
                let lua = match lua {
                    Some(lua) => lua,
                    None => return Ok(None),
                };
                let value = config::lua::emit_async_callback(
                    &*lua,
                    (
                        "sidebar-settings".to_string(),
                        (gui_win, MuxPane(pane_id), request),
                    ),
                )
                .await?;
                Ok(match value {
                    mlua::Value::String(s) => Some(s.to_str()?.to_string()),
                    _ => None,
                })
            })
            .await
            .map_err(|err| format!("{err:#}"));
            window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                term_window.settings_answered(&op, result);
            })));
        })
        .detach();
    }

    fn settings_answered(&mut self, op: &str, result: Result<Option<String>, String>) {
        let view = &mut self.file_sidebar.settings;
        view.busy = None;
        match result {
            Ok(Some(text)) => match serde_json::from_str::<Answer>(&text) {
                Ok(answer) => {
                    let error = answer.error;
                    let taken = answer.taken.unwrap_or(!error);
                    if !answer.sections.is_empty() {
                        // A box nobody typed into shows the value it had:
                        // let it start again from the new one, as after
                        // going back to the defaults
                        let shown: HashMap<String, String> = view
                            .sections
                            .iter()
                            .flat_map(|s| s.rows.iter())
                            .filter(|r| r.kind == "input" && !r.secret)
                            .map(|r| (r.op.clone(), r.value.clone()))
                            .collect();
                        view.inputs
                            .retain(|op, field| shown.get(op).map_or(true, |v| field.text != *v));
                        // A models row with other models (another AI
                        // service, or the list folded and shown again)
                        // starts again at the top (newest, strongest
                        // first), with an empty search
                        let models_of = |sections: &[Section]| -> HashMap<String, Vec<String>> {
                            sections
                                .iter()
                                .flat_map(|s| s.rows.iter())
                                .filter(|r| r.kind == "models")
                                .map(|r| (r.op.clone(), r.options.iter().map(|o| o.value.clone()).collect()))
                                .collect()
                        };
                        let before = models_of(&view.sections);
                        let after = models_of(&answer.sections);
                        for (op, models) in &before {
                            if after.get(op) != Some(models) {
                                view.inputs.remove(&format!("{op}#search"));
                                view.models.remove(op);
                            }
                        }
                        view.sections = answer.sections;
                    }
                    let message = answer.message.filter(|m| !m.is_empty()).map(|m| (m, error));
                    // Reading the state again, as after a new theme, keeps
                    // what the last action said
                    if message.is_some() || op != "state" {
                        view.message = message;
                    }
                    // A value typed in was taken
                    if taken {
                        view.inputs.remove(op);
                    }
                }
                Err(err) => {
                    view.message = Some((format!("sidebar-settings 返回的不是要的 JSON：{err}"), true))
                }
            },
            Ok(None) => {
                view.message = Some((
                    "Lua 配置裡沒有處理 sidebar-settings 事件，設定沒法顯示".to_string(),
                    true,
                ))
            }
            Err(err) => view.message = Some((format!("sidebar-settings 出錯：{err}"), true)),
        }
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
        if let Some((op, value, busy)) = self.file_sidebar.settings.pending.pop_front() {
            self.settings_request(&op, &value, busy);
        }
    }

    /// Enter in an input row: sends what was typed
    pub(super) fn settings_submit(&mut self, idx: usize) {
        if self.settings_save(idx, true) {
            self.file_sidebar.focus = None;
        }
    }

    /// Sends what was typed into a row's box when it changed; true when
    /// the box is done with. `enter`: Enter was pressed, which says so when
    /// nothing changed, and in a models row picks the first match
    fn settings_save(&mut self, idx: usize, enter: bool) -> bool {
        let view = &mut self.file_sidebar.settings;
        let row = match view.row(idx) {
            Some(row) => row.clone(),
            None => return true,
        };
        let text = view
            .input_ref(idx)
            .map(|f| f.text.trim().to_string())
            .unwrap_or_default();
        if row.kind == "models" {
            if !enter || text.is_empty() {
                return !enter;
            }
            let search = text.to_lowercase();
            let first = row.options.iter().find(|o| {
                o.label.to_lowercase().contains(&search) || o.value.to_lowercase().contains(&search)
            });
            if let Some(opt) = first {
                if opt.value != row.value {
                    self.settings_request(&row.op, &opt.value, Some(format!("正在換成 {}…", opt.label)));
                }
            }
            return true;
        }
        if text.is_empty() || (!row.secret && text == row.value) {
            if enter && !text.is_empty() {
                view.message = Some((format!("{}沒有改動", row.label), false));
                if let Some(window) = self.window.as_ref() {
                    window.invalidate();
                }
            }
            return true;
        }
        self.settings_request(&row.op, &text, Some(format!("正在儲存{}…", row.label)));
        true
    }

    /// The box that has the keyboard is being left: saves it, so that
    /// nothing needs Enter (261215)
    pub(super) fn settings_leave_field(&mut self) {
        // Only the settings view has this focus, even while another view
        // is being shown in its place
        if let Some(Focus::Setting(idx)) = self.file_sidebar.focus {
            self.settings_save(idx, false);
        }
    }

    /// Tab and Shift+Tab: saves the box and goes to the next or the
    /// previous one
    pub(super) fn settings_next_field(&mut self, idx: usize, back: bool) {
        self.settings_save(idx, false);
        let view = &self.file_sidebar.settings;
        let count = view.sections.iter().map(|s| s.rows.len()).sum::<usize>();
        let is_field = |i: usize| view.row(i).map_or(false, |r| SettingsView::input_key(r).is_some());
        let mut i = idx;
        let next = loop {
            i = if back {
                if i == 0 {
                    break None;
                }
                i - 1
            } else {
                i + 1
            };
            if i >= count {
                break None;
            }
            if is_field(i) {
                break Some(i);
            }
        };
        self.file_sidebar.focus = next.map(Focus::Setting);
        if next.is_none() {
            self.file_sidebar.caret = None;
        }
    }

    pub(super) fn build_settings_view(
        &mut self,
        kit: &Kit,
        area: RectF,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return Ok(vec![]),
        };
        let mut view = std::mem::take(&mut self.file_sidebar.settings);
        let focus = self.file_sidebar.focus;
        let result = self.build_settings_inner(kit, area, &window, &mut view, focus);
        self.file_sidebar.settings = view;
        let (out, caret) = result?;
        self.file_sidebar.caret = caret;
        Ok(out)
    }

    fn build_settings_inner(
        &mut self,
        kit: &Kit,
        area: RectF,
        window: &::window::Window,
        view: &mut SettingsView,
        focus: Option<Focus>,
    ) -> anyhow::Result<(Vec<ComputedElement>, Option<RectF>)> {
        let colors = kit.colors.clone();
        let cell_height = kit.cell_height();
        let margin = kit.px(14.);
        let width = area.width() - 2. * margin;
        let line = (cell_height + kit.px(5.)).round();
        let header_height = kit.px(super::list::HEADER_HEIGHT).max(cell_height + kit.px(12.));
        let mut out = vec![];
        let mut caret = None;

        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None)
                .item_type(item(SettingsItem::Background)),
            area,
        )?);

        // ---- The header
        out.push(kit.layout(
            self,
            &Element::new(&kit.font, ElementContent::Text("設定".to_string()))
                .display(DisplayType::Block)
                .padding(BoxDimension {
                    left: Dimension::Pixels(kit.px(14.)),
                    top: Dimension::Pixels(((header_height - cell_height) / 2.).floor()),
                    ..BoxDimension::default()
                })
                .colors(text_colors(colors.bright)),
            euclid::rect(area.min_x(), area.min_y(), area.width() / 2., header_height),
        )?);
        let button = kit.px(26.);
        out.push(kit.layout(
            self,
            &kit.button(
                REFRESH,
                button,
                kit.px(16.),
                colors.dim,
                false,
                SidebarItem::Settings(SettingsItem::Refresh),
            ),
            euclid::rect(
                area.max_x() - kit.px(8.) - button,
                area.min_y() + ((header_height - button) / 2.).round(),
                button,
                button,
            ),
        )?);

        // ---- The message at the bottom
        let mut bottom = area.max_y() - kit.px(4.);
        let footer = match (&view.busy, &view.message) {
            (Some(busy), _) => Some((busy.clone(), colors.dim)),
            (None, Some((text, error))) => Some((
                text.clone(),
                if *error { colors.ansi[9] } else { colors.ansi[10] },
            )),
            _ => None,
        };
        if let Some((text, color)) = footer {
            let wrapped = super::ai::wrap(&kit.font, window, &text, width);
            let lines = wrapped.lines.len().clamp(1, 4);
            let h = lines as f32 * line + kit.px(8.);
            let top = bottom - h;
            let rule: RectF =
                euclid::rect(area.min_x() + kit.px(8.), top, area.width() - kit.px(16.), 1.);
            out.push(kit.layout(self, &kit.block(&rule, colors.edge, None), rule)?);
            let back = euclid::rect(area.min_x(), top + 1., area.width(), h - 1.);
            out.push(kit.layout(
                self,
                &kit.block(&back, LinearRgba::TRANSPARENT, None)
                    .item_type(item(SettingsItem::Message)),
                back,
            )?);
            for (i, l) in wrapped.lines.iter().take(lines).enumerate() {
                out.push(kit.layout(
                    self,
                    &Element::new(&kit.font, ElementContent::Text(text[l.start..l.end].to_string()))
                        .colors(text_colors(color)),
                    euclid::rect(
                        area.min_x() + margin,
                        top + kit.px(4.) + i as f32 * line + ((line - cell_height) / 2.).floor(),
                        width + kit.px(4.),
                        cell_height,
                    ),
                )?);
            }
            bottom = top - kit.px(2.);
        }

        // ---- The sections, scrolled; only what fits whole is drawn
        let body: RectF = euclid::rect(
            area.min_x(),
            area.min_y() + header_height,
            area.width(),
            (bottom - area.min_y() - header_height).max(0.),
        );
        let visible =
            |top: f32, h: f32| top >= body.min_y() - 0.5 && top + h <= body.max_y() + 0.5;
        let mut y = body.min_y() - view.scroll;
        let label_height = (cell_height + kit.px(6.)).round();
        let chip_h = (cell_height + kit.px(8.)).round();
        let button_h = (cell_height + kit.px(12.)).round();
        let input_h = (cell_height + kit.px(12.)).round();
        let sections = view.sections.clone();
        if sections.is_empty() && view.busy.is_none() && view.message.is_none() {
            out.push(kit.layout(
                self,
                &Element::new(&kit.font, ElementContent::Text("沒有設定可顯示".to_string()))
                    .colors(text_colors(colors.dim)),
                euclid::rect(area.min_x() + margin, y + kit.px(6.), width, line),
            )?);
        }
        let mut idx = 0;
        for section in &sections {
            y += kit.px(4.);
            if visible(y, label_height) {
                out.push(kit.layout(
                    self,
                    &Element::new(&kit.font, ElementContent::Text(section.title.clone()))
                        .colors(text_colors(colors.accent)),
                    euclid::rect(area.min_x() + margin, y + kit.px(3.), width, label_height),
                )?);
            }
            y += label_height + kit.px(2.);
            for row in &section.rows {
                let row_idx = idx;
                idx += 1;
                if !row.label.is_empty() {
                    if visible(y, label_height) {
                        out.push(kit.layout(
                            self,
                            &Element::new(&kit.font, ElementContent::Text(row.label.clone()))
                                .colors(text_colors(colors.text)),
                            euclid::rect(area.min_x() + margin, y, width, label_height),
                        )?);
                    }
                    y += label_height;
                }
                let mut texts = vec![];
                if !row.note.is_empty() {
                    texts.push(row.note.clone());
                }
                if row.kind == "info" && !row.text.is_empty() {
                    texts.push(row.text.clone());
                }
                for text in texts {
                    let wrapped = super::ai::wrap(&kit.font, window, &text, width);
                    for l in &wrapped.lines {
                        if visible(y, line) {
                            out.push(kit.layout(
                                self,
                                &Element::new(
                                    &kit.font,
                                    ElementContent::Text(text[l.start..l.end].to_string()),
                                )
                                .colors(text_colors(colors.dim)),
                                euclid::rect(
                                    area.min_x() + margin,
                                    y + ((line - cell_height) / 2.).floor(),
                                    width + kit.px(4.),
                                    cell_height,
                                ),
                            )?);
                        }
                        y += line;
                    }
                }
                match row.kind.as_str() {
                    "choice" => {
                        let mut x = area.min_x() + margin;
                        for (o, opt) in row.options.iter().enumerate() {
                            let w = self.sidebar_measure(kit, &opt.label) + kit.px(16.) + 2.;
                            if x + w > area.max_x() - margin && x > area.min_x() + margin {
                                x = area.min_x() + margin;
                                y += chip_h + kit.px(4.);
                            }
                            if visible(y, chip_h) {
                                let chip = self.sidebar_chip(
                                    kit,
                                    &opt.label,
                                    opt.value == row.value,
                                    chip_h,
                                    w,
                                    item(SettingsItem::Choice(row_idx, o)),
                                );
                                out.push(kit.layout(self, &chip, kit.pill_rect(x, y, w, chip_h))?);
                            }
                            x += w + kit.px(4.);
                        }
                        y += chip_h + kit.px(4.);
                    }
                    "buttons" => {
                        let mut x = area.min_x() + margin;
                        for (b, btn) in row.buttons.iter().enumerate() {
                            let w = self.sidebar_measure(kit, &btn.text) + kit.px(24.) + 2.;
                            if x + w > area.max_x() - margin && x > area.min_x() + margin {
                                x = area.min_x() + margin;
                                y += button_h + kit.px(4.);
                            }
                            if visible(y, button_h) {
                                let element = self.sidebar_button(
                                    kit,
                                    &btn.text,
                                    btn.primary,
                                    btn.danger,
                                    button_h,
                                    w,
                                    item(SettingsItem::Button(row_idx, b)),
                                );
                                out.push(kit.layout(self, &element, kit.pill_rect(x, y, w, button_h))?);
                            }
                            x += w + kit.px(6.);
                        }
                        y += button_h + kit.px(4.);
                    }
                    "input" => {
                        let field = view.input_mut(row_idx).cloned().unwrap_or_default();
                        if visible(y, input_h) {
                            let focused = focus == Some(Focus::Setting(row_idx));
                            let drawn = self.draw_field(
                                kit,
                                euclid::rect(area.min_x() + margin, y, width, input_h),
                                &field,
                                focused,
                                &row.placeholder,
                                SidebarItem::Settings(SettingsItem::Input(row_idx)),
                                0.,
                            )?;
                            out.extend(drawn.elements);
                            if drawn.caret.is_some() {
                                caret = drawn.caret;
                            }
                        }
                        y += input_h + kit.px(4.);
                    }
                    "models" => {
                        // The search box
                        let field = view.input_mut(row_idx).cloned().unwrap_or_default();
                        if visible(y, input_h) {
                            let focused = focus == Some(Focus::Setting(row_idx));
                            let placeholder = if row.placeholder.is_empty() {
                                "搜尋模型"
                            } else {
                                row.placeholder.as_str()
                            };
                            let drawn = self.draw_field(
                                kit,
                                euclid::rect(area.min_x() + margin, y, width, input_h),
                                &field,
                                focused,
                                placeholder,
                                SidebarItem::Settings(SettingsItem::Input(row_idx)),
                                0.,
                            )?;
                            out.extend(drawn.elements);
                            if drawn.caret.is_some() {
                                caret = drawn.caret;
                            }
                        }
                        y += input_h + kit.px(4.);

                        // The chips that match, in lines as wide as the
                        // box less the scroll bar
                        let search = field.text.trim().to_lowercase();
                        let gap = kit.px(4.);
                        let bar_w = kit.px(3.);
                        let inner = width - bar_w - kit.px(6.);
                        let mut lines: Vec<Vec<(usize, f32, f32)>> = vec![];
                        let mut x = 0.;
                        for (o, opt) in row.options.iter().enumerate() {
                            if !search.is_empty()
                                && !opt.label.to_lowercase().contains(&search)
                                && !opt.value.to_lowercase().contains(&search)
                            {
                                continue;
                            }
                            let w = (self.sidebar_measure(kit, &opt.label) + kit.px(16.) + 2.).min(inner);
                            if lines.is_empty() || (x > 0. && x + w > inner) {
                                lines.push(vec![]);
                                x = 0.;
                            }
                            lines.last_mut().unwrap().push((o, x, w));
                            x += w + gap;
                        }
                        let state = view.models.entry(row.op.clone()).or_default();
                        if state.search != search {
                            state.search = search.clone();
                            state.first = 0;
                        }
                        state.lines = lines.len();
                        let max_first = lines.len().saturating_sub(MODEL_LINES);
                        state.first = state.first.min(max_first);
                        let first = state.first;
                        let shown = lines.len().clamp(1, MODEL_LINES);
                        let box_h = shown as f32 * (chip_h + gap) - gap;
                        let left = area.min_x() + margin;
                        if visible(y, box_h) {
                            // Under the chips, for the wheel between them
                            let back = euclid::rect(left, y, width, box_h);
                            out.push(kit.layout(
                                self,
                                &kit.block(&back, LinearRgba::TRANSPARENT, None)
                                    .item_type(item(SettingsItem::Models(row_idx))),
                                back,
                            )?);
                            if lines.is_empty() {
                                let text = if row.options.is_empty() {
                                    "還沒有模型列表"
                                } else {
                                    "沒有匹配的模型"
                                };
                                out.push(kit.layout(
                                    self,
                                    &Element::new(&kit.font, ElementContent::Text(text.to_string()))
                                        .colors(text_colors(colors.dim)),
                                    euclid::rect(
                                        left,
                                        y + ((chip_h - cell_height) / 2.).floor(),
                                        width,
                                        cell_height,
                                    ),
                                )?);
                            }
                            for (l, chips) in lines.iter().enumerate().skip(first).take(MODEL_LINES) {
                                let ly = y + (l - first) as f32 * (chip_h + gap);
                                for &(o, cx, w) in chips {
                                    let opt = &row.options[o];
                                    let chip = self.sidebar_chip(
                                        kit,
                                        &opt.label,
                                        opt.value == row.value,
                                        chip_h,
                                        w,
                                        item(SettingsItem::Choice(row_idx, o)),
                                    );
                                    out.push(kit.layout(
                                        self,
                                        &chip,
                                        kit.pill_rect(left + cx, ly, w, chip_h),
                                    )?);
                                }
                            }
                            if lines.len() > MODEL_LINES {
                                // The scroll bar: a faint track, the part
                                // shown in the dim color
                                let bx = left + width - bar_w;
                                out.push(kit.layout(
                                    self,
                                    &bar(kit, bar_w, box_h, colors.edge),
                                    euclid::rect(bx, y, bar_w, box_h),
                                )?);
                                let thumb = (box_h * MODEL_LINES as f32 / lines.len() as f32)
                                    .max(kit.px(10.))
                                    .min(box_h);
                                let ty = y + (box_h - thumb) * first as f32 / max_first as f32;
                                out.push(kit.layout(
                                    self,
                                    &bar(kit, bar_w, thumb, colors.dim),
                                    euclid::rect(bx, ty, bar_w, thumb),
                                )?);
                            }
                        }
                        y += box_h + kit.px(4.);
                    }
                    _ => {}
                }
                y += kit.px(8.);
            }
            y += kit.px(6.);
        }
        let content = y + view.scroll - body.min_y();
        view.max_scroll = (content - body.height()).max(0.);
        view.scroll = view.scroll.min(view.max_scroll);
        Ok((out, caret))
    }

    pub(super) fn mouse_event_settings_view(
        &mut self,
        settings_item: SettingsItem,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        match event.kind {
            WMEK::Move => {
                context.set_cursor(Some(match settings_item {
                    SettingsItem::Input(_) => CursorIcon::Text,
                    _ => CursorIcon::Default,
                }));
            }
            WMEK::VertScrollLines(amount) => {
                let view = &mut self.file_sidebar.settings;
                // Over a models row's chips: a line of them at a time
                let models_row = match settings_item {
                    SettingsItem::Models(idx) | SettingsItem::Choice(idx, _) => view
                        .row(idx)
                        .filter(|r| r.kind == "models")
                        .map(|r| r.op.clone()),
                    _ => None,
                };
                let list = models_row
                    .and_then(|op| view.models.get_mut(&op))
                    .filter(|m| m.lines > MODEL_LINES);
                if let Some(m) = list {
                    let max_first = (m.lines - MODEL_LINES) as isize;
                    m.first = (m.first as isize - amount as isize).clamp(0, max_first) as usize;
                } else {
                    view.scroll = (view.scroll - 40. * amount as f32).clamp(0., view.max_scroll);
                }
                context.invalidate();
            }
            WMEK::Press(MousePress::Left) => {
                match settings_item {
                    SettingsItem::Background | SettingsItem::Models(_) => {}
                    SettingsItem::Refresh => {
                        self.file_sidebar.settings.message = None;
                        self.settings_request("state", "", None);
                    }
                    SettingsItem::Message => self.file_sidebar.settings.message = None,
                    SettingsItem::Input(idx) => {
                        if self.file_sidebar.focus != Some(Focus::Setting(idx)) {
                            self.settings_leave_field();
                            self.file_sidebar.focus = Some(Focus::Setting(idx));
                        }
                    }
                    SettingsItem::Choice(idx, o) => {
                        let found = self.file_sidebar.settings.row(idx).and_then(|row| {
                            row.options
                                .get(o)
                                .map(|opt| (row.op.clone(), opt.value.clone(), opt.label.clone(), row.value == opt.value))
                        });
                        if let Some((op, value, label, same)) = found {
                            if !same {
                                self.file_sidebar_blur();
                                self.settings_request(&op, &value, Some(format!("正在換成 {label}…")));
                            }
                        }
                    }
                    SettingsItem::Button(idx, b) => {
                        let found = self.file_sidebar.settings.row(idx).and_then(|row| {
                            row.buttons
                                .get(b)
                                .map(|btn| (btn.op.clone(), btn.value.clone(), btn.text.clone()))
                        });
                        if let Some((op, value, text)) = found {
                            self.file_sidebar_blur();
                            self.settings_request(&op, &value, Some(format!("{text}…")));
                        }
                    }
                }
                context.invalidate();
            }
            _ => {}
        }
    }
}
