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
//!
//! A row takes one line: its name on the left, what sets it on the right.
//! A choice that doesn't fit there goes under the name. Other rows:
//!
//! - `switch`: a choice between two options, off and on
//! - `step`: a choice with a button to the option before and the one after,
//!   which goes on for as long as it is held
//! - `themes`: a choice with a swatch for each option, whose `colors` are
//!   the background and then the dots on it
//! - `keys`: the options are a name and a key each, to read only
//!
//! A button that is `plain` is a label alone, one that is `last` stands at
//! the right end. A choice can have an `add` op: a button to add an option.

use super::field::{rounded, TextField};
use super::icons::*;
use super::{Focus, Kit, SidebarItem};
use crate::scripting::guiwin::GuiWin;
use crate::termwindow::box_model::*;
use crate::termwindow::{TermWindowNotif, UIItemType};
use config::{t, tf, Dimension, RgbaColor};
use mux_lua::MuxPane;
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::convert::TryFrom;
use std::hash::{Hash, Hasher};
use std::time::Duration;
use window::color::LinearRgba;
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsItem {
    Background,
    /// A row, an option of it
    Choice(usize, usize),
    /// The plus (true) or the minus of a step row
    Step(usize, bool),
    Button(usize, usize),
    /// The button of a choice that adds an option
    Add(usize),
    Input(usize),
    /// The chips of a models row, around them: the wheel scrolls them
    Models(usize),
    Message,
}

/// How many lines of chips a models row shows at most
const MODEL_LINES: usize = 2;
/// How long after the last click a step row's value is set
const STEP_SETTLES: Duration = Duration::from_millis(250);
/// How long a button of a step row is held before it goes on by itself, how
/// long each further step takes, and after how many of them it goes twice as
/// fast
const HOLD_STARTS: Duration = Duration::from_millis(400);
const HOLD_STEP: Duration = Duration::from_millis(70);
const HOLD_SPEEDS_UP: usize = 12;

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
    colors: Vec<String>,
}

#[derive(Debug, Clone, Default, Hash, Deserialize)]
#[serde(default)]
struct Button {
    text: String,
    op: String,
    value: String,
    danger: bool,
    primary: bool,
    plain: bool,
    last: bool,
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
    add: String,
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
    /// How many times a step row was clicked: see settings_step
    steps: usize,
    /// The button of a step row that is held: its number in `holds`
    held: Option<usize>,
    holds: usize,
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

    /// Has a step row show the value it was clicked to, before the Lua
    /// config has it
    fn show_pending_steps(&mut self) {
        let rows = self.sections.iter_mut().flat_map(|s| s.rows.iter_mut());
        for row in rows.filter(|r| r.kind == "step") {
            if let Some((_, value, _)) = self.pending.iter().find(|(op, ..)| *op == row.op) {
                row.value = value.clone();
            }
        }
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
        view.busy = Some(busy.unwrap_or_else(|| t!("Loading…", "正在讀取設定…", "正在读取设置…").to_string()));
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

    /// The minus or the plus of a step row was pressed: a step, and more of
    /// them for as long as it is held (261226)
    fn settings_step_pressed(&mut self, idx: usize, more: bool) {
        if !self.settings_step(idx, more) {
            return;
        }
        let view = &mut self.file_sidebar.settings;
        view.holds += 1;
        let hold = view.holds;
        view.held = Some(hold);
        self.settings_step_again(hold, idx, more, 0);
    }

    /// Takes the next step after a while, if the button is still held then
    fn settings_step_again(&mut self, hold: usize, idx: usize, more: bool, taken: usize) {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        let wait = match taken {
            0 => HOLD_STARTS,
            n if n < HOLD_SPEEDS_UP => HOLD_STEP,
            _ => HOLD_STEP / 2,
        };
        promise::spawn::spawn(async move {
            smol::Timer::after(wait).await;
            window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                if term_window.file_sidebar.settings.held == Some(hold)
                    && term_window.settings_step(idx, more)
                {
                    term_window.settings_step_again(hold, idx, more, taken + 1);
                }
            })));
        })
        .detach();
    }

    /// The mouse button was released, or the window lost the focus
    pub fn settings_step_released(&mut self) {
        if self.file_sidebar.settings.held.take().is_some() {
            self.settings_steps_settle();
        }
    }

    /// Goes to the option before or after the one a step row shows; false at
    /// the end. Its number changes at once, and the next step goes on from
    /// there, but the Lua config is only asked when no more steps come: it
    /// reloads the configuration, which takes long enough to lose clicks
    /// otherwise (261226).
    fn settings_step(&mut self, idx: usize, more: bool) -> bool {
        let view = &mut self.file_sidebar.settings;
        // From the value the row has by now, not from the one it was last
        // painted with
        let found = view.row(idx).and_then(|row| {
            let at = row.options.iter().position(|o| o.value == row.value)?;
            let to = if more { at + 1 } else { at.checked_sub(1)? };
            let opt = row.options.get(to)?;
            Some((row.op.clone(), opt.value.clone(), opt.label.clone()))
        });
        let (op, value, label) = match found {
            Some(found) => found,
            None => return false,
        };
        let busy = tf!("Switching to {label}…", "正在換成 {label}…", "正在换成 {label}…");
        view.pending.retain(|(pending, ..)| *pending != op);
        view.pending.push_back((op, value, Some(busy)));
        view.show_pending_steps();
        self.settings_steps_settle();
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
        true
    }

    /// Asks the Lua config for what was stepped to, unless more steps come
    fn settings_steps_settle(&mut self) {
        let view = &mut self.file_sidebar.settings;
        view.steps += 1;
        let steps = view.steps;
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        promise::spawn::spawn(async move {
            smol::Timer::after(STEP_SETTLES).await;
            window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                let view = &term_window.file_sidebar.settings;
                // While one is under way, its answer goes on with the next
                if view.steps == steps && view.busy.is_none() {
                    term_window.settings_next_request();
                }
            })));
        })
        .detach();
    }

    fn settings_next_request(&mut self) {
        // The button of a step row is held: when it is let go of
        if self.file_sidebar.settings.held.is_some() {
            return;
        }
        if let Some((op, value, busy)) = self.file_sidebar.settings.pending.pop_front() {
            self.settings_request(&op, &value, busy);
        }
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
                        view.show_pending_steps();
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
                    view.message = Some((tf!("sidebar-settings did not return the JSON expected: {err}", "sidebar-settings 返回的不是要的 JSON：{err}", "sidebar-settings 返回的不是要的 JSON：{err}"), true))
                }
            },
            Ok(None) => {
                view.message = Some((
                    t!(
                        "The Lua configuration has no handler for sidebar-settings, so there is nothing to show",
                        "Lua 配置裡沒有處理 sidebar-settings 事件，設定沒法顯示",
                        "Lua 配置里没有处理 sidebar-settings 事件，设置没法显示",
                    )
                    .to_string(),
                    true,
                ))
            }
            Err(err) => view.message = Some((tf!("sidebar-settings failed: {err}", "sidebar-settings 出錯：{err}", "sidebar-settings 出错：{err}"), true)),
        }
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
        self.settings_next_request();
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
                    self.settings_request(&row.op, &opt.value, Some(tf!("Switching to {}…", "正在換成 {}…", "正在换成 {}…", opt.label)));
                }
            }
            return true;
        }
        if text.is_empty() || (!row.secret && text == row.value) {
            if enter && !text.is_empty() {
                view.message = Some((tf!("{}: nothing changed", "{}沒有改動", "{}没有改动", row.label), false));
                if let Some(window) = self.window.as_ref() {
                    window.invalidate();
                }
            }
            return true;
        }
        self.settings_request(&row.op, &text, Some(tf!("Saving {}…", "正在儲存{}…", "正在保存{}…", row.label)));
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
        let small = kit.small();
        let cell_height = kit.cell_height();
        let margin = kit.px(16.);
        let width = area.width() - 2. * margin;
        let left = area.min_x() + margin;
        let right = area.max_x() - margin;
        let mut out = vec![];
        let mut caret = None;

        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None)
                .item_type(item(SettingsItem::Background)),
            area,
        )?);

        // ---- The message at the bottom, in a box of its own
        let small_line = (small.cell_height() + kit.px(3.)).round();
        let mut bottom = area.max_y() - kit.px(8.);
        let footer = match (&view.busy, &view.message) {
            (Some(busy), _) => Some((busy.clone(), colors.dim)),
            (None, Some((text, error))) => Some((
                text.clone(),
                if *error { colors.danger } else { colors.icon },
            )),
            _ => None,
        };
        if let Some((text, color)) = footer {
            let pad = kit.px(10.);
            let rect_w = area.width() - 2. * kit.px(12.);
            let wrapped = super::ai::wrap(&small.font, window, &text, rect_w - 2. * pad);
            let lines = wrapped.lines.len().clamp(1, 4);
            let h = lines as f32 * small_line + 2. * kit.px(7.);
            let rect = euclid::rect(area.min_x() + kit.px(12.), bottom - h, rect_w, h);
            out.push(kit.layout(
                self,
                &rounded(kit, &rect, colors.hover, kit.px(super::RADIUS))
                    .item_type(item(SettingsItem::Message)),
                rect,
            )?);
            for (i, l) in wrapped.lines.iter().take(lines).enumerate() {
                out.push(small.text(
                    self,
                    &text[l.start..l.end],
                    color,
                    rect.min_x() + pad,
                    rect.min_y() + kit.px(7.) + i as f32 * small_line,
                    rect_w - 2. * pad + kit.px(2.),
                    small_line,
                )?);
            }
            bottom = rect.min_y() - kit.px(4.);
        }

        // ---- The sections, scrolled; only what fits whole is drawn
        let body: RectF = euclid::rect(
            area.min_x(),
            area.min_y() + kit.px(4.),
            area.width(),
            (bottom - area.min_y() - kit.px(4.)).max(0.),
        );
        let visible =
            |top: f32, h: f32| top >= body.min_y() - 0.5 && top + h <= body.max_y() + 0.5;
        let mut y = body.min_y() - view.scroll;
        let control_h = kit.px(28.).max(cell_height + kit.px(8.)).round();
        let row_h = kit.px(36.).max(control_h + kit.px(6.)).round();
        let chip_h = (cell_height + kit.px(8.)).round();
        let input_h = kit.px(30.).max(cell_height + kit.px(10.)).round();
        let title_h = kit.px(28.);
        // A line of text that wraps (261219): a long name, a long plain button
        let line_h = (cell_height + kit.px(4.)).round();
        let sections = view.sections.clone();
        // The names of the boxes to type into take one column
        let mut name_w: f32 = 0.;
        for row in sections.iter().flat_map(|s| s.rows.iter()) {
            if row.kind == "input" {
                name_w = name_w.max(self.sidebar_measure(kit, &row.label));
            }
        }
        // At most 40% of the width, but not under 64: with the sidebar at
        // its narrowest 40% is less than that, and f32::clamp panics when
        // its min is over its max, which closed the program (261219)
        let name_w = (name_w + kit.px(16.)).clamp(kit.px(64.), (width * 0.4).max(kit.px(64.)));
        if sections.is_empty() && view.busy.is_none() && view.message.is_none() {
            out.push(kit.text(self, t!("No settings to show", "沒有設定可顯示", "没有设置可显示"), colors.dim, left, y, width, row_h)?);
        }
        let mut idx = 0;
        for (n, section) in sections.iter().enumerate() {
            if n > 0 {
                y += kit.px(12.);
            }
            if visible(y, title_h) {
                out.push(small.text(self, &section.title, colors.dim, left, y, width, title_h)?);
            }
            y += title_h;
            for row in &section.rows {
                let row_idx = idx;
                idx += 1;
                // What stands on the right of the name, and how wide it is
                let option_w = |opt: &Opt| self.sidebar_measure(kit, &opt.label) + kit.px(16.) + 2.;
                let button_w = |b: &Button| self.sidebar_measure(kit, &b.text) + kit.px(24.) + 2.;
                let label_w = self.sidebar_measure(kit, &row.label);
                let add_w = if row.add.is_empty() { 0. } else { control_h + kit.px(4.) };
                let control_w = match row.kind.as_str() {
                    "choice" => row.options.iter().map(|o| option_w(o)).sum::<f32>() + 4. + add_w,
                    "buttons" => {
                        row.buttons.iter().map(|b| button_w(b)).sum::<f32>()
                            + kit.px(4.) * row.buttons.len().saturating_sub(1) as f32
                    }
                    "switch" => kit.px(34.),
                    "step" => 2. * control_h + kit.px(32.),
                    _ => 0.,
                };
                let beside = !row.label.is_empty()
                    && control_w > 0.
                    && label_w + kit.px(12.) + control_w <= width;

                // ---- The name, with the note under it
                let named = !row.label.is_empty() && row.kind != "input";
                let mut control_y = y + ((row_h - control_h) / 2.).round();
                if named {
                    let note_w = if beside { width - control_w - kit.px(12.) } else { width };
                    let note = if row.note.is_empty() {
                        None
                    } else {
                        Some(super::ai::wrap(&small.font, window, &row.note, note_w))
                    };
                    let notes = note.as_ref().map_or(0, |n| n.lines.len());
                    // A name too long for the row wraps onto more lines, when
                    // nothing stands beside it (261219)
                    let label = if label_w > note_w + 1. {
                        Some(super::ai::wrap(&kit.font, window, &row.label, note_w))
                    } else {
                        None
                    };
                    let label_extra = label
                        .as_ref()
                        .map_or(0., |w| w.lines.len().saturating_sub(1) as f32 * line_h);
                    match &label {
                        Some(wrapped) => {
                            for (i, l) in wrapped.lines.iter().enumerate() {
                                let ly = y + i as f32 * line_h;
                                if visible(ly, row_h) {
                                    out.push(kit.text(
                                        self,
                                        &row.label[l.start..l.end],
                                        colors.text,
                                        left,
                                        ly,
                                        note_w,
                                        row_h,
                                    )?);
                                }
                            }
                        }
                        None => {
                            if visible(y, row_h) {
                                out.push(kit.text(self, &row.label, colors.text, left, y, note_w, row_h)?);
                            }
                        }
                    }
                    // The name moves up for the note by what is free under it
                    let mut ny = y + label_extra + ((row_h + cell_height) / 2.).round();
                    if let Some(note) = &note {
                        for l in note.lines.iter().take(notes) {
                            if visible(ny, small_line) {
                                out.push(small.text(
                                    self,
                                    &row.note[l.start..l.end],
                                    colors.dim,
                                    left,
                                    ny,
                                    note_w + kit.px(2.),
                                    small_line,
                                )?);
                            }
                            ny += small_line;
                        }
                    }
                    let h = (row_h + label_extra)
                        .max(if notes > 0 { ny + kit.px(6.) - y } else { 0. });
                    if beside {
                        control_y = y + ((h - control_h) / 2.).round();
                    }
                    y += h;
                }

                if !row.add.is_empty() && visible(control_y, control_h) {
                    out.push(kit.layout(
                        self,
                        &kit.button(
                            ADD,
                            control_h,
                            kit.px(16.),
                            colors.icon,
                            false,
                            SidebarItem::Settings(SettingsItem::Add(row_idx)),
                        ),
                        euclid::rect(right - control_h + kit.px(4.), control_y, control_h, control_h),
                    )?);
                }

                match row.kind.as_str() {
                    "choice" if beside => {
                        // The options side by side in one box
                        let w = control_w - add_w;
                        let x0 = right - control_w;
                        if visible(control_y, control_h) {
                            let rect = euclid::rect(x0, control_y, w, control_h);
                            out.push(kit.layout(
                                self,
                                &rounded(kit, &rect, colors.hover, kit.px(super::RADIUS)),
                                rect,
                            )?);
                            let mut x = x0 + 2.;
                            for (o, opt) in row.options.iter().enumerate() {
                                let w = option_w(opt);
                                let segment = self.sidebar_segment(
                                    kit,
                                    &opt.label,
                                    opt.value == row.value,
                                    control_h - 4.,
                                    item(SettingsItem::Choice(row_idx, o)),
                                );
                                out.push(kit.layout(
                                    self,
                                    &segment,
                                    kit.pill_rect(x, control_y + 2., w, control_h - 4.),
                                )?);
                                x += w;
                            }
                        }
                    }
                    "choice" => {
                        let mut x = left;
                        for (o, opt) in row.options.iter().enumerate() {
                            let w = option_w(opt);
                            if x + w > right && x > left {
                                x = left;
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
                        y += chip_h + kit.px(8.);
                    }
                    "themes" => {
                        const COLUMNS: usize = 3;
                        let gap = kit.px(10.);
                        let w = ((width - gap * (COLUMNS - 1) as f32) / COLUMNS as f32).floor();
                        let h = kit.px(34.);
                        let name_h = (small.cell_height() + kit.px(6.)).round();
                        let cell = h + name_h + kit.px(8.);
                        // Room for the ring around the first line
                        y += kit.px(4.);
                        for (o, opt) in row.options.iter().enumerate() {
                            let x = left + (o % COLUMNS) as f32 * (w + gap);
                            let cy = y + (o / COLUMNS) as f32 * cell;
                            if !visible(cy, h + name_h) {
                                continue;
                            }
                            let on = opt.value == row.value;
                            let target = euclid::rect(x, cy, w, h + name_h);
                            out.push(kit.layout(
                                self,
                                &kit.block(&target, LinearRgba::TRANSPARENT, None)
                                    .item_type(item(SettingsItem::Choice(row_idx, o))),
                                target,
                            )?);
                            let color = |i: usize| {
                                opt.colors
                                    .get(i)
                                    .and_then(|c| RgbaColor::try_from(c.clone()).ok())
                                    .map(|c| c.to_linear())
                                    .unwrap_or(colors.dim)
                            };
                            let swatch: RectF = euclid::rect(x, cy, w, h);
                            let radius = kit.px(super::RADIUS);
                            if on {
                                let ring = swatch.inflate(3., 3.);
                                out.push(kit.layout(
                                    self,
                                    &rounded(kit, &ring, colors.accent, radius + 3.),
                                    ring,
                                )?);
                                let ring = swatch.inflate(2., 2.);
                                out.push(kit.layout(
                                    self,
                                    &rounded(kit, &ring, colors.bg, radius + 2.),
                                    ring,
                                )?);
                            }
                            out.push(kit.layout(
                                self,
                                &rounded(kit, &swatch, colors.edge_strong, radius),
                                swatch,
                            )?);
                            let inner = swatch.inflate(-1., -1.);
                            out.push(kit.layout(
                                self,
                                &rounded(kit, &inner, color(0), radius - 1.),
                                inner,
                            )?);
                            let dot = kit.px(8.);
                            for i in 1..opt.colors.len() {
                                let dx = x + kit.px(9.) + (i - 1) as f32 * (dot + kit.px(3.));
                                // A narrow swatch shows the dots that fit (261219)
                                if dx + dot > swatch.max_x() - kit.px(4.) {
                                    break;
                                }
                                out.push(kit.layout(
                                    self,
                                    &kit.icon(DOT, dot, color(i)),
                                    euclid::rect(
                                        dx,
                                        swatch.max_y() - kit.px(8.) - dot,
                                        dot,
                                        dot,
                                    ),
                                )?);
                            }
                            out.push(small.text(
                                self,
                                &opt.label,
                                if on { colors.text } else { colors.icon },
                                x,
                                cy + h + kit.px(3.),
                                w,
                                name_h,
                            )?);
                        }
                        y += ((row.options.len() + COLUMNS - 1) / COLUMNS) as f32 * cell;
                    }
                    "switch" => {
                        // Not beside its name (a narrow sidebar): on a line
                        // of its own under it, as a choice goes (261219)
                        if !beside {
                            control_y = y;
                        }
                        let x0 = if beside { right - control_w } else { left };
                        let on = row.options.last().map_or(false, |o| o.value == row.value);
                        let h = kit.px(20.);
                        let sy = control_y + ((control_h - h) / 2.).round();
                        if visible(sy, h) {
                            let rect = euclid::rect(x0, sy, control_w, h);
                            let track = if on { colors.accent } else { colors.selected };
                            out.push(kit.layout(
                                self,
                                &rounded(&small, &rect, track, (h / 2.).floor())
                                    .item_type(item(SettingsItem::Choice(
                                        row_idx,
                                        if on { 0 } else { row.options.len().saturating_sub(1) },
                                    ))),
                                rect,
                            )?);
                            let knob = kit.px(14.);
                            let pad = (h - knob) / 2.;
                            let x = if on { rect.max_x() - pad - knob } else { rect.min_x() + pad };
                            out.push(kit.layout(
                                self,
                                &kit.icon(DOT, knob, if on { colors.accent_text } else { colors.icon }),
                                euclid::rect(x, sy + pad, knob, knob),
                            )?);
                        }
                        if !beside {
                            y = control_y + control_h + kit.px(4.);
                        }
                    }
                    "step" => {
                        if !beside {
                            control_y = y;
                        }
                        let x0 = if beside { right - control_w } else { left };
                        if visible(control_y, control_h) {
                            let rect = euclid::rect(x0, control_y, control_w, control_h);
                            out.push(kit.layout(
                                self,
                                &rounded(kit, &rect, colors.hover, kit.px(super::RADIUS)),
                                rect,
                            )?);
                            let at = row.options.iter().position(|o| o.value == row.value);
                            let before = at.map_or(false, |a| a > 0);
                            let after = at.map_or(false, |a| a + 1 < row.options.len());
                            for (poly, more, there, x) in [
                                (MINUS, false, before, rect.min_x() + 2.),
                                (TAB_NEW, true, after, rect.max_x() - 2. - (control_h - 4.)),
                            ] {
                                let size = control_h - 4.;
                                let button_rect = euclid::rect(x, control_y + 2., size, size);
                                match there {
                                    true => out.push(kit.layout(
                                        self,
                                        &kit.on_hover().button(
                                            poly,
                                            size,
                                            kit.px(12.),
                                            colors.icon,
                                            false,
                                            SidebarItem::Settings(SettingsItem::Step(row_idx, more)),
                                        ),
                                        button_rect,
                                    )?),
                                    false => {
                                        let glyph = kit.px(12.);
                                        let pad = ((size - glyph) / 2.).floor();
                                        out.push(kit.layout(
                                            self,
                                            &kit.icon(poly, glyph, colors.edge_strong),
                                            euclid::rect(x + pad, control_y + 2. + pad, glyph, glyph),
                                        )?);
                                    }
                                }
                            }
                            let label = at.map(|a| row.options[a].label.as_str()).unwrap_or(&row.value);
                            let w = self.sidebar_measure(kit, label);
                            out.push(kit.text(
                                self,
                                label,
                                colors.text,
                                (rect.min_x() + (control_w - w) / 2.).round(),
                                control_y,
                                w + kit.px(2.),
                                control_h,
                            )?);
                        }
                        if !beside {
                            y = control_y + control_h + kit.px(4.);
                        }
                    }
                    "buttons" if !row.buttons.is_empty() => {
                        let mut x = if beside { right - control_w } else { left };
                        if !beside {
                            control_y = y + kit.px(4.);
                        }
                        for (b, btn) in row.buttons.iter().enumerate() {
                            let w = button_w(btn);
                            // A plain button wider than the panel (a busy
                            // pane with a long title) takes a line of its
                            // own and wraps, all of it to click (261219)
                            if !beside && btn.plain && w > width + 1. {
                                if x > left {
                                    control_y += control_h + kit.px(4.);
                                }
                                let pad_x = kit.px(12.);
                                let wrapped =
                                    super::ai::wrap(&kit.font, window, &btn.text, width - 2. * pad_x);
                                let lines = wrapped.lines.len().max(1);
                                let h = (lines as f32 * line_h + kit.px(8.)).max(control_h);
                                if visible(control_y, h) {
                                    let rect = euclid::rect(left, control_y, width, h);
                                    let mut hover = text_colors(colors.bright);
                                    hover.bg = colors.hover.into();
                                    super::border_follows_bg(&mut hover);
                                    out.push(kit.layout(
                                        self,
                                        &rounded(kit, &rect, LinearRgba::TRANSPARENT, kit.px(super::RADIUS))
                                            .hover_colors(Some(hover))
                                            .item_type(item(SettingsItem::Button(row_idx, b))),
                                        rect,
                                    )?);
                                    for (i, l) in wrapped.lines.iter().enumerate() {
                                        out.push(kit.text(
                                            self,
                                            &btn.text[l.start..l.end],
                                            colors.icon,
                                            left + pad_x,
                                            control_y + kit.px(4.) + i as f32 * line_h,
                                            width - 2. * pad_x,
                                            line_h,
                                        )?);
                                    }
                                }
                                // The next button starts on a line of its own
                                control_y += h - control_h;
                                x = right + 1.;
                                continue;
                            }
                            if !beside {
                                if btn.last && x < right - w {
                                    x = right - w;
                                }
                                if x + w > right + 1. && x > left {
                                    x = left;
                                    control_y += control_h + kit.px(4.);
                                }
                            }
                            if visible(control_y, control_h) {
                                let which = item(SettingsItem::Button(row_idx, b));
                                let element = if btn.plain {
                                    self.sidebar_text_button(kit, &btn.text, control_h, which)
                                } else {
                                    self.sidebar_button(
                                        kit,
                                        &btn.text,
                                        btn.primary,
                                        btn.danger,
                                        control_h,
                                        w,
                                        which,
                                    )
                                };
                                out.push(kit.layout(
                                    self,
                                    &element,
                                    kit.pill_rect(x, control_y, w, control_h),
                                )?);
                            }
                            x += w + kit.px(4.);
                        }
                        if !beside {
                            y = control_y + control_h + kit.px(4.);
                        }
                    }
                    "keys" => {
                        for opt in &row.options {
                            let h = kit.px(28.);
                            if visible(y, h) {
                                let w = self.sidebar_measure(&small, &opt.value);
                                out.push(kit.text(
                                    self,
                                    &opt.label,
                                    colors.text,
                                    left,
                                    y,
                                    width - w - kit.px(12.),
                                    h,
                                )?);
                                out.push(small.text(
                                    self,
                                    &opt.value,
                                    colors.dim,
                                    right - w,
                                    y,
                                    w + kit.px(2.),
                                    h,
                                )?);
                            }
                            y += h;
                        }
                    }
                    "info" => {
                        let wrapped = super::ai::wrap(&small.font, window, &row.text, width);
                        for l in &wrapped.lines {
                            if visible(y, small_line) {
                                out.push(small.text(
                                    self,
                                    &row.text[l.start..l.end],
                                    colors.dim,
                                    left,
                                    y,
                                    width + kit.px(2.),
                                    small_line,
                                )?);
                            }
                            y += small_line;
                        }
                        y += kit.px(6.);
                    }
                    "input" => {
                        let field = view.input_mut(row_idx).cloned().unwrap_or_default();
                        if visible(y, row_h) {
                            out.push(kit.text(
                                self,
                                &row.label,
                                colors.icon,
                                left,
                                y,
                                name_w - kit.px(8.),
                                row_h,
                            )?);
                            let focused = focus == Some(Focus::Setting(row_idx));
                            let drawn = self.draw_field(
                                kit,
                                euclid::rect(
                                    left + name_w,
                                    y + ((row_h - input_h) / 2.).round(),
                                    width - name_w,
                                    input_h,
                                ),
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
                        y += row_h;
                    }
                    "models" => {
                        // The search box
                        let field = view.input_mut(row_idx).cloned().unwrap_or_default();
                        if visible(y, input_h) {
                            let focused = focus == Some(Focus::Setting(row_idx));
                            let placeholder = if row.placeholder.is_empty() {
                                t!("Search models", "搜尋模型", "搜索模型")
                            } else {
                                row.placeholder.as_str()
                            };
                            let drawn = self.draw_field(
                                kit,
                                euclid::rect(left, y, width, input_h),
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
                                    t!("No model list yet", "還沒有模型列表", "还没有模型列表")
                                } else {
                                    t!("No model matches", "沒有匹配的模型", "没有匹配的模型")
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
                        y += box_h + kit.px(8.);
                    }
                    _ => {}
                }
            }
        }
        y += kit.px(12.);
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
                    SettingsItem::Add(idx) => {
                        if let Some(op) = self.file_sidebar.settings.row(idx).map(|r| r.add.clone()) {
                            self.file_sidebar_blur();
                            self.settings_request(&op, "", None);
                        }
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
                                self.settings_request(&op, &value, Some(tf!("Switching to {label}…", "正在換成 {label}…", "正在换成 {label}…")));
                            }
                        }
                    }
                    SettingsItem::Step(idx, more) => {
                        self.file_sidebar_blur();
                        self.settings_step_pressed(idx, more);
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
