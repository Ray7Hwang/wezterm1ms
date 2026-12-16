//! The AI view: a small chat about what is going on in the terminal.
//!
//! A question goes to a program (`file_sidebar_ai_command`, by default
//! the AI built into this one, `wezterm-gui __ai chat`) with the conversation so far and the
//! state of the active pane: its directory, its shell or program and the
//! last lines on its screen, which the `sidebar-ai-context` event of the
//! Lua config can provide. So the AI sees what came of the commands it
//! gave last time. Its commands come as cards. "Run" puts one on the
//! terminal's command line through the `sidebar-ai-fill` event and presses
//! Enter; once the command is done, what it printed goes to the AI by
//! itself, for the next step. A command with a `<placeholder>` is only
//! filled in, for the user to complete, and a dangerous one runs on a
//! second click.
//!
//! While its input box has the keyboard, keys that are no key assignment
//! go to the box, and so does the input method's text.
//!
//! The text of the conversation and of the box can be selected with the
//! mouse (a drag; a double click for a word, a triple one for a line;
//! Shift and a click to extend) and copied (261214): Ctrl+C, Ctrl+Insert,
//! Ctrl+Shift+C, Cmd+C on macOS. Select all selects the box, or the whole
//! conversation after a click on it.

use super::field::{self, FieldKey, Shortcut, TextField};
use super::icons::*;
use super::{Kit, SidebarItem};
use crate::customglyph::BlockKey;
use crate::scripting::guiwin::GuiWin;
use crate::termwindow::box_model::*;
use crate::termwindow::render::corners::*;
use crate::termwindow::{TermWindowNotif, UIItem, UIItemType};
use config::{t, tf, Dimension};
use mux::pane::{CachePolicy, Pane};
use mux_lua::MuxPane;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use termwiz::input::KeyCode;
use wezterm_font::LoadedFont;
use window::color::LinearRgba;
use window::{
    Clipboard, CursorIcon, Modifiers, MouseEvent, MouseEventKind as WMEK, MousePress, RectF,
    WindowOps,
};

/// Sizes in pixels at 96 dpi
const HEADER_HEIGHT: f32 = 40.;
const MARGIN: f32 = 12.;
const MAX_INPUT_LINES: usize = 6;
/// The conversation that goes with a question, in messages
const HISTORY: usize = 16;
/// What is asked when the follow-up button is clicked
fn follow_up() -> &'static str {
    t!(
        "I ran it. Look at the output: what's next?",
        "我執行了，看看結果，下一步怎麼做？",
        "我执行了，看看结果，下一步怎么做？",
    )
}
/// Sent by itself once a command run from a card is done
fn auto_follow_up() -> &'static str {
    t!(
        "It's done. Look at the output: what's next?",
        "執行完了，看看結果，下一步怎麼做？",
        "执行完了，看看结果，下一步怎么做？",
    )
}
/// Questions to try the AI with, shown while the conversation is empty:
/// short, harmless, with an answer to run at once on each system
fn examples() -> [&'static str; 4] {
    [
        if cfg!(windows) {
            t!("Free space on drive C?", "C 槽還剩多少空間？", "C 盘还剩多少空间？")
        } else {
            t!("How much disk space is left?", "磁碟還剩多少空間？", "磁盘还剩多少空间？")
        },
        t!("What uses the most memory?", "哪些程式最吃記憶體？", "哪些程序最占内存？"),
        t!("What is my IP address?", "我的 IP 位址是多少？", "我的 IP 地址是多少？"),
        t!("The 5 biggest files here", "這個資料夾裡最大的 5 個檔案", "这个文件夹里最大的 5 个文件"),
    ]
}

fn timed_out() -> &'static str {
    t!(
        "The command is still running after 2 minutes. Look at the output so far",
        "命令執行了 2 分鐘還沒結束，先看看目前的輸出",
        "命令执行了 2 分钟还没结束，先看看目前的输出",
    )
}
/// How often a running command is looked at
const RUN_POLL: Duration = Duration::from_millis(500);
/// How long the screen must stay the same before a command counts as
/// done: once the prompt is back, or, when there is no prompt to look for
/// (a program such as Claude Code or ssh was in front), at all
const RUN_QUIET_PROMPT: Duration = Duration::from_millis(600);
const RUN_QUIET_OTHER: Duration = Duration::from_secs(3);
/// After this, the AI looks at the output so far
const RUN_TIMEOUT: Duration = Duration::from_secs(120);
/// Clicks on a card's buttons closer together than this are a double
/// click: the second one does nothing
const CARD_CLICK_GAP: Duration = Duration::from_millis(500);
/// The AI program is stopped after this
const AI_TIMEOUT: Duration = Duration::from_secs(180);
const SHELLS: &[&str] = &[
    "bash", "sh", "zsh", "fish", "nu", "pwsh", "powershell", "cmd",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiItem {
    /// The empty part of the panel
    Background,
    NewChat,
    Input,
    /// Sends the question, or stops waiting for the answer
    Send,
    /// Asks the AI to look at what the filled in command did
    FollowUp,
    /// Fills a command of a message in on the terminal's command line,
    /// for one with a placeholder to fill
    Fill(usize, usize),
    /// Runs a command of a message in the terminal
    Run(usize, usize),
    Copy(usize, usize),
    /// Opens the settings view: the AI has no API key yet (261204)
    OpenSettings,
    /// One of the questions shown in an empty conversation, to try the AI
    /// with a click (261217)
    Example(usize),
}

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
struct Command {
    cmd: String,
    #[serde(default)]
    desc: String,
    #[serde(default)]
    danger: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Role {
    User,
    Assistant,
    Error,
}

#[derive(Debug, Clone, Hash)]
struct Message {
    role: Role,
    text: String,
    commands: Vec<Command>,
}

struct Pending {
    id: u64,
    started: Instant,
    /// Set to stop the AI program: Stop, a new conversation
    cancel: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Ids of questions and runs, one series for the whole process: they name
/// the request files of all windows, and an answer that comes back after
/// a new conversation must not pass for the answer to its first question
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// A command run from a card, until it is done
struct Running {
    id: u64,
    pane_id: mux::pane::PaneId,
    cmd: String,
    started: Instant,
    /// A shell was in front when it started
    shell: bool,
    /// The prompt, the cursor line left of the cursor before the command
    /// went in, and the row it was on. The command is done when a line
    /// like it holds the cursor again on another row; the program in front
    /// can't tell that on Windows, where a shell's children don't show.
    prompt: String,
    row: wezterm_term::StableRowIndex,
    /// The screen when last looked at, and since when it is so
    screen: u64,
    changed: Instant,
}

#[derive(serde::Deserialize)]
struct Answer {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    reply: String,
    #[serde(default)]
    commands: Vec<Command>,
    #[serde(default)]
    error: Option<String>,
    /// "setup" when the AI isn't set up yet
    #[serde(default)]
    code: Option<String>,
}

/// A place in the text of the conversation: a message, its text (part 0)
/// or the command of its card `part - 1`, and a byte offset into that.
/// The order is the order on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
struct ChatPos {
    msg: usize,
    part: usize,
    offset: usize,
}

/// What a drag with the left button selects
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Input,
    Chat,
}

/// A line of text as last drawn, for the mouse: where it is, the byte
/// range of the text it shows (of the box's text, or of the part of a
/// message), and where its clusters start, from `left`
#[derive(Debug, Clone)]
struct HitLine {
    top: f32,
    bottom: f32,
    left: f32,
    start: usize,
    end: usize,
    stops: Vec<(usize, f32)>,
    /// (message, part) for a line of the conversation
    part: (usize, usize),
}

impl HitLine {
    /// The offset nearest to `x`
    fn offset_at(&self, x: f32) -> usize {
        let x = x - self.left;
        for pair in self.stops.windows(2) {
            let ((offset, sx), (_, ex)) = (pair[0], pair[1]);
            if x < (sx + ex) / 2. {
                return offset;
            }
        }
        self.end
    }
}

/// The line at `y`, or the nearest one, and the offset at `x` in it: above
/// the first line is its start, below the last one its end
fn hit(lines: &[HitLine], x: f32, y: f32) -> Option<(&HitLine, usize)> {
    let first = lines.first()?;
    let last = lines.last()?;
    if y < first.top {
        return Some((first, first.start));
    }
    if y >= last.bottom {
        return Some((last, last.end));
    }
    let line = lines
        .iter()
        .min_by(|a, b| {
            let d = |l: &HitLine| {
                if y < l.top {
                    l.top - y
                } else if y >= l.bottom {
                    y - l.bottom
                } else {
                    0.
                }
            };
            d(a).partial_cmp(&d(b)).unwrap_or(std::cmp::Ordering::Equal)
        })?;
    Some((line, line.offset_at(x)))
}

pub(super) struct AiView {
    messages: Vec<Message>,
    input: TextField,
    /// The input box has the keyboard
    pub focused: bool,
    /// The selection in the conversation: where it started, where it is
    chat_sel: Option<(ChatPos, ChatPos)>,
    /// The last click was on the conversation: select all selects it
    chat_active: bool,
    drag: Option<Drag>,
    /// From the last layout, for the mouse: the lines of the conversation
    /// and of the box, and where the conversation is
    chat_lines: Vec<HitLine>,
    input_lines: Vec<HitLine>,
    list_rect: Option<RectF>,
    pending: Option<Pending>,
    /// When a card's button last ran or filled in a command: a second
    /// click of a double click does nothing, and doesn't confirm a
    /// dangerous one either
    last_card_click: Option<Instant>,
    /// The first row shown; None follows the end of the conversation
    scroll: Option<usize>,
    /// From the last layout: the first row shown, and the last first row
    /// that still fills the panel
    first: usize,
    max_first: usize,
    /// A command was filled in since the last question
    follow_up: bool,
    /// The last answer said there is no API key: a button to the settings
    needs_setup: bool,
    /// The commands filled in since the last question, to tell the AI
    filled: Vec<String>,
    /// The commands run since the last question, to tell the AI
    ran: Vec<String>,
    /// A command running in the terminal
    running: Option<Running>,
    /// The dangerous command whose run button was clicked once
    armed: Option<(usize, usize)>,
    /// Where the caret was drawn, for the input method's windows
    pub caret_rect: Option<RectF>,
    /// Escape gave the keyboard back: its key up isn't the terminal's
    eat_key_up: bool,
}

impl AiView {
    pub fn new() -> Self {
        Self {
            messages: vec![],
            input: TextField::default().multiline(),
            focused: false,
            chat_sel: None,
            chat_active: false,
            drag: None,
            chat_lines: vec![],
            input_lines: vec![],
            list_rect: None,
            pending: None,
            last_card_click: None,
            scroll: None,
            first: 0,
            max_first: 0,
            follow_up: false,
            needs_setup: false,
            filled: vec![],
            ran: vec![],
            running: None,
            armed: None,
            caret_rect: None,
            eat_key_up: false,
        }
    }

    pub fn hash_state<H: Hasher>(&self, hasher: &mut H) {
        self.messages.hash(hasher);
        // The text, the caret, the selection, what the input method composes
        self.input.hash(hasher);
        self.focused.hash(hasher);
        self.chat_sel.hash(hasher);
        self.scroll.hash(hasher);
        self.follow_up.hash(hasher);
        self.needs_setup.hash(hasher);
        self.armed.hash(hasher);
        // While a command runs, its seconds count
        self.running
            .as_ref()
            .map(|r| (r.id, r.started.elapsed().as_secs()))
            .hash(hasher);
        // While waiting, the dots move
        self.pending
            .as_ref()
            .map(|p| p.started.elapsed().as_millis() / 400)
            .hash(hasher);
    }

    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Waiting for the AI, or for a command to be done
    fn busy(&self) -> bool {
        self.pending.is_some() || self.running.is_some()
    }

    pub fn set_composing(&mut self, composing: Option<String>) {
        self.input.set_composing(composing);
    }

    /// Typed, pasted or composed text, in place of the box's selection
    fn insert(&mut self, text: &str) {
        self.input.insert(&text.replace('\t', "  "));
        self.chat_active = false;
    }

    /// The text of a message (part 0) or of the command of its card
    /// `part - 1`
    fn part_text(&self, msg: usize, part: usize) -> Option<&str> {
        let message = self.messages.get(msg)?;
        if part == 0 {
            Some(&message.text)
        } else {
            message.commands.get(part - 1).map(|c| c.cmd.as_str())
        }
    }

    /// The parts of the conversation in order, as (message, part)
    fn parts(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.messages
            .iter()
            .enumerate()
            .flat_map(|(m, message)| (0..=message.commands.len()).map(move |p| (m, p)))
    }

    /// The selected text of the conversation: a line break between the
    /// text and the commands of a message, an empty line between messages
    fn chat_selected_text(&self) -> Option<String> {
        let (a, b) = self.chat_sel?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        if start == end {
            return None;
        }
        let mut out = String::new();
        let mut last_msg = None;
        for (m, p) in self.parts() {
            if (m, p) < (start.msg, start.part) || (m, p) > (end.msg, end.part) {
                continue;
            }
            let text = self.part_text(m, p).unwrap_or("");
            let from = if (m, p) == (start.msg, start.part) {
                start.offset.min(text.len())
            } else {
                0
            };
            let to = if (m, p) == (end.msg, end.part) {
                end.offset.min(text.len())
            } else {
                text.len()
            };
            let piece = match text.get(from..to) {
                Some(piece) if !piece.is_empty() => piece,
                _ => continue,
            };
            match last_msg {
                Some(last) if last == m => out.push('\n'),
                Some(_) => out.push_str("\n\n"),
                None => {}
            }
            out.push_str(piece);
            last_msg = Some(m);
        }
        (!out.is_empty()).then_some(out)
    }

    /// The selected byte range of a part of a message, the end past its
    /// text when the selection goes on after it
    fn chat_range(&self, msg: usize, part: usize) -> Option<(usize, usize)> {
        let (a, b) = self.chat_sel?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        if start == end || (msg, part) < (start.msg, start.part) || (msg, part) > (end.msg, end.part)
        {
            return None;
        }
        let from = if (msg, part) == (start.msg, start.part) {
            start.offset
        } else {
            0
        };
        let to = if (msg, part) == (end.msg, end.part) {
            end.offset
        } else {
            usize::MAX
        };
        Some((from, to))
    }

    fn chat_select_all(&mut self) {
        let end = self.parts().last().map(|(m, p)| ChatPos {
            msg: m,
            part: p,
            offset: self.part_text(m, p).map_or(0, str::len),
        });
        self.chat_sel = end.map(|end| (ChatPos::default(), end));
        self.input.anchor = None;
    }

    /// The place in the conversation at a point, from the last layout: the
    /// nearest line's
    fn chat_pos_at(&self, x: f32, y: f32) -> Option<ChatPos> {
        let (line, offset) = hit(&self.chat_lines, x, y)?;
        Some(ChatPos {
            msg: line.part.0,
            part: line.part.1,
            offset,
        })
    }

    /// Whether a point is on a line of text of the conversation, for the
    /// text cursor
    fn over_chat_text(&self, x: f32, y: f32) -> bool {
        self.chat_lines.iter().any(|l| {
            let width = l.stops.last().map_or(0., |s| s.1);
            y >= l.top && y < l.bottom && x >= l.left - 4. && x <= l.left + width + 4.
        })
    }

    /// What copy copies: the selection of the box, else the conversation's
    pub fn selected_text(&self) -> Option<String> {
        self.input
            .selected_text()
            .or_else(|| self.chat_selected_text())
    }

    fn history(&self) -> Vec<serde_json::Value> {
        let start = self.messages.len().saturating_sub(HISTORY);
        self.messages[start..]
            .iter()
            .filter_map(|m| match m.role {
                Role::User => Some(serde_json::json!({"role": "user", "content": m.text})),
                Role::Assistant => Some(serde_json::json!({
                    "role": "assistant",
                    "reply": m.text,
                    "commands": m.commands,
                })),
                Role::Error => None,
            })
            .collect()
    }
}

/// Text broken into lines that fit a width: the byte range of each line
/// and where each of its clusters starts, in pixels from its left
pub(super) struct Wrapped {
    pub lines: Vec<WrappedLine>,
}

pub(super) struct WrappedLine {
    pub start: usize,
    pub end: usize,
    /// (byte offset, x) at the start of each cluster, and the end
    pub stops: Vec<(usize, f32)>,
}

impl WrappedLine {
    pub fn width(&self) -> f32 {
        self.stops.last().map(|s| s.1).unwrap_or(0.)
    }

    pub fn x_of(&self, offset: usize) -> f32 {
        let mut x = 0.;
        for &(o, sx) in &self.stops {
            if o > offset {
                break;
            }
            x = sx;
        }
        x
    }
}

/// Where a line may be broken before a char: after a space, and on
/// either side of a wide (CJK) char, but not before a closing mark such
/// as 。 or after an opening one such as “, which must stay with the char
/// next to them
fn may_break(prev: char, next: char) -> bool {
    const NO_LINE_START: &str = "。，、；：！？）》」』】〉〕”’…·%,.;:!?)]}>";
    const NO_LINE_END: &str = "（《「『【〈〔“‘([{<";
    if NO_LINE_START.contains(next) || NO_LINE_END.contains(prev) {
        return false;
    }
    prev == ' ' || !prev.is_ascii() || !next.is_ascii()
}

pub(super) fn wrap(
    font: &Rc<LoadedFont>,
    window: &::window::Window,
    text: &str,
    max_width: f32,
) -> Wrapped {
    let mut lines = vec![];
    let mut para_start = 0;
    for para in text.split('\n') {
        wrap_paragraph(font, window, para, para_start, max_width, &mut lines);
        para_start += para.len() + 1;
    }
    Wrapped { lines }
}

/// How wide a single line of text is in the font
pub(super) fn measure(font: &Rc<LoadedFont>, window: &::window::Window, text: &str) -> f32 {
    wrap(font, window, text, f32::MAX)
        .lines
        .first()
        .map(|l| l.x_of(text.len()))
        .unwrap_or(0.)
}

fn wrap_paragraph(
    font: &Rc<LoadedFont>,
    window: &::window::Window,
    para: &str,
    base: usize,
    max_width: f32,
    lines: &mut Vec<WrappedLine>,
) {
    if para.is_empty() {
        lines.push(WrappedLine {
            start: base,
            end: base,
            stops: vec![(base, 0.)],
        });
        return;
    }
    // The advance of each cluster
    let mut clusters: Vec<(usize, f32)> = vec![];
    let window = window.clone();
    match font.shape(
        para,
        move || window.notify(TermWindowNotif::InvalidateShapeCache),
        BlockKey::filter_out_synthetic,
        None,
        wezterm_bidi::Direction::LeftToRight,
        None,
        None,
    ) {
        Ok(infos) => {
            for info in infos {
                let cluster = info.cluster as usize;
                let advance = info.x_advance.get() as f32;
                match clusters.last_mut() {
                    Some(last) if last.0 == cluster => last.1 += advance,
                    _ => clusters.push((cluster, advance)),
                }
            }
            clusters.sort_by_key(|c| c.0);
        }
        Err(err) => {
            log::warn!("shaping for the sidebar: {err:#}");
        }
    }
    if clusters.is_empty() {
        // Make do with a rough width per char
        let width = font.metrics().cell_width.get() as f32;
        for (i, c) in para.char_indices() {
            clusters.push((i, if c.is_ascii() { width } else { width * 2. }));
        }
    }

    let char_at = |offset: usize| para[offset..].chars().next().unwrap_or(' ');
    let char_before = |offset: usize| para[..offset].chars().next_back().unwrap_or(' ');

    let mut start_idx = 0;
    while start_idx < clusters.len() {
        let mut x = 0.;
        let mut idx = start_idx;
        // The last index where the line may be broken, and its x
        let mut last_break: Option<usize> = None;
        while idx < clusters.len() {
            let (offset, advance) = clusters[idx];
            if idx > start_idx && may_break(char_before(offset), char_at(offset)) {
                last_break = Some(idx);
            }
            if idx > start_idx && x + advance > max_width && char_at(offset) != ' ' {
                break;
            }
            x += advance;
            idx += 1;
        }
        let end_idx = if idx < clusters.len() {
            last_break.filter(|&b| b > start_idx).unwrap_or(idx)
        } else {
            idx
        };
        let start = clusters[start_idx].0;
        let end = clusters.get(end_idx).map(|c| c.0).unwrap_or(para.len());
        let mut stops = vec![];
        let mut sx = 0.;
        for &(offset, advance) in &clusters[start_idx..end_idx] {
            stops.push((base + offset, sx));
            sx += advance;
        }
        stops.push((base + end, sx));
        lines.push(WrappedLine {
            start: base + start,
            end: base + end,
            stops,
        });
        start_idx = end_idx;
        // A space where the line was broken goes away
        while start_idx < clusters.len() && char_at(clusters[start_idx].0) == ' ' {
            start_idx += 1;
        }
    }
}

/// Where a row's line of text comes from, to select it: the message, the
/// part of it (`ChatPos`), and the line as wrapped (offsets into the part)
struct LineAt {
    msg: usize,
    part: usize,
    line: WrappedLine,
}

/// A row of the conversation. Rows are shown whole or not at all, as
/// the box model doesn't clip, and the panel scrolls by rows.
enum Row {
    Space(f32),
    /// A line of the user's message, right aligned on a bubble as wide
    /// as the message
    User {
        text: String,
        width: f32,
        bubble: f32,
        top: bool,
        bottom: bool,
        at: LineAt,
    },
    /// A line of an answer or of an error
    Text {
        text: String,
        color: LinearRgba,
        at: LineAt,
    },
    CardTop,
    CardDesc { text: String, danger: bool },
    CardCode { text: String, at: LineAt },
    CardActions { msg: usize, cmd: usize },
    Thinking,
    /// A command runs in the terminal
    Running,
}

impl crate::TermWindow {
    pub(super) fn build_ai_view(
        &mut self,
        kit: &Kit,
        code_kit: &Kit,
        area: RectF,
    ) -> anyhow::Result<Vec<ComputedElement>> {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return Ok(vec![]),
        };
        let colors = &kit.colors;
        let cell_height = kit.cell_height();
        let line = (cell_height + kit.px(5.)).round();
        let code_line = (code_kit.cell_height() + kit.px(4.)).round();
        let margin = kit.px(MARGIN);
        let header_height = kit.px(HEADER_HEIGHT).max(cell_height + kit.px(12.));
        let text_color = |color: LinearRgba| ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::TRANSPARENT.into(),
            text: color.into(),
        };
        let mut out = vec![];

        out.push(kit.layout(
            self,
            &kit.block(&area, LinearRgba::TRANSPARENT, None)
                .item_type(item(AiItem::Background)),
            area,
        )?);

        // ---- The header
        let small = kit.small();
        let title_left = area.min_x() + kit.px(16.);
        let title = tf!("Sees the terminal in {}", "能看到 {} 的終端內容", "能看到 {} 的终端内容", self.file_sidebar.context.place());
        out.push(small.text(
            self,
            &title,
            colors.dim,
            title_left,
            area.min_y(),
            area.max_x() - margin - kit.px(26.) - kit.px(8.) - title_left,
            header_height,
        )?);
        let button = kit.px(26.);
        out.push(kit.layout(
            self,
            &kit.button(
                NEW_CHAT,
                button,
                kit.px(16.),
                colors.icon,
                false,
                SidebarItem::Ai(AiItem::NewChat),
            ),
            euclid::rect(
                area.max_x() - margin - button,
                area.min_y() + ((header_height - button) / 2.).round(),
                button,
                button,
            ),
        )?);

        // ---- The input box, at the bottom
        let ai = &self.file_sidebar.ai;
        let box_width = area.width() - 2. * margin;
        // A card: the text, and under it a line with the hint and the
        // button
        let pad_x = kit.px(12.);
        let pad_y = kit.px(9.);
        let send = kit.px(26.);
        let text_width = (box_width - 2. * pad_x).max(kit.px(40.));
        let (shown, caret) = ai.input.shown();
        let input_selection = ai.input.shown_selection();
        let composing = ai.input.composing.is_some();
        let wrapped = wrap(&kit.font, &window, &shown, text_width);
        let caret_line = wrapped
            .lines
            .iter()
            .rposition(|l| l.start <= caret)
            .unwrap_or(0);
        let visible = wrapped.lines.len().clamp(1, MAX_INPUT_LINES);
        let first_line = (caret_line + 1).saturating_sub(visible);
        let text_height = visible.max(2) as f32 * line;
        let box_height = pad_y + text_height + send + kit.px(8.);
        let box_rect = euclid::rect(
            area.min_x() + margin,
            area.max_y() - margin - box_height,
            box_width,
            box_height,
        );
        let input_bg = colors.hover;
        let border = if self.file_sidebar_ai_focused() {
            colors.accent
        } else {
            input_bg
        };
        // Rounded corners are filled with the border color, so the outline
        // is a rounded box in its color with the box inside it
        let rounded_box = |rect: &RectF, color: LinearRgba, radius: f32| {
            let mut c = ElementColors {
                border: BorderColor::default(),
                bg: color.into(),
                text: colors.text.into(),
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
        };
        out.push(kit.layout(self, &rounded_box(&box_rect, border, kit.px(10.)), box_rect)?);
        let inner = box_rect.inflate(-1., -1.);
        out.push(kit.layout(
            self,
            &rounded_box(&inner, input_bg, kit.px(9.)).item_type(item(AiItem::Input)),
            inner,
        )?);

        let text_left = box_rect.min_x() + pad_x;
        let text_top = box_rect.min_y() + pad_y;
        let mut caret_rect = None;
        let mut input_lines = vec![];
        if shown.is_empty() {
            let mut placeholder =
                Element::new(&kit.font, ElementContent::Text(t!("Ask AI", "問 AI", "问 AI").to_string()))
                    .max_width(Some(Dimension::Pixels(text_width)))
                    .colors(text_color(colors.dim));
            placeholder.ellipsis = true;
            out.push(kit.layout(
                self,
                &placeholder,
                euclid::rect(
                    text_left,
                    text_top + ((line - cell_height) / 2.).floor(),
                    text_width + kit.px(4.),
                    line,
                ),
            )?);
        }
        for (i, l) in wrapped
            .lines
            .iter()
            .enumerate()
            .skip(first_line)
            .take(visible)
        {
            let y = text_top + (i - first_line) as f32 * line;
            if let Some(rect) =
                field::selection_rect(kit, &shown, l, input_selection, text_left, y, line)
            {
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
            // Offsets of the text shown are those of the box's text only
            // while nothing is being composed
            if !composing {
                input_lines.push(HitLine {
                    top: y,
                    bottom: y + line,
                    left: text_left,
                    start: l.start,
                    end: l.end,
                    stops: l.stops.clone(),
                    part: (0, 0),
                });
            }
            if i == caret_line {
                let x = text_left + l.x_of(caret);
                caret_rect = Some(euclid::rect(x, y + kit.px(3.), kit.px(1.5).max(1.), line - kit.px(6.)));
            }
        }
        if let (true, Some(rect)) = (self.file_sidebar_ai_focused(), caret_rect) {
            out.push(kit.layout(self, &kit.block(&rect, colors.bright, None), rect)?);
        }
        // ---- The line under the text: filled in while there is something
        // to send, or to stop
        let send_rect = euclid::rect(
            box_rect.max_x() - kit.px(8.) - send,
            box_rect.max_y() - kit.px(8.) - send,
            send,
            send,
        );
        out.push(small.text(
            self,
            t!("Shift+Enter for a new line", "Shift+Enter 換行", "Shift+Enter 换行"),
            colors.dim,
            text_left,
            send_rect.min_y(),
            send_rect.min_x() - kit.px(8.) - text_left,
            send,
        )?);
        let lit = ai.busy() || !ai.input.text.trim().is_empty();
        let (send_bg, send_fg) = if lit {
            (colors.accent, colors.accent_text)
        } else {
            (colors.selected, colors.dim)
        };
        out.push(kit.layout(
            self,
            &rounded_box(&send_rect, send_bg, kit.px(super::RADIUS))
                .item_type(item(AiItem::Send)),
            send_rect,
        )?);
        let glyph = kit.px(14.);
        out.push(kit.layout(
            self,
            &kit.icon(if ai.busy() { STOP } else { SEND }, glyph, send_fg),
            euclid::rect(
                send_rect.min_x() + ((send - glyph) / 2.).round(),
                send_rect.min_y() + ((send - glyph) / 2.).round(),
                glyph,
                glyph,
            ),
        )?);
        let mut list_bottom = box_rect.min_y() - kit.px(8.);

        // ---- The follow-up button, above the input box
        if ai.follow_up && !ai.busy() {
            let chip_height = line + kit.px(4.);
            let chip = self.ai_text_button(
                kit,
                REFRESH,
                t!("Check the output", "看看執行結果", "看看执行结果"),
                colors.accent,
                chip_height,
                AiItem::FollowUp,
            );
            let rect = euclid::rect(
                area.min_x() + margin,
                list_bottom - chip_height,
                box_width,
                chip_height,
            );
            out.push(kit.layout(self, &chip, rect)?);
            list_bottom = rect.min_y() - kit.px(6.);
        }
        // ---- No API key yet: the way to the settings
        if ai.needs_setup && !ai.busy() {
            let chip_height = line + kit.px(4.);
            let chip = self.ai_text_button(
                kit,
                SETTINGS,
                t!("Open AI settings", "開啟 AI 設定", "打开 AI 设置"),
                colors.accent,
                chip_height,
                AiItem::OpenSettings,
            );
            let rect = euclid::rect(
                area.min_x() + margin,
                list_bottom - chip_height,
                box_width,
                chip_height,
            );
            out.push(kit.layout(self, &chip, rect)?);
            list_bottom = rect.min_y() - kit.px(6.);
        }

        // ---- The conversation
        let list_top = area.min_y() + header_height;
        let list_height = (list_bottom - list_top).max(0.);
        let card_width = box_width;
        let card_pad = kit.px(12.);
        let rows = self.ai_rows(
            kit,
            code_kit,
            &window,
            area.width() - 2. * margin,
            card_width - 2. * card_pad,
        );
        let height_of = |row: &Row| match row {
            Row::Space(h) => *h,
            Row::User { top, bottom, .. } => {
                line + if *top { kit.px(6.) } else { 0. } + if *bottom { kit.px(6.) } else { 0. }
            }
            Row::Text { .. } | Row::CardDesc { .. } | Row::Thinking | Row::Running => line,
            Row::CardTop => kit.px(8.),
            Row::CardCode { .. } => code_line,
            Row::CardActions { .. } => kit.px(28.) + kit.px(6.) + kit.px(10.),
        };
        // The last first row that still fills the panel
        let mut max_first = rows.len();
        let mut total = 0.;
        while max_first > 0 {
            let h = height_of(&rows[max_first - 1]);
            if total + h > list_height {
                break;
            }
            total += h;
            max_first -= 1;
        }
        let ai = &mut self.file_sidebar.ai;
        let first = match ai.scroll {
            Some(first) if first < max_first => first,
            _ => {
                ai.scroll = None;
                max_first
            }
        };
        ai.first = first;
        ai.max_first = max_first;
        ai.caret_rect = caret_rect;
        ai.input_lines = input_lines;
        ai.list_rect = Some(euclid::rect(
            area.min_x(),
            list_top,
            area.width(),
            list_height,
        ));
        let mut chat_lines = vec![];

        if rows.is_empty() {
            out.push(kit.text(
                self,
                t!("Ask how to do something in the terminal", "問問怎麼做，給出的命令可以直接執行", "问问怎么做，给出的命令可以直接执行"),
                colors.dim,
                title_left,
                list_top + kit.px(4.),
                area.max_x() - margin - title_left,
                line,
            )?);
            // Questions to try it with a click; as many as there is room for
            let chip_height = line + kit.px(4.);
            let mut y = list_top + kit.px(4.) + line + kit.px(8.);
            for (i, question) in examples().iter().enumerate() {
                if y + chip_height > list_top + list_height {
                    break;
                }
                let chip = self.ai_text_button(
                    kit,
                    SEND,
                    question,
                    colors.text,
                    chip_height,
                    AiItem::Example(i),
                );
                let rect = euclid::rect(area.min_x() + margin, y, box_width, chip_height);
                out.push(kit.layout(self, &chip, rect)?);
                y += chip_height + kit.px(4.);
            }
        }

        let left = area.min_x() + margin;
        let card_bg = colors.hover;
        let bubble_bg = colors.hover;
        // The first and the last row of a command's card, with its corners.
        // A block is never lower than a line of text: the first one ends
        // under the row after it, and the last is the row of buttons, as
        // one of its own would reach out of the card
        let card_end = |rect: &RectF, top: bool| {
            let mut c = ElementColors {
                border: BorderColor::default(),
                bg: card_bg.into(),
                text: colors.text.into(),
            };
            super::border_follows_bg(&mut c);
            let mut block = kit
                .block(rect, card_bg, None)
                .border(BoxDimension::new(Dimension::Pixels(1.)))
                .min_width(Some(Dimension::Pixels(rect.width() - 2.)))
                .min_height(Some(Dimension::Pixels((rect.height() - 2.).max(0.))))
                .colors(c);
            block.border_corners = corners(kit, top, !top);
            block
        };
        let mut y = list_top;
        for row in rows.iter().skip(first) {
            let h = height_of(row);
            if y + h > list_top + list_height + 0.5 {
                break;
            }
            let rect = euclid::rect(left, y, card_width, h);
            // A line of text to select: where it is drawn, and the
            // selection behind it, over the row's background
            let mut text_line = |at: &LineAt, x: f32, top: f32, height: f32| {
                chat_lines.push(HitLine {
                    top,
                    bottom: top + height,
                    left: x,
                    start: at.line.start,
                    end: at.line.end,
                    stops: at.line.stops.clone(),
                    part: (at.msg, at.part),
                });
                let ai = &self.file_sidebar.ai;
                let text = ai.part_text(at.msg, at.part).unwrap_or("");
                field::selection_rect(
                    kit,
                    text,
                    &at.line,
                    ai.chat_range(at.msg, at.part),
                    x,
                    top,
                    height,
                )
            };
            match row {
                Row::Space(_) => {}
                Row::User {
                    text,
                    width,
                    bubble,
                    top,
                    bottom,
                    at,
                } => {
                    let bubble_rect =
                        euclid::rect(rect.max_x() - bubble, y, *bubble, h);
                    let mut block = kit.block(&bubble_rect, bubble_bg, None);
                    block.border_corners = corners(kit, *top, *bottom);
                    if block.border_corners.is_some() {
                        let mut c = ElementColors {
                            border: BorderColor::default(),
                            bg: bubble_bg.into(),
                            text: colors.text.into(),
                        };
                        super::border_follows_bg(&mut c);
                        block = block
                            .border(BoxDimension::new(Dimension::Pixels(1.)))
                            .min_width(Some(Dimension::Pixels(bubble - 2.)))
                            .min_height(Some(Dimension::Pixels(h - 2.)))
                            .colors(c);
                    }
                    out.push(kit.layout(self, &block, bubble_rect)?);
                    let ty = y + if *top { kit.px(6.) } else { 0. };
                    let tx = rect.max_x() - bubble + kit.px(12.);
                    if let Some(sel) = text_line(at, tx, ty, line) {
                        out.push(kit.layout(self, &kit.block(&sel, colors.selection, None), sel)?);
                    }
                    out.push(kit.layout(
                        self,
                        &Element::new(&kit.font, ElementContent::Text(text.clone()))
                            .colors(text_color(colors.bright)),
                        euclid::rect(
                            tx,
                            ty + ((line - cell_height) / 2.).floor(),
                            width + kit.px(8.),
                            line,
                        ),
                    )?);
                }
                Row::Text { text, color, at } => {
                    if let Some(sel) = text_line(at, left + kit.px(4.), y, line) {
                        out.push(kit.layout(self, &kit.block(&sel, colors.selection, None), sel)?);
                    }
                    out.push(kit.layout(
                        self,
                        &Element::new(&kit.font, ElementContent::Text(text.clone()))
                            .colors(text_color(*color)),
                        euclid::rect(
                            left + kit.px(4.),
                            y + ((line - cell_height) / 2.).floor(),
                            card_width + kit.px(8.),
                            line,
                        ),
                    )?);
                }
                Row::CardTop => {
                    out.push(kit.layout(self, &card_end(&rect, true), rect)?);
                }
                Row::CardDesc { text, danger } => {
                    out.push(kit.layout(self, &kit.block(&rect, card_bg, None), rect)?);
                    let mut x = left + card_pad;
                    if *danger {
                        let icon = kit.px(14.);
                        out.push(kit.layout(
                            self,
                            &kit.icon(WARNING, icon, colors.danger),
                            euclid::rect(x, y + ((h - icon) / 2.).floor(), icon, icon),
                        )?);
                        x += icon + kit.px(5.);
                    }
                    out.push(small.text(
                        self,
                        text,
                        if *danger { colors.danger } else { colors.icon },
                        x,
                        y,
                        rect.max_x() - card_pad - x,
                        h,
                    )?);
                }
                Row::CardCode { text, at } => {
                    out.push(kit.layout(self, &kit.block(&rect, card_bg, None), rect)?);
                    if let Some(sel) = text_line(at, left + card_pad, y, code_line) {
                        out.push(kit.layout(self, &kit.block(&sel, colors.selection, None), sel)?);
                    }
                    out.push(code_kit.layout(
                        self,
                        &Element::new(&code_kit.font, ElementContent::Text(text.clone()))
                            .colors(text_color(colors.bright)),
                        euclid::rect(
                            left + card_pad,
                            y + ((code_line - code_kit.cell_height()) / 2.).floor(),
                            card_width - card_pad + kit.px(8.),
                            code_line,
                        ),
                    )?);
                }
                Row::CardActions { msg, cmd } => {
                    out.push(kit.layout(self, &card_end(&rect, false), rect)?);
                    let button_height = kit.px(28.);
                    let by = y + h - kit.px(10.) - button_height;
                    // Run, or fill in a command with a placeholder; a
                    // dangerous one asks for a second click
                    let (needs_input, danger) = self
                        .ai_command(*msg, *cmd)
                        .map(|c| (has_placeholder(&c.cmd), c.danger))
                        .unwrap_or((false, false));
                    let armed = self.file_sidebar.ai.armed == Some((*msg, *cmd));
                    let (label, which) = if needs_input {
                        (t!("Insert", "填入終端", "填入终端"), AiItem::Fill(*msg, *cmd))
                    } else if danger && armed {
                        (t!("Click again to run", "再點一次執行", "再点一次执行"), AiItem::Run(*msg, *cmd))
                    } else {
                        (t!("Run", "執行", "执行"), AiItem::Run(*msg, *cmd))
                    };
                    let w = self.sidebar_measure(kit, label) + kit.px(24.) + 2.;
                    let main = self.sidebar_button(
                        kit,
                        label,
                        needs_input || !danger,
                        danger,
                        button_height,
                        w,
                        item(which),
                    );
                    let bx = left + card_pad;
                    out.push(kit.layout(self, &main, kit.pill_rect(bx, by, w, button_height))?);
                    let copy_label = t!("Copy", "複製", "复制");
                    let copy_w = self.sidebar_measure(kit, copy_label) + kit.px(24.) + 2.;
                    let copy = self.sidebar_text_button(
                        &kit.on_hover(),
                        copy_label,
                        button_height,
                        item(AiItem::Copy(*msg, *cmd)),
                    );
                    out.push(kit.layout(
                        self,
                        &copy,
                        kit.pill_rect(bx + w + kit.px(4.), by, copy_w, button_height),
                    )?);
                }
                Row::Running => {
                    let ai = &self.file_sidebar.ai;
                    let (cmd, secs) = ai
                        .running
                        .as_ref()
                        .map(|r| (r.cmd.clone(), r.started.elapsed().as_secs()))
                        .unwrap_or_default();
                    let icon = kit.px(14.);
                    out.push(kit.layout(
                        self,
                        &kit.icon(RUN, icon, colors.accent),
                        euclid::rect(left + kit.px(2.), y + ((h - icon) / 2.).floor(), icon, icon),
                    )?);
                    let text_left = left + kit.px(2.) + icon + kit.px(6.);
                    let text_width = (left + card_width - text_left).max(0.);
                    let mut text = Element::new(
                        &kit.font,
                        ElementContent::Text(tf!("{secs} s  Running {cmd}", "{secs} 秒  正在執行 {cmd}", "{secs} 秒  正在执行 {cmd}")),
                    )
                    .max_width(Some(Dimension::Pixels(text_width)))
                    .colors(text_color(colors.dim));
                    text.ellipsis = true;
                    out.push(kit.layout(
                        self,
                        &text,
                        euclid::rect(
                            text_left,
                            y + ((line - cell_height) / 2.).floor(),
                            text_width + kit.px(4.),
                            line,
                        ),
                    )?);
                }
                Row::Thinking => {
                    let ai = &self.file_sidebar.ai;
                    let elapsed = ai
                        .pending
                        .as_ref()
                        .map(|p| p.started.elapsed())
                        .unwrap_or_default();
                    let dots = 1 + (elapsed.as_millis() / 400 % 3) as usize;
                    let text = format!(
                        "{}{}{}",
                        t!("Thinking", "思考中", "思考中"),
                        "·".repeat(dots),
                        if elapsed.as_secs() >= 2 {
                            tf!("  {} s", "  {} 秒", "  {} 秒", elapsed.as_secs())
                        } else {
                            String::new()
                        }
                    );
                    let icon = kit.px(14.);
                    out.push(kit.layout(
                        self,
                        &kit.icon(AI_VIEW, icon, colors.accent),
                        euclid::rect(left + kit.px(2.), y + ((h - icon) / 2.).floor(), icon, icon),
                    )?);
                    out.push(kit.layout(
                        self,
                        &Element::new(&kit.font, ElementContent::Text(text))
                            .colors(text_color(colors.dim)),
                        euclid::rect(
                            left + kit.px(2.) + icon + kit.px(6.),
                            y + ((line - cell_height) / 2.).floor(),
                            card_width,
                            line,
                        ),
                    )?);
                }
            }
            y += h;
        }
        self.file_sidebar.ai.chat_lines = chat_lines;

        Ok(out)
    }

    /// A button with an icon and a label, with a rounded background under
    /// the mouse
    fn ai_text_button(
        &self,
        kit: &Kit,
        poly: &'static [crate::customglyph::Poly],
        label: &str,
        color: LinearRgba,
        height: f32,
        which: AiItem,
    ) -> Element {
        let icon = kit.px(14.);
        let cell_height = kit.cell_height();
        let mut colors = ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::TRANSPARENT.into(),
            text: color.into(),
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: kit.colors.hover.into(),
            text: color.into(),
        };
        super::border_follows_bg(&mut colors);
        super::border_follows_bg(&mut hover);
        let icon = kit.icon(poly, icon, color).padding(BoxDimension {
            right: Dimension::Pixels(kit.px(6.)),
            ..BoxDimension::default()
        });
        let text = Element::new(&kit.font, ElementContent::Text(label.to_string()))
            .vertical_align(VerticalAlign::Middle)
            .colors(ElementColors {
                border: BorderColor::default(),
                bg: LinearRgba::TRANSPARENT.into(),
                text: color.into(),
            });
        let mut element = Element::new(&kit.font, ElementContent::Children(vec![icon, text]))
            .display(DisplayType::Block)
            .min_height(Some(Dimension::Pixels(height - 2.)))
            .border(BoxDimension::new(Dimension::Pixels(1.)))
            .padding(BoxDimension {
                left: Dimension::Pixels(kit.px(6.)),
                right: Dimension::Pixels(kit.px(8.)),
                top: Dimension::Pixels(((height - 2. - cell_height) / 2.).floor().max(0.)),
                ..BoxDimension::default()
            })
            .colors(colors)
            .hover_colors(Some(hover))
            .item_type(item(which));
        element.border_corners = Some(super::rounded_corners(Dimension::Pixels(kit.px(super::RADIUS))));
        element
    }

    /// The conversation as rows
    fn ai_rows(
        &self,
        kit: &Kit,
        code_kit: &Kit,
        window: &::window::Window,
        width: f32,
        card_text_width: f32,
    ) -> Vec<Row> {
        let colors = &kit.colors;
        let ai = &self.file_sidebar.ai;
        let mut rows = vec![];
        for (m, message) in ai.messages.iter().enumerate() {
            if m > 0 {
                rows.push(Row::Space(kit.px(10.)));
            }
            match message.role {
                Role::User => {
                    let bubble_pad = kit.px(12.);
                    let wrapped = wrap(
                        &kit.font,
                        window,
                        &message.text,
                        width * 0.85 - 2. * bubble_pad,
                    );
                    let widest = wrapped
                        .lines
                        .iter()
                        .map(|l| l.width())
                        .fold(0., f32::max);
                    let bubble = (widest + 2. * bubble_pad).ceil();
                    let n = wrapped.lines.len();
                    for (i, l) in wrapped.lines.into_iter().enumerate() {
                        rows.push(Row::User {
                            text: message.text[l.start..l.end].to_string(),
                            width: l.width(),
                            bubble,
                            top: i == 0,
                            bottom: i + 1 == n,
                            at: LineAt {
                                msg: m,
                                part: 0,
                                line: l,
                            },
                        });
                    }
                }
                Role::Assistant | Role::Error => {
                    let color = if message.role == Role::Error {
                        colors.danger
                    } else {
                        colors.text
                    };
                    if !message.text.is_empty() {
                        let wrapped = wrap(&kit.font, window, &message.text, width - kit.px(8.));
                        for l in wrapped.lines {
                            rows.push(Row::Text {
                                text: message.text[l.start..l.end].to_string(),
                                color,
                                at: LineAt {
                                    msg: m,
                                    part: 0,
                                    line: l,
                                },
                            });
                        }
                    }
                    for (c, command) in message.commands.iter().enumerate() {
                        rows.push(Row::Space(kit.px(6.)));
                        rows.push(Row::CardTop);
                        let wrapped = wrap(&code_kit.font, window, &command.cmd, card_text_width);
                        for l in wrapped.lines {
                            rows.push(Row::CardCode {
                                text: command.cmd[l.start..l.end].to_string(),
                                at: LineAt {
                                    msg: m,
                                    part: c + 1,
                                    line: l,
                                },
                            });
                        }
                        if !command.desc.is_empty() || command.danger {
                            rows.push(Row::CardDesc {
                                text: if command.desc.is_empty() {
                                    t!("Changes data: check it before running", "會改動資料，執行前看清楚", "会改动数据，执行前看清楚").to_string()
                                } else {
                                    command.desc.clone()
                                },
                                danger: command.danger,
                            });
                        }
                        rows.push(Row::CardActions { msg: m, cmd: c });
                    }
                }
            }
        }
        if ai.running.is_some() {
            rows.push(Row::Space(kit.px(10.)));
            rows.push(Row::Running);
        }
        if ai.is_pending() {
            rows.push(Row::Space(kit.px(10.)));
            rows.push(Row::Thinking);
        }
        rows
    }

    pub(super) fn mouse_event_ai_view(
        &mut self,
        ui_item: UIItem,
        ai_item: AiItem,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        match event.kind {
            WMEK::Move => {
                let (x, y) = (event.coords.x as f32, event.coords.y as f32);
                let over_text = ai_item == AiItem::Input
                    || (ai_item == AiItem::Background && self.file_sidebar.ai.over_chat_text(x, y));
                context.set_cursor(Some(if over_text {
                    CursorIcon::Text
                } else {
                    CursorIcon::Default
                }));
            }
            WMEK::VertScrollLines(amount) => {
                let ai = &mut self.file_sidebar.ai;
                let rows = 3 * amount.unsigned_abs() as usize;
                let first = if amount > 0 {
                    ai.first.saturating_sub(rows)
                } else {
                    ai.first + rows
                };
                ai.scroll = if first >= ai.max_first {
                    None
                } else {
                    Some(first)
                };
                context.invalidate();
            }
            WMEK::Press(MousePress::Left) => {
                // A dangerous command runs only on a second click in a row
                if !matches!(ai_item, AiItem::Run(..)) {
                    self.file_sidebar.ai.armed = None;
                }
                match ai_item {
                    AiItem::Input | AiItem::Background => {
                        self.file_sidebar_ai_focus();
                        self.ai_select_press(ui_item, ai_item == AiItem::Input, &event);
                    }
                    AiItem::Send if self.file_sidebar.ai.running.is_some() => {
                        // Stop waiting for the command; the follow-up
                        // button asks about it when the user wants
                        let ai = &mut self.file_sidebar.ai;
                        ai.running = None;
                        ai.follow_up = true;
                    }
                    AiItem::Send => {
                        if self.file_sidebar.ai.is_pending() {
                            let ai = &mut self.file_sidebar.ai;
                            ai.pending = None;
                            ai.messages.push(Message {
                                role: Role::Error,
                                text: t!("Stopped", "已停止", "已停止").to_string(),
                                commands: vec![],
                            });
                        } else {
                            self.ai_send_input();
                        }
                    }
                    AiItem::NewChat => {
                        let focused = self.file_sidebar.ai.focused;
                        self.file_sidebar.ai = AiView::new();
                        self.file_sidebar.ai.focused = focused;
                    }
                    AiItem::FollowUp => self.ai_ask(follow_up().to_string(), None),
                    AiItem::Example(i) => {
                        if !self.file_sidebar.ai.is_pending() {
                            if let Some(question) = examples().get(i) {
                                self.ai_ask(question.to_string(), None);
                            }
                        }
                    }
                    AiItem::OpenSettings => {
                        self.file_sidebar.ai.needs_setup = false;
                        self.show_file_sidebar_view(super::SidebarView::Settings, false);
                    }
                    // The second click of a double click, or a card clicked
                    // while a command of another one still runs: it would go
                    // to that command as its input
                    AiItem::Fill(..) | AiItem::Run(..)
                        if self.file_sidebar.ai.running.is_some()
                            || self
                                .file_sidebar
                                .ai
                                .last_card_click
                                .map_or(false, |t| t.elapsed() < CARD_CLICK_GAP) => {}
                    AiItem::Fill(m, c) => {
                        self.file_sidebar.ai.last_card_click = Some(Instant::now());
                        self.ai_fill(m, c, false);
                    }
                    AiItem::Run(m, c) => {
                        let danger = self.ai_command(m, c).map(|c| c.danger).unwrap_or(false);
                        let ai = &mut self.file_sidebar.ai;
                        ai.last_card_click = Some(Instant::now());
                        if danger && ai.armed != Some((m, c)) {
                            ai.armed = Some((m, c));
                        } else {
                            ai.armed = None;
                            self.ai_fill(m, c, true);
                        }
                    }
                    AiItem::Copy(m, c) => {
                        if let Some(command) = self.ai_command(m, c) {
                            context.set_clipboard(Clipboard::Clipboard, command.cmd);
                        }
                    }
                }
                context.invalidate();
            }
            _ => {}
        }
    }

    /// The left button went down on the box's text or on the conversation:
    /// the caret goes there, or the selection starts there; a double click
    /// selects a word, a triple one a line; Shift extends the selection
    fn ai_select_press(&mut self, ui_item: UIItem, input: bool, event: &MouseEvent) {
        let streak = self.last_mouse_click.as_ref().map_or(1, |c| c.streak);
        let shift = event.modifiers.contains(Modifiers::SHIFT);
        let (x, y) = (event.coords.x as f32, event.coords.y as f32);
        let ai = &mut self.file_sidebar.ai;
        ai.drag = None;
        if input {
            ai.chat_active = false;
            ai.chat_sel = None;
            // Nothing to hit while the input method composes
            let offset = match hit(&ai.input_lines, x, y) {
                Some((_, offset)) => offset,
                None => return,
            };
            match streak {
                1 => ai.input.move_to(offset, shift),
                2 => {
                    let (a, b) = field::word_at(&ai.input.text, offset);
                    ai.input.select(a, b);
                }
                _ => {
                    let (a, b) = field::line_at(&ai.input.text, offset);
                    ai.input.select(a, b);
                }
            }
            if streak == 1 {
                ai.drag = Some(Drag::Input);
            }
        } else {
            ai.chat_active = true;
            ai.input.anchor = None;
            // On the conversation, not on the header or the space at the
            // bottom of the panel
            let on_list = ai.list_rect.map_or(false, |r| {
                r.contains(euclid::point2(x, y))
            });
            let pos = match ai.chat_pos_at(x, y).filter(|_| on_list) {
                Some(pos) => pos,
                None => {
                    ai.chat_sel = None;
                    return;
                }
            };
            match (streak, ai.chat_sel.as_mut()) {
                (1, Some((_, head))) if shift => *head = pos,
                (1, _) => ai.chat_sel = Some((pos, pos)),
                _ => {
                    let text = ai.part_text(pos.msg, pos.part).unwrap_or("");
                    let (a, b) = if streak == 2 {
                        field::word_at(text, pos.offset)
                    } else {
                        field::line_at(text, pos.offset)
                    };
                    ai.chat_sel = Some((ChatPos { offset: a, ..pos }, ChatPos { offset: b, ..pos }));
                }
            }
            if streak == 1 {
                ai.drag = Some(Drag::Chat);
            }
        }
        // A word or a line stays as selected: the mouse moves a little
        // between the clicks
        if self.file_sidebar.ai.drag.is_some() {
            self.dragging = Some((ui_item, event.clone()));
        }
    }

    /// The mouse moved with the left button down, after it went down on
    /// the box's text or on the conversation; false if it didn't
    pub(super) fn drag_ai_view(
        &mut self,
        ui_item: UIItem,
        start_event: MouseEvent,
        event: &MouseEvent,
        context: &dyn WindowOps,
    ) -> bool {
        let drag = match self.file_sidebar.ai.drag {
            Some(drag) => drag,
            None => return false,
        };
        self.dragging = Some((ui_item, start_event));
        let (x, y) = (event.coords.x as f32, event.coords.y as f32);
        let ai = &mut self.file_sidebar.ai;
        match drag {
            Drag::Input => {
                if let Some((_, offset)) = hit(&ai.input_lines, x, y) {
                    ai.input.move_to(offset, true);
                }
            }
            Drag::Chat => {
                // Above or below the conversation, it scrolls a row at a
                // time as the mouse moves
                if let Some(rect) = ai.list_rect {
                    if y < rect.min_y() && ai.first > 0 {
                        ai.scroll = Some(ai.first - 1);
                    } else if y > rect.max_y() && ai.first < ai.max_first {
                        let first = ai.first + 1;
                        ai.scroll = if first >= ai.max_first { None } else { Some(first) };
                    }
                }
                if let Some(pos) = ai.chat_pos_at(x, y) {
                    if let Some((_, head)) = ai.chat_sel.as_mut() {
                        *head = pos;
                    }
                }
            }
        }
        context.invalidate();
        true
    }

    /// The left button came up
    pub(super) fn ai_view_released(&mut self) {
        self.file_sidebar.ai.drag = None;
    }

    fn ai_command(&self, m: usize, c: usize) -> Option<Command> {
        self.file_sidebar
            .ai
            .messages
            .get(m)
            .and_then(|m| m.commands.get(c))
            .cloned()
    }

    /// Gives the keyboard to the input box
    pub fn file_sidebar_ai_focus(&mut self) {
        let ai = &mut self.file_sidebar.ai;
        ai.focused = true;
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }

    pub fn file_sidebar_ai_focused(&self) -> bool {
        self.file_sidebar_visible()
            && self.file_sidebar.view == super::SidebarView::Ai
            && self.file_sidebar.ai.focused
            // A menu, search or the like over the pane takes the keys, such
            // as the settings opened while the box had them
            && !self.overlay_is_up()
    }

    /// Looks at the overlays themselves: copy mode and search have the pane
    /// id of the pane under them
    pub(super) fn overlay_is_up(&self) -> bool {
        let tab = match mux::Mux::get().get_active_tab_for_window(self.mux_window_id) {
            Some(tab) => tab,
            None => return false,
        };
        if self.tab_state(tab.tab_id()).overlay.is_some() {
            return true;
        }
        match tab.get_active_pane() {
            Some(pane) => self.pane_state(pane.pane_id()).overlay.is_some(),
            None => false,
        }
    }

    /// A key that is no key assignment, while the input box has the
    /// keyboard; true if it did something with it
    pub fn file_sidebar_ai_key(
        &mut self,
        key: &KeyCode,
        mods: Modifiers,
        context: &dyn WindowOps,
    ) -> bool {
        let raw_mods = mods;
        let mods = mods.remove_positional_mods();
        let ctrl = mods.contains(Modifiers::CTRL);
        let alt = mods.contains(Modifiers::ALT) || mods.contains(Modifiers::SUPER);
        let shift = mods.contains(Modifiers::SHIFT);
        let ai = &mut self.file_sidebar.ai;
        match field::shortcut(key, raw_mods) {
            // After a click on the conversation, select all selects it
            Some(Shortcut::SelectAll) if ai.chat_active => ai.chat_select_all(),
            Some(Shortcut::Copy) => match ai.selected_text() {
                Some(text) => context.set_clipboard(Clipboard::Clipboard, text),
                // Nothing selected: on to the key assignments, as before
                // there was a selection (the terminal gets no keys while the
                // box has the keyboard)
                None => return false,
            },
            _ => match key {
                KeyCode::Enter if !ctrl && !alt => {
                    if shift {
                        ai.insert("\n");
                    } else {
                        self.ai_send_input();
                    }
                }
                KeyCode::Escape => {
                    ai.eat_key_up = true;
                    self.file_sidebar_ai_blur();
                }
                KeyCode::UpArrow if !shift && ai.input.text.is_empty() => {
                    // The last question again
                    if let Some(last) = ai.messages.iter().rev().find(|m| m.role == Role::User) {
                        ai.input.set(&last.text);
                    }
                }
                KeyCode::Tab => {}
                // With Alt, or Ctrl+Alt as AltGr is on Windows, only what
                // such a keyboard layout makes of it, such as `@` or `{`:
                // Alt+a stays no character
                KeyCode::Char(c)
                    if !c.is_control()
                        && ((!ctrl && !alt) || (alt && !c.is_ascii_alphanumeric())) =>
                {
                    let mut buf = [0u8; 4];
                    ai.insert(c.encode_utf8(&mut buf));
                }
                // The editing keys, as in the other boxes: moving, Shift to
                // select, select all, cut
                _ => match ai.input.key(key, raw_mods) {
                    FieldKey::Edited | FieldKey::Next | FieldKey::Previous => {
                        ai.chat_active = false;
                    }
                    FieldKey::Submit => self.ai_send_input(),
                    FieldKey::Escape => {
                        ai.eat_key_up = true;
                        self.file_sidebar_ai_blur();
                    }
                    FieldKey::Paste => self.file_sidebar_ai_paste(),
                    FieldKey::Copy | FieldKey::Cut => match ai.input.selected_text() {
                        Some(text) => {
                            context.set_clipboard(Clipboard::Clipboard, text);
                            ai.input.delete_selection();
                        }
                        // As Ctrl+C: on to the key assignments
                        None => return false,
                    },
                    FieldKey::Ignored => return false,
                },
            },
        }
        context.invalidate();
        true
    }

    /// The key up of the Escape that gave the keyboard back to the
    /// terminal; true once
    pub fn file_sidebar_ai_eat_key_up(&mut self) -> bool {
        std::mem::take(&mut self.file_sidebar.ai.eat_key_up)
    }

    /// Text from the input method
    pub fn file_sidebar_ai_composed(&mut self, text: &str) {
        self.file_sidebar.ai.set_composing(None);
        self.file_sidebar.ai.insert(text);
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }

    /// Whether the input box wants a raw key that a key assignment would
    /// take otherwise: pasting goes into the box, not into the terminal
    pub fn file_sidebar_ai_wants_raw(&self, key: &::window::RawKeyEvent) -> bool {
        use ::window::PhysKeyCode as P;
        if !self.file_sidebar_ai_focused() {
            return false;
        }
        let mods = key.modifiers.remove_positional_mods();
        let ctrl = mods.contains(Modifiers::CTRL);
        let alt = mods.contains(Modifiers::ALT) || mods.contains(Modifiers::SUPER);
        let shift = mods.contains(Modifiers::SHIFT);
        match key.phys_code {
            Some(P::V | P::A | P::E | P::U) => ctrl && !alt,
            // Copy and cut (261214); Ctrl+Shift+C stays the copy key
            // assignment, which copies the selection here while there is
            // one (`file_sidebar_copy()`)
            Some(P::C | P::X) => ctrl && !alt && !shift && !cfg!(target_os = "macos"),
            Some(P::Insert) => mods == Modifiers::SHIFT || mods == Modifiers::CTRL,
            Some(P::Backspace | P::Return | P::Escape | P::Delete) => !alt,
            _ => false,
        }
    }

    /// Pastes the clipboard into the input box
    pub fn file_sidebar_ai_paste(&mut self) {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        let future = window.get_clipboard(Clipboard::Clipboard);
        promise::spawn::spawn(async move {
            if let Ok(text) = future.await {
                window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                    term_window.file_sidebar.ai.insert(&text);
                    if let Some(window) = term_window.window.as_ref() {
                        window.invalidate();
                    }
                })));
            }
        })
        .detach();
    }

    fn ai_send_input(&mut self) {
        let ai = &mut self.file_sidebar.ai;
        let query = ai.input.text.trim().to_string();
        if query.is_empty() || ai.is_pending() {
            return;
        }
        ai.input.clear();
        self.ai_ask(query, None);
    }

    /// Asks the AI, with the conversation and the state of a pane: the one
    /// given, where a command ran, or the active one
    fn ai_ask(&mut self, query: String, pane_id: Option<mux::pane::PaneId>) {
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        let pane = match pane_id {
            Some(id) => mux::Mux::get().get_pane(id),
            None => self.get_active_pane_no_overlay(),
        };
        let pane = match pane {
            Some(pane) => pane,
            None => return,
        };
        let fallback = fallback_context(&pane);
        let config = self.config.clone();
        let gui_win = GuiWin::new(self);
        let mux_pane = MuxPane(pane.pane_id());

        let ai = &mut self.file_sidebar.ai;
        if ai.is_pending() {
            return;
        }
        // A new question stops waiting for a command
        ai.running = None;
        ai.armed = None;
        let history = ai.history();
        let filled = std::mem::take(&mut ai.filled);
        let ran = std::mem::take(&mut ai.ran);
        ai.messages.push(Message {
            role: Role::User,
            text: query.clone(),
            commands: vec![],
        });
        let id = next_id();
        let cancel = Arc::new(AtomicBool::new(false));
        ai.pending = Some(Pending {
            id,
            started: Instant::now(),
            cancel: Arc::clone(&cancel),
        });
        ai.scroll = None;
        ai.follow_up = false;
        ai.needs_setup = false;

        // The dots move while waiting; dropping the task stops it
        let ticker_window = window.clone();
        let ticker_task = promise::spawn::spawn(async move {
            loop {
                smol::Timer::after(Duration::from_millis(400)).await;
                ticker_window.invalidate();
            }
        });

        promise::spawn::spawn(async move {
            let ctx = config::with_lua_config_on_main_thread(move |lua| async move {
                let lua = match lua {
                    Some(lua) => lua,
                    None => return Ok(None),
                };
                let value = config::lua::emit_async_callback(
                    &*lua,
                    ("sidebar-ai-context".to_string(), (gui_win, mux_pane)),
                )
                .await?;
                Ok(match value {
                    mlua::Value::String(s) => Some(s.to_str()?.to_string()),
                    _ => None,
                })
            })
            .await
            .unwrap_or_else(|err| {
                log::warn!("sidebar-ai-context: {err:#}");
                None
            });
            let ctx = ctx
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .unwrap_or(fallback);
            let request = serde_json::json!({
                "query": query,
                "messages": history,
                "lang": config::ui_language().tag(),
                "filled": filled,
                "ran": ran,
                "ctx": ctx,
            });
            let result = promise::spawn::spawn_into_new_thread(move || {
                // The answer takes seconds: not on the thread that paints
                Ok(ai_command_line(&config)
                    .and_then(|command| run_ai_command(command, request, id, cancel)))
            })
            .await
            .unwrap_or_else(|err| Err(format!("{err:#}")));
            drop(ticker_task);
            window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                term_window.ai_answered(id, result);
            })));
        })
        .detach();
    }

    fn ai_answered(&mut self, id: u64, result: Result<Answer, String>) {
        let ai = &mut self.file_sidebar.ai;
        if ai.pending.as_ref().map(|p| p.id) != Some(id) {
            // Stopped, or a new conversation
            return;
        }
        ai.pending = None;
        ai.messages.push(match result {
            Ok(answer) => Message {
                role: Role::Assistant,
                text: answer.reply.trim().to_string(),
                commands: answer
                    .commands
                    .into_iter()
                    .filter(|c| !c.cmd.trim().is_empty())
                    .collect(),
            },
            Err(err) => {
                let setup = setup_hint(&err);
                ai.needs_setup = setup.is_some();
                Message {
                    role: Role::Error,
                    text: if let Some(hint) = setup {
                        hint.to_string()
                    } else {
                        tf!("Something went wrong: {err}", "出錯了：{err}", "出错了：{err}")
                    },
                    commands: vec![],
                }
            }
        });
        ai.scroll = None;
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }

    /// Puts a command on the terminal's command line, through the Lua
    /// config when it handles sidebar-ai-fill, which knows the shell, and
    /// with run, presses Enter and waits for it to be done
    fn ai_fill(&mut self, m: usize, c: usize, run: bool) {
        let command = match self.ai_command(m, c) {
            Some(command) => command,
            None => return,
        };
        let pane = match self.get_active_pane_no_overlay() {
            Some(pane) => pane,
            None => return,
        };
        let pane_id = pane.pane_id();
        let ai = &mut self.file_sidebar.ai;
        if run {
            ai.ran.push(command.cmd.clone());
            ai.follow_up = false;
            let id = next_id();
            let now = Instant::now();
            let (prompt, row) = cursor_line(&pane);
            ai.running = Some(Running {
                id,
                pane_id,
                cmd: command.cmd.clone(),
                started: now,
                shell: is_shell(&pane),
                prompt: prompt.trim_end().to_string(),
                row,
                screen: screen_hash(&pane),
                changed: now,
            });
            ai.scroll = None;
            self.ai_schedule_run_poll(id);
        } else {
            ai.filled.push(command.cmd.clone());
            ai.follow_up = true;
        }
        self.file_sidebar_ai_blur();

        self.sidebar_fill(pane_id, command.cmd.clone(), command.desc.clone(), run);
    }

    /// Puts a command on the command line of a pane, through the Lua
    /// config when it handles sidebar-ai-fill, which knows the shell, and
    /// with run, presses Enter: for the AI's cards and the commands view
    pub(super) fn sidebar_fill(
        &self,
        pane_id: mux::pane::PaneId,
        cmd: String,
        desc: String,
        run: bool,
    ) {
        let gui_win = GuiWin::new(self);
        promise::spawn::spawn(async move {
            let fill = cmd.clone();
            let handled = config::with_lua_config_on_main_thread(move |lua| async move {
                let lua = match lua {
                    Some(lua) => lua,
                    None => return Ok(false),
                };
                let value = config::lua::emit_async_callback(
                    &*lua,
                    (
                        "sidebar-ai-fill".to_string(),
                        (gui_win, MuxPane(pane_id), cmd, desc, run),
                    ),
                )
                .await?;
                Ok(matches!(value, mlua::Value::Boolean(true)))
            })
            .await
            .unwrap_or_else(|err| {
                log::warn!("sidebar-ai-fill: {err:#}");
                false
            });
            let pane = match mux::Mux::get().get_pane(pane_id) {
                Some(pane) => pane,
                None => return,
            };
            if !handled {
                // Without the Lua config's help: what is typed on the
                // command line already would end up in front of the
                // command, so a shell that knows Ctrl+E Ctrl+U (bash, zsh,
                // fish) clears it first
                if run && line_editing_shell(&pane) {
                    if let Err(err) = pane.writer().write_all(b"\x05\x15") {
                        log::error!("clearing the command line: {err:#}");
                    }
                }
                if let Err(err) = pane.send_paste(&fill) {
                    log::error!("filling in a command: {err:#}");
                    return;
                }
            }
            // Enter as a key of the terminal, not written to the pty: the
            // paste goes through the terminal's writer thread, and a byte
            // written to the pty directly can overtake it
            if run {
                if let Err(err) = pane.key_down(KeyCode::Enter, wezterm_term::KeyModifiers::NONE) {
                    log::error!("running a command: {err:#}");
                }
            }
        })
        .detach();
    }
}

impl crate::TermWindow {
    fn ai_schedule_run_poll(&self, id: u64) {
        if let Some(window) = self.window.clone() {
            promise::spawn::spawn(async move {
                smol::Timer::after(RUN_POLL).await;
                window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                    term_window.ai_poll_run(id);
                })));
            })
            .detach();
        }
    }

    /// Looks at the pane of a running command; when it is done, or after
    /// RUN_TIMEOUT, asks the AI about what it printed
    fn ai_poll_run(&mut self, id: u64) {
        let pane_id = match &self.file_sidebar.ai.running {
            Some(r) if r.id == id => r.pane_id,
            // Stopped, or a new question
            _ => return,
        };
        let pane = match mux::Mux::get().get_pane(pane_id) {
            Some(pane) => pane,
            None => {
                // The pane was closed
                self.file_sidebar.ai.running = None;
                self.file_sidebar.ai.follow_up = true;
                if let Some(window) = self.window.as_ref() {
                    window.invalidate();
                }
                return;
            }
        };
        let now = Instant::now();
        let hash = screen_hash(&pane);
        let running = self.file_sidebar.ai.running.as_mut().unwrap();
        if hash != running.screen {
            running.screen = hash;
            running.changed = now;
        }
        let elapsed = now - running.started;
        let quiet = now - running.changed;
        let done = if running.shell && !running.prompt.is_empty() {
            quiet >= RUN_QUIET_PROMPT && prompt_is_back(&pane, running) && is_shell(&pane)
        } else {
            quiet >= RUN_QUIET_OTHER
        };
        if done || elapsed >= RUN_TIMEOUT {
            self.file_sidebar.ai.running = None;
            // Asks by itself only where the user sees it, and not while the
            // AI is still answering something else; otherwise the
            // follow-up button stays for the user to ask
            let shown = self.file_sidebar_visible()
                && self.file_sidebar.view == super::SidebarView::Ai;
            if shown && !self.file_sidebar.ai.is_pending() {
                self.ai_ask(
                    if done { auto_follow_up() } else { timed_out() }.to_string(),
                    Some(pane_id),
                );
            } else {
                self.file_sidebar.ai.follow_up = true;
            }
        } else {
            self.ai_schedule_run_poll(id);
        }
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }
}

/// Whether the program in front in the pane is a shell, waiting for a
/// command; false when that can't be told, as for a remote pane
fn is_shell(pane: &Arc<dyn Pane>) -> bool {
    let name = match pane.get_foreground_process_name(CachePolicy::FetchImmediate) {
        Some(name) => name,
        None => return false,
    };
    let base = name
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    SHELLS.contains(&base)
}

/// The text of the cursor line left of the cursor, and its row
fn cursor_line(pane: &Arc<dyn Pane>) -> (String, wezterm_term::StableRowIndex) {
    let cursor = pane.get_cursor_position();
    let (_, lines) = pane.get_lines(cursor.y..cursor.y + 1);
    let text = lines
        .first()
        .map(|line| line.columns_as_str(0..cursor.x))
        .unwrap_or_default();
    (text, cursor.y)
}

/// Whether the shell shows its prompt again: the cursor is on another row
/// than before the command, and left of it is the same prompt, or, as when
/// `cd` changed the folder in it, one that ends in the same mark (`$`, `#`,
/// `>`, `%`, `❯`)
///
/// The line saved may hold more than the prompt, the start of a command
/// the user had typed (`$ git sta`), which the Lua config clears before
/// filling in the card's command: a prompt it begins with, that ends in
/// such a mark, counts too. On the same row, as after `clear` on a screen
/// whose first row it was, only the very same prompt counts, and not right
/// away, before the command has gone in.
fn prompt_is_back(pane: &Arc<dyn Pane>, running: &Running) -> bool {
    let (text, row) = cursor_line(pane);
    let text = text.trim_end();
    if text.is_empty() {
        return false;
    }
    if row == running.row {
        return text == running.prompt && running.started.elapsed() >= Duration::from_secs(1);
    }
    if text == running.prompt {
        return true;
    }
    let is_mark = |c: char| !c.is_ascii_alphanumeric() && !c.is_whitespace();
    if running.prompt.starts_with(text) && text.chars().last().map_or(false, is_mark) {
        return true;
    }
    match running.prompt.chars().last() {
        Some(mark) if is_mark(mark) => text.ends_with(mark),
        _ => false,
    }
}

/// A shell in front that clears its command line on Ctrl+E Ctrl+U
fn line_editing_shell(pane: &Arc<dyn Pane>) -> bool {
    let name = match pane.get_foreground_process_name(CachePolicy::AllowStale) {
        Some(name) => name,
        None => return false,
    };
    let base = name
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    matches!(base.trim_start_matches('-'), "bash" | "zsh" | "fish")
}

/// A hash of what the pane shows, to tell when it stops changing
fn screen_hash(pane: &Arc<dyn Pane>) -> u64 {
    let dims = pane.get_dimensions();
    let bottom = dims.physical_top + dims.viewport_rows as isize;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for line in pane.get_logical_lines(dims.physical_top..bottom) {
        for cell in line.logical.visible_cells() {
            cell.str().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Whether a command has a part for the user to fill in, such as
/// `<容器名>` or `<your file>`, rather than a redirection (`<in.txt
/// >out.txt`, `sort <a>b`), a here document, `<(...)`, a type
/// (`List<int>`) or text in quotes (`grep '<title>'`). A placeholder
/// starts a word and ends one, and has no spaces at its ends.
fn has_placeholder(cmd: &str) -> bool {
    let chars: Vec<char> = cmd.chars().collect();
    let starts_word = |c: char| c.is_whitespace() || matches!(c, '=' | '/' | ':' | ',' | '@');
    let ends_word =
        |c: char| c.is_whitespace() || matches!(c, '/' | ':' | ',' | ';' | '.' | ')' | '@');
    let mut quote = None;
    for (i, &c) in chars.iter().enumerate() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                continue;
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                continue;
            }
            None => {}
        }
        if c != '<' || !starts_word(if i == 0 { ' ' } else { chars[i - 1] }) {
            continue;
        }
        let rest = &chars[i + 1..];
        let len = match rest.iter().position(|&c| c == '>') {
            Some(len) => len,
            None => continue,
        };
        let inner = &rest[..len];
        let next = rest.get(len + 1).copied().unwrap_or(' ');
        if !inner.is_empty()
            && !inner[0].is_whitespace()
            && !inner[len - 1].is_whitespace()
            && !matches!(inner[0], '<' | '(' | '=' | '&')
            && !inner
                .iter()
                .any(|&c| matches!(c, '<' | '|' | ';' | '&' | '"' | '\'' | '$' | '`'))
            && ends_word(next)
        {
            return true;
        }
    }
    false
}

fn item(ai_item: AiItem) -> UIItemType {
    UIItemType::Sidebar(SidebarItem::Ai(ai_item))
}

/// Rounded corners at the top, the bottom, both or neither
fn corners(kit: &Kit, top: bool, bottom: bool) -> Option<Corners> {
    if !top && !bottom {
        return None;
    }
    let radius = Dimension::Pixels(kit.px(8.));
    let corner = |poly| SizedPoly {
        width: radius,
        height: radius,
        poly,
    };
    let none = || SizedPoly {
        width: Dimension::Pixels(0.),
        height: Dimension::Pixels(0.),
        poly: &[],
    };
    Some(Corners {
        top_left: if top { corner(TOP_LEFT_ROUNDED_CORNER) } else { none() },
        top_right: if top { corner(TOP_RIGHT_ROUNDED_CORNER) } else { none() },
        bottom_left: if bottom {
            corner(BOTTOM_LEFT_ROUNDED_CORNER)
        } else {
            none()
        },
        bottom_right: if bottom {
            corner(BOTTOM_RIGHT_ROUNDED_CORNER)
        } else {
            none()
        },
    })
}

/// What is known of a pane without the Lua config's help
fn fallback_context(pane: &Arc<dyn Pane>) -> serde_json::Value {
    let domain = mux::Mux::try_get()
        .and_then(|mux| mux.get_domain(pane.domain_id()))
        .map(|d| d.domain_name().to_string())
        .unwrap_or_default();
    let cwd = pane
        .get_current_working_dir(CachePolicy::AllowStale)
        .map(|url| url.path().to_string())
        .unwrap_or_default();
    let process = pane
        .get_foreground_process_name(CachePolicy::AllowStale)
        .unwrap_or_default();
    let dims = pane.get_dimensions();
    let bottom = dims.physical_top + dims.viewport_rows as isize;
    let mut screen = String::new();
    for line in pane.get_logical_lines(bottom.saturating_sub(120)..bottom) {
        let mut text = String::new();
        for cell in line.logical.visible_cells() {
            text.push_str(cell.str());
        }
        screen.push_str(text.trim_end());
        screen.push('\n');
    }
    let base = process
        .rsplit(|c| c == '/' || c == '\\')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let env = if domain != "local" && !domain.is_empty() || base.starts_with("ssh") {
        "linux"
    } else if base.starts_with("pwsh") || base.starts_with("powershell") {
        "pwsh"
    } else {
        "gitbash"
    };
    serde_json::json!({
        "env": env,
        "domain": domain,
        "title": pane.get_title(),
        "cwd": cwd,
        "process": process,
        "screen": screen.trim_end(),
    })
}

/// Put before what the AI backend says when the AI isn't set up yet, with
/// no API key, model or address (`"code": "setup"`, from load_config of
/// aicli.rs)
const SETUP_MARK: &str = "\u{2}";

/// What to tell the user when that is what went wrong. A program of one's
/// own (file_sidebar_ai_command) without the code is told by its text
fn setup_hint(err: &str) -> Option<&str> {
    err.strip_prefix(SETUP_MARK).or_else(|| {
        let old = err.contains("還沒有") || err.contains("还没有");
        (old && err.contains("API Key")).then_some(err)
    })
}

/// The AI program: file_sidebar_ai_command, or the AI built into this
/// program (aicli.rs; until 261216 snip_ai.py, run by Python)
fn ai_command_line(config: &config::ConfigHandle) -> Result<Vec<String>, String> {
    if !config.file_sidebar_ai_command.is_empty() {
        return Ok(config.file_sidebar_ai_command.clone());
    }
    let exe = std::env::current_exe().map_err(|e| {
        tf!(
            "Cannot find the program itself: {e}",
            "找不到程式自己：{e}",
            "找不到程序自己：{e}"
        )
    })?;
    Ok(vec![
        exe.to_string_lossy().to_string(),
        crate::aicli::COMMAND.to_string(),
        "chat".to_string(),
    ])
}

/// Runs a program to its end and takes its output; None when it was
/// killed first, because cancel was set or it took longer than AI_TIMEOUT
fn wait_cancellable(
    mut cmd: std::process::Command,
    cancel: &AtomicBool,
) -> std::io::Result<Option<std::process::Output>> {
    use std::io::Read;
    let mut child = cmd.spawn()?;
    // The pipes are read on threads of their own, so that a program
    // writing a lot doesn't block on a full pipe
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = vec![];
            if let Some(mut pipe) = pipe {
                pipe.read_to_end(&mut buf).ok();
            }
            buf
        })
    };
    let stdout = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let stderr = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if cancel.load(Ordering::Relaxed) || started.elapsed() >= AI_TIMEOUT {
            child.kill().ok();
            child.wait().ok();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    Ok(status.map(|status| std::process::Output {
        status,
        stdout,
        stderr,
    }))
}

/// Runs the AI program on this thread: writes the request to a file,
/// which the program removes, and reads its answer from its output. The
/// program is killed when cancel is set or after AI_TIMEOUT.
fn run_ai_command(
    command: Vec<String>,
    request: serde_json::Value,
    id: u64,
    cancel: Arc<AtomicBool>,
) -> Result<Answer, String> {
    let path = std::env::temp_dir().join(format!(
        "wezterm-sidebar-ai-{}-{}.json",
        std::process::id(),
        id
    ));
    std::fs::write(&path, request.to_string())
        .map_err(|e| tf!("Cannot write {}: {e}", "寫不了 {}：{e}", "写不了 {}：{e}", path.display()))?;
    let (program, args) = command
        .split_first()
        .ok_or_else(|| t!("file_sidebar_ai_command is empty", "file_sidebar_ai_command 是空的", "file_sidebar_ai_command 是空的").to_string())?;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .arg("--req")
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = wait_cancellable(cmd, &cancel);
    std::fs::remove_file(&path).ok();
    let output = output.map_err(|e| tf!("Cannot run {program}: {e}", "執行不了 {program}：{e}", "运行不了 {program}：{e}"))?;
    let output = match output {
        Some(output) => output,
        None if cancel.load(Ordering::Relaxed) => return Err(t!("Stopped", "已停止", "已停止").to_string()),
        None => {
            return Err(tf!(
                "{program} had no answer after {} seconds and was stopped",
                "{program} {} 秒還沒有回答，已經結束它",
                "{program} {} 秒还没有回答，已经结束它",
                AI_TIMEOUT.as_secs()
            ))
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let last = stdout.lines().rev().find(|l| l.trim_start().starts_with('{'));
    match last.map(serde_json::from_str::<Answer>) {
        Some(Ok(answer)) if answer.ok => Ok(answer),
        Some(Ok(answer)) => {
            let error = answer
                .error
                .unwrap_or_else(|| t!("No answer", "沒有回答", "没有回答").to_string());
            Err(if answer.code.as_deref() == Some("setup") {
                format!("{SETUP_MARK}{error}")
            } else {
                error
            })
        }
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let tail: String = stderr
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            Err(if tail.trim().is_empty() {
                tf!("{program} printed no result (exit code {:?})", "{program} 沒有輸出結果（退出碼 {:?}）", "{program} 没有输出结果（退出码 {:?}）", output.status.code())
            } else {
                tail
            })
        }
    }
}

#[cfg(test)]
mod test {
    use super::{has_placeholder, AiView, ChatPos, Command, Message, Role};

    #[test]
    fn chat_selection() {
        let mut ai = AiView::new();
        ai.messages = vec![
            Message {
                role: Role::User,
                text: "怎麼看埠".to_string(),
                commands: vec![],
            },
            Message {
                role: Role::Assistant,
                text: "用 ss：\n看監聽".to_string(),
                commands: vec![Command {
                    cmd: "ss -ltnp".to_string(),
                    desc: String::new(),
                    danger: false,
                }],
            },
        ];
        let at = |msg, part, offset| ChatPos { msg, part, offset };
        // Backwards, from the command into the question: the parts of a
        // message on lines of their own, an empty line between messages
        ai.chat_sel = Some((at(1, 1, 2), at(0, 0, "怎麼看".len())));
        assert_eq!(
            ai.chat_selected_text().as_deref(),
            Some("埠\n\n用 ss：\n看監聽\nss")
        );
        assert_eq!(ai.chat_range(1, 0), Some((0, usize::MAX)));
        assert_eq!(ai.chat_range(1, 1), Some((0, 2)));
        assert_eq!(ai.chat_range(0, 0), Some(("怎麼看".len(), usize::MAX)));
        ai.chat_select_all();
        assert_eq!(
            ai.selected_text().as_deref(),
            Some("怎麼看埠\n\n用 ss：\n看監聽\nss -ltnp")
        );
        // What is selected in the box goes first
        ai.input.set("ls -la");
        ai.input.select(3, 6);
        assert_eq!(ai.selected_text().as_deref(), Some("-la"));
        ai.chat_sel = Some((at(1, 0, 3), at(1, 0, 3)));
        ai.input.anchor = None;
        assert_eq!(ai.selected_text(), None, "an empty selection is none");
    }

    #[test]
    fn placeholders() {
        for cmd in [
            "docker logs <容器名>",
            "docker logs <容器 ID>",
            "cp <your file> /tmp/",
            "ssh <user>@<host>",
            "git checkout <branch>",
            "kill -9 <PID>",
            "cat /var/log/<name>.log",
            "--name=<名字>",
        ] {
            assert!(has_placeholder(cmd), "{}", cmd);
        }
    }

    #[test]
    fn no_placeholders() {
        for cmd in [
            "a < b",
            "cat <<EOF > f",
            "cat <<EOF>out",
            "diff <(ls a) <(ls b)",
            "make 2>&1 | tee log",
            "wc -l <file",
            "cmd <in.txt >out.txt",
            "sort <in.txt>out.txt",
            "echo '<div>' > a.html",
            "grep \"<title>\" x",
            "[List<int>]::new()",
            "git log --format='<%ae>'",
            "ls -la",
        ] {
            assert!(!has_placeholder(cmd), "{}", cmd);
        }
    }
}
