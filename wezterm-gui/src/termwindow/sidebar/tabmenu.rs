//! The menu of a tab (261212): a right click on a tab shows it at the
//! mouse, in place of the tab navigator that wezterm shows there.
//!
//! What is in it follows what runs in the tab. A card at the top tells
//! what the tab is: the program, the whole directory or the host, and the
//! status the program reports (OSC 7501). The first group is for that
//! kind of tab: Claude Code gets the command that resumes its session,
//! ssh the host, a shell its directory. Then come what any tab has
//! (duplicate, rename, split, windows, all tabs) and closing.
//!
//! It is a modal, as the command palette is: drawn over the window by
//! `paint_modal()`, given the keys first. It is built with the sidebar's
//! kit (font, colors, icons, rounded boxes), which is why it lives here.
//! The mouse comes from `mouse_event_impl()`, which hands every event to
//! `tab_menu_mouse_event()` first while the menu is up: modals get no
//! mouse otherwise.
//!
//! Mouse and keys work as in the overlay menus (`overlay/menu.rs`): an
//! item acts when the button comes up on the item it went down on; the
//! row under the mouse is selected only when the mouse moves to another
//! row, so that a resting mouse does not fight the arrow keys. Closing a
//! tab whose program is still running takes a second click, as the close
//! button does.

use super::context::{base_name, percent_decode, SHELLS};
use super::icons::*;
use super::{field, mix, ui_scale, Kit, SidebarView};
use crate::customglyph::Poly;
use crate::spawn::SpawnWhere;
use crate::termwindow::box_model::*;
use crate::termwindow::modal::Modal;
use crate::termwindow::{TermWindow, TermWindowNotif};
use crate::utilsprites::RenderMetrics;
use config::keyassignment::{
    ClipboardCopyDestination, KeyAssignment, PaneDirection, SpawnCommand, SpawnTabDomain,
    SplitPane, SplitSize,
};
use config::{Dimension, TermConfig};
use mux::pane::{CachePolicy, CloseReason, PaneId};
use mux::tab::TabId;
use mux::window::WindowId as MuxWindowId;
use mux::Mux;
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use wezterm_term::{KeyCode, KeyModifiers};
use window::color::LinearRgba;
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

// Measures in pixels at 96 dpi, scaled as the sidebar's are
const PAD: f32 = 5.;
const ROW: f32 = 28.;
const GROUP: f32 = 24.;
const SEP: f32 = 9.;
const ICON: f32 = 16.;
const TILE: f32 = 36.;
const MIN_WIDTH: f32 = 270.;
const MAX_WIDTH: f32 = 460.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Claude,
    Ssh,
    Shell,
    Program,
}

/// What the menu knows of its tab, gathered when it opens
#[derive(Debug, Clone)]
struct Info {
    tab_id: TabId,
    pane_id: PaneId,
    kind: Kind,
    title: String,
    /// The program in front, when it is no shell
    program: String,
    /// program_status: idle, working, blocked, done or error
    status: Option<String>,
    /// The directory, for a pane on this computer, with the separators of
    /// the system
    cwd: Option<String>,
    ssh: Option<Ssh>,
    /// The host of the hosts view the pane was connected to: id, group
    host: Option<(String, String)>,
    session: Option<Session>,
}

#[derive(Debug, Clone)]
struct Ssh {
    /// As it was run, for a duplicate
    argv: Vec<String>,
    /// user@address, or the host's name and that
    target: String,
}

/// The Claude Code session of the pane, as its hook writes it to
/// `<session dir>/agents/<gui pid>-<pane id>.json` (the restart restore of
/// the Lua config reads the same files)
#[derive(Debug, Clone)]
struct Session {
    id: String,
    transcript: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Act {
    CopyResume,
    RevealTranscript,
    OpenDir,
    CopyDir,
    ShowFiles,
    CopySsh,
    CopyHost,
    ShowHosts,
    Interrupt,
    Duplicate,
    DuplicateInNewWindow,
    Rename,
    Split(PaneDirection),
    MoveToNewWindow,
    MoveToWindow(MuxWindowId),
    Navigator,
    Close(Vec<TabId>),
}

#[derive(Debug, Clone)]
struct Item {
    label: String,
    hint: String,
    icon: &'static [Poly],
    keys: String,
    enabled: bool,
    danger: bool,
    /// The label once a first click asks for a second one
    confirm: Option<String>,
    act: Option<Act>,
    sub: Vec<Row>,
}

impl Item {
    fn new(label: &str, icon: &'static [Poly], act: Act) -> Self {
        Self {
            label: label.to_string(),
            hint: String::new(),
            icon,
            keys: String::new(),
            enabled: true,
            danger: false,
            confirm: None,
            act: Some(act),
            sub: vec![],
        }
    }

    fn submenu(label: &str, icon: &'static [Poly], sub: Vec<Row>) -> Self {
        Self {
            act: None,
            sub,
            ..Self::new(label, icon, Act::Navigator)
        }
    }

    fn hint(mut self, hint: &str) -> Self {
        self.hint = hint.to_string();
        self
    }

    fn keys(mut self, keys: String) -> Self {
        self.keys = keys;
        self
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    fn confirm(mut self, confirm: Option<String>) -> Self {
        self.confirm = confirm;
        self
    }
}

#[derive(Debug, Clone)]
enum Row {
    Group(String),
    Sep,
    Item(Item),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Main,
    Sub,
}

#[derive(Default)]
struct State {
    /// The selected row of the main list, and of the submenu
    main: Option<usize>,
    sub: Option<usize>,
    /// The row of the main list whose submenu shows
    sub_open: Option<usize>,
    /// Where the arrow keys work
    keys_in_sub: bool,
    /// The item that asks for a second click
    armed: Option<(Level, usize)>,
    /// The item the left button went down on
    pressed: Option<(Level, usize)>,
    /// The row under the mouse when it last moved
    mouse_row: Option<(Level, usize)>,
}

#[derive(Default)]
struct Layout {
    main: Option<RectF>,
    sub: Option<RectF>,
    rows: Vec<(Level, usize, RectF)>,
}

pub struct TabMenu {
    info: Info,
    rows: Vec<Row>,
    /// Where the right button went down, in window pixels
    anchor: (f32, f32),
    state: RefCell<State>,
    layout: RefCell<Layout>,
    element: RefCell<Option<Vec<ComputedElement>>>,
    /// Measured texts, for the shape generation they were measured in: a
    /// fallback font loaded later (for → and the like) makes them wider
    widths: RefCell<(usize, HashMap<String, f32>)>,
}

struct Palette {
    bg: LinearRgba,
    edge: LinearRgba,
    text: LinearRgba,
    dim: LinearRgba,
    hover: LinearRgba,
    danger: LinearRgba,
    armed: LinearRgba,
    sep: LinearRgba,
}

/// A line one pixel high: a block holds an empty line of text, and is as
/// high as that
fn rule(kit: &Kit, width: f32, color: LinearRgba) -> Element {
    Element::new(
        &kit.font,
        ElementContent::Poly {
            line_width: 1,
            poly: SizedPoly {
                poly: RULE,
                width: Dimension::Pixels(width),
                height: Dimension::Pixels(1.),
            },
        },
    )
    .colors(text_colors(color))
}

fn text_colors(c: LinearRgba) -> ElementColors {
    ElementColors {
        border: BorderColor::default(),
        bg: LinearRgba::TRANSPARENT.into(),
        text: c.into(),
    }
}

fn is_light(c: LinearRgba) -> bool {
    0.2126 * c.0 + 0.7152 * c.1 + 0.0722 * c.2 > 0.3
}

/// The argument of ssh that is the destination: the first that is no
/// option nor an option's value
fn ssh_destination(argv: &[String]) -> Option<String> {
    const WITH_VALUE: &str = "BbcDEeFIiJLlmOoPpQRSWw";
    let mut args = argv.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            return args.next().cloned();
        }
        if let Some(flags) = arg.strip_prefix('-') {
            for (i, c) in flags.char_indices() {
                if WITH_VALUE.contains(c) {
                    // -p 22, or -p22
                    if i + c.len_utf8() == flags.len() {
                        args.next();
                    }
                    break;
                }
            }
            continue;
        }
        return Some(arg.trim_start_matches("ssh://").to_string());
    }
    None
}

/// A title without the icon that format-tab-title puts in front of it: a
/// first word of one character that is no letter or digit
fn strip_icon(title: &str) -> String {
    let mut chars = title.chars();
    match (chars.next(), chars.next()) {
        (Some(c), Some(' ')) if !c.is_alphanumeric() => chars.as_str().trim_start().to_string(),
        _ => title.to_string(),
    }
}

/// A command line for the clipboard
fn shell_line(argv: &[String]) -> String {
    argv.iter()
        .enumerate()
        .map(|(i, arg)| {
            let arg = if i == 0 { base_name(arg) } else { arg.clone() };
            if arg.is_empty() || arg.chars().any(|c| " \t'\"$`\\!*?;&|<>()".contains(c)) {
                format!("'{}'", arg.replace('\'', "'\\''"))
            } else {
                arg
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn session_of(pane_id: PaneId) -> Option<Session> {
    let dir = std::env::var_os("WEZTERM_SESSION_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| config::HOME_DIR.join(".wezterm-session"));
    let file = dir
        .join("agents")
        .join(format!("{}-{}.json", std::process::id(), pane_id));
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    if value.get("tool")?.as_str()? != "claude" {
        return None;
    }
    Some(Session {
        id: value.get("session_id")?.as_str()?.to_string(),
        transcript: value
            .get("transcript")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

/// Opens a directory in the file manager
fn open_dir(dir: String) {
    #[cfg(windows)]
    let child = std::process::Command::new("explorer.exe").arg(&dir).spawn();
    #[cfg(target_os = "macos")]
    let child = std::process::Command::new("/usr/bin/open").arg(&dir).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let child = std::process::Command::new("xdg-open").arg(&dir).spawn();
    match child {
        // Waited for, so it doesn't stay a zombie until WezTerm quits
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => log::error!("opening {dir}: {err:#}"),
    }
}

fn status_label(status: &str) -> Option<&'static str> {
    match status {
        "working" => Some("正在執行"),
        "blocked" => Some("等你確認"),
        "done" => Some("已完成"),
        "error" => Some("出錯"),
        "idle" => Some("空閒"),
        _ => None,
    }
}

impl TabMenu {
    fn item(&self, level: Level, idx: usize) -> Option<&Item> {
        let rows = match level {
            Level::Main => &self.rows,
            Level::Sub => {
                let open = self.state.borrow().sub_open?;
                match self.rows.get(open) {
                    Some(Row::Item(item)) => &item.sub,
                    _ => return None,
                }
            }
        };
        match rows.get(idx) {
            Some(Row::Item(item)) => Some(item),
            _ => None,
        }
    }

    fn level_rows(&self, level: Level) -> &[Row] {
        match level {
            Level::Main => &self.rows,
            Level::Sub => {
                let open = self.state.borrow().sub_open;
                match open.and_then(|i| self.rows.get(i)) {
                    Some(Row::Item(item)) => &item.sub,
                    _ => &[],
                }
            }
        }
    }

    /// The next enabled item from `from`, `delta` rows on, wrapping
    fn step(&self, level: Level, from: Option<usize>, delta: isize) -> Option<usize> {
        let rows = self.level_rows(level);
        let n = rows.len() as isize;
        if n == 0 {
            return None;
        }
        let mut i = match from {
            Some(i) => i as isize,
            None if delta > 0 => -1,
            None => n,
        };
        for _ in 0..n {
            i = (i + delta).rem_euclid(n);
            if matches!(&rows[i as usize], Row::Item(item) if item.enabled) {
                return Some(i as usize);
            }
        }
        None
    }

    fn open_sub(&self, idx: usize, keys: bool) {
        let first = {
            let mut s = self.state.borrow_mut();
            s.sub_open = Some(idx);
            s.main = Some(idx);
            s.sub = None;
            s.keys_in_sub = keys;
            keys
        };
        if first {
            let next = self.step(Level::Sub, None, 1);
            self.state.borrow_mut().sub = next;
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<(Level, usize)> {
        let layout = self.layout.borrow();
        layout
            .rows
            .iter()
            .find(|(_, _, r)| x >= r.min_x() && x < r.max_x() && y >= r.min_y() && y < r.max_y())
            .map(|(level, idx, _)| (*level, *idx))
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        let layout = self.layout.borrow();
        [layout.main, layout.sub].iter().flatten().any(|r| {
            x >= r.min_x() && x < r.max_x() && y >= r.min_y() && y < r.max_y()
        })
    }

    /// The mouse moved: selects the row under it, if it is another row
    /// than before. Returns whether anything changed.
    fn mouse_moved(&self, hit: Option<(Level, usize)>) -> bool {
        let mut s = self.state.borrow_mut();
        if s.mouse_row == hit {
            return false;
        }
        s.mouse_row = hit;
        match hit {
            Some((Level::Main, idx)) => {
                drop(s);
                let has_sub = self
                    .item(Level::Main, idx)
                    .map_or(false, |i| i.enabled && !i.sub.is_empty());
                let mut s = self.state.borrow_mut();
                s.main = Some(idx);
                s.keys_in_sub = false;
                if has_sub {
                    if s.sub_open != Some(idx) {
                        s.sub_open = Some(idx);
                        s.sub = None;
                    }
                } else {
                    s.sub_open = None;
                    s.sub = None;
                }
            }
            Some((Level::Sub, idx)) => {
                s.sub = Some(idx);
                s.keys_in_sub = true;
            }
            None => return false,
        }
        true
    }

    fn measure(&self, term: &TermWindow, kit: &Kit, text: &str) -> f32 {
        if text.is_empty() {
            return 0.;
        }
        let mut widths = self.widths.borrow_mut();
        if widths.0 != term.shape_generation {
            *widths = (term.shape_generation, HashMap::new());
        }
        if let Some(w) = widths.1.get(text) {
            return *w;
        }
        let w = term.sidebar_measure(kit, text);
        widths.1.insert(text.to_string(), w);
        w
    }

    /// A key label such as Shift+Alt+→: in the monospace font every char
    /// is a cell, and one that isn't ASCII, as → is, two; shaping alone
    /// makes → narrower than the line of text it is laid out in
    fn keys_width(&self, term: &TermWindow, kit: &Kit, keys: &str) -> f32 {
        let cell = kit.font.metrics().cell_width.get() as f32;
        let cells: usize = keys.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
        self.measure(term, kit, keys).max(cells as f32 * cell)
    }

    /// The text, cut at the front to fit: a directory's end matters most
    fn fit_front(&self, term: &TermWindow, kit: &Kit, text: &str, width: f32) -> String {
        if self.measure(term, kit, text) <= width {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut lo, mut hi) = (1, chars.len());
        // The fewest characters to drop for "…" and the rest to fit
        while lo < hi {
            let mid = (lo + hi) / 2;
            let s: String = std::iter::once('…').chain(chars[mid..].iter().copied()).collect();
            if term.sidebar_measure(kit, &s) <= width {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        std::iter::once('…').chain(chars[lo.min(chars.len())..].iter().copied()).collect()
    }

    fn palette(kit: &Kit) -> Palette {
        let c = &kit.colors;
        let light = is_light(c.bg);
        let toward = if light {
            LinearRgba(0., 0., 0., 1.)
        } else {
            LinearRgba(1., 1., 1., 1.)
        };
        let bg = if light {
            mix(c.bg, toward, 0.0)
        } else {
            mix(c.bg, c.text, 0.06)
        };
        let danger = if light { c.ansi[1] } else { c.ansi[9] };
        Palette {
            bg,
            edge: mix(bg, c.text, 0.22),
            text: mix(c.text, toward, 0.45),
            dim: mix(bg, c.text, 0.68),
            hover: mix(bg, c.text, 0.12),
            danger,
            armed: mix(bg, danger, 0.22),
            sep: mix(bg, c.text, 0.14),
        }
    }

    fn row_width(&self, term: &TermWindow, kit: &Kit, item: &Item) -> f32 {
        let mut w = kit.px(10.) + kit.px(ICON) + kit.px(10.) + self.measure(term, kit, &item.label);
        if let Some(confirm) = &item.confirm {
            w = w.max(
                kit.px(10.) + kit.px(ICON) + kit.px(10.) + self.measure(term, kit, confirm),
            );
        }
        if !item.hint.is_empty() {
            w += kit.px(10.) + self.measure(term, kit, &item.hint);
        }
        if !item.keys.is_empty() {
            w += kit.px(28.) + self.keys_width(term, kit, &item.keys);
        } else if !item.sub.is_empty() {
            w += kit.px(28.) + kit.px(12.);
        }
        w + kit.px(12.)
    }

    fn rows_height(kit: &Kit, rows: &[Row]) -> f32 {
        rows.iter()
            .map(|r| match r {
                Row::Group(_) => kit.px(GROUP),
                Row::Sep => kit.px(SEP),
                Row::Item(_) => kit.px(ROW),
            })
            .sum()
    }

    fn panel(
        term: &TermWindow,
        kit: &Kit,
        pal: &Palette,
        rect: RectF,
        out: &mut Vec<ComputedElement>,
    ) -> anyhow::Result<()> {
        let radius = kit.px(8.);
        out.push(kit.layout(term, &field::rounded(kit, &rect, pal.edge, radius), rect)?);
        let inner = euclid::rect(
            rect.min_x() + 1.,
            rect.min_y() + 1.,
            rect.width() - 2.,
            rect.height() - 2.,
        );
        out.push(kit.layout(
            term,
            &field::rounded(kit, &inner, pal.bg, radius - 1.),
            inner,
        )?);
        Ok(())
    }

    fn text(
        term: &TermWindow,
        kit: &Kit,
        text: &str,
        color: LinearRgba,
        x: f32,
        y: f32,
        width: f32,
    ) -> anyhow::Result<ComputedElement> {
        let mut element = Element::new(&kit.font, ElementContent::Text(text.to_string()))
            .max_width(Some(Dimension::Pixels(width.max(0.))))
            .colors(text_colors(color));
        element.ellipsis = true;
        kit.layout(
            term,
            &element,
            euclid::rect(x, y, width.max(0.) + kit.px(2.), kit.cell_height()),
        )
    }

    /// Lays out the rows of one level from y, in a panel `x`..`x + width`
    #[allow(clippy::too_many_arguments)]
    fn draw_rows(
        &self,
        term: &TermWindow,
        kit: &Kit,
        pal: &Palette,
        level: Level,
        rows: &[Row],
        x: f32,
        mut y: f32,
        width: f32,
        out: &mut Vec<ComputedElement>,
        hits: &mut Vec<(Level, usize, RectF)>,
    ) -> anyhow::Result<()> {
        let state = self.state.borrow();
        let selected = match level {
            Level::Main => state.main,
            Level::Sub => state.sub,
        };
        let cell = kit.cell_height();
        for (idx, row) in rows.iter().enumerate() {
            match row {
                Row::Group(label) => {
                    let h = kit.px(GROUP);
                    let ty = y + h - cell - kit.px(1.);
                    out.push(Self::text(
                        term,
                        kit,
                        label,
                        pal.dim,
                        x + kit.px(10.),
                        ty,
                        width - kit.px(20.),
                    )?);
                    y += h;
                }
                Row::Sep => {
                    let h = kit.px(SEP);
                    let line = euclid::rect(
                        x + kit.px(4.),
                        y + (h / 2.).floor(),
                        width - kit.px(8.),
                        1.,
                    );
                    out.push(kit.layout(term, &rule(kit, line.width(), pal.sep), line)?);
                    y += h;
                }
                Row::Item(item) => {
                    let h = kit.px(ROW);
                    let rect = euclid::rect(x, y, width, h);
                    hits.push((level, idx, rect));
                    let armed = state.armed == Some((level, idx));
                    let is_selected = selected == Some(idx) && item.enabled;
                    let open = level == Level::Main && state.sub_open == Some(idx);
                    if armed || is_selected || open {
                        let bg = if armed { pal.armed } else { pal.hover };
                        out.push(kit.layout(
                            term,
                            &field::rounded(kit, &rect, bg, kit.px(6.)),
                            rect,
                        )?);
                    }
                    let color = if !item.enabled {
                        mix(pal.bg, pal.dim, 0.55)
                    } else if armed || (item.danger && is_selected) {
                        pal.danger
                    } else {
                        pal.text
                    };
                    let icon_color = if !item.enabled {
                        color
                    } else if armed || (item.danger && is_selected) {
                        pal.danger
                    } else {
                        pal.dim
                    };
                    let icon = kit.px(ICON);
                    let ix = x + kit.px(10.);
                    let icon_rect = euclid::rect(ix, y + ((h - icon) / 2.).round(), icon, icon);
                    out.push(kit.layout(term, &kit.icon(item.icon, icon, icon_color), icon_rect)?);

                    let ty = y + ((h - cell) / 2.).floor();
                    let lx = icon_rect.max_x() + kit.px(10.);
                    let right = x + width - kit.px(12.);
                    let mut tail = right;
                    if !item.keys.is_empty() {
                        let kw = self.keys_width(term, kit, &item.keys);
                        out.push(Self::text(term, kit, &item.keys, pal.dim, right - kw, ty, kw)?);
                        tail = right - kw - kit.px(16.);
                    } else if !item.sub.is_empty() {
                        let cw = kit.px(12.);
                        let chevron = euclid::rect(right - cw, y + ((h - cw) / 2.).round(), cw, cw);
                        out.push(kit.layout(
                            term,
                            &kit.icon(CHEVRON_RIGHT, cw, pal.dim),
                            chevron,
                        )?);
                        tail = chevron.min_x() - kit.px(12.);
                    }
                    let label = match (&item.confirm, armed) {
                        (Some(confirm), true) => confirm.as_str(),
                        _ => item.label.as_str(),
                    };
                    let lw = self.measure(term, kit, label).min(tail - lx);
                    out.push(Self::text(term, kit, label, color, lx, ty, lw)?);
                    if !item.hint.is_empty() && !armed {
                        let hx = lx + lw + kit.px(10.);
                        let hint_color = if item.enabled {
                            pal.dim
                        } else {
                            mix(pal.bg, pal.dim, 0.55)
                        };
                        out.push(Self::text(
                            term,
                            kit,
                            &item.hint,
                            hint_color,
                            hx,
                            ty,
                            (tail - hx).max(0.),
                        )?);
                    }
                    y += h;
                }
            }
        }
        Ok(())
    }

    fn compute(&self, term: &mut TermWindow) -> anyhow::Result<Vec<ComputedElement>> {
        let font = term.fonts.sidebar_font()?;
        let metrics = RenderMetrics::with_font_metrics(&font.metrics());
        let colors = term.file_sidebar_colors();
        let scale = ui_scale(&term.config, term.dimensions.dpi);
        let kit = Kit {
            font,
            metrics,
            colors,
            scale,
            zindex: 100,
            line_width: (1.3 * scale).round().max(1.) as isize,
        };
        let pal = Self::palette(&kit);
        let term = &*term;
        let info = &self.info;
        let cell = kit.cell_height();
        let win_w = term.dimensions.pixel_width as f32;
        let win_h = term.dimensions.pixel_height as f32;
        let pad = kit.px(PAD);

        // ---- Width: the widest row, or the card's title and status
        let mut width = kit.px(MIN_WIDTH);
        for row in &self.rows {
            if let Row::Item(item) = row {
                width = width.max(self.row_width(term, &kit, item));
            }
        }
        let status = info.status.as_deref().and_then(status_label);
        let pill_w = status.map_or(0., |s| self.measure(term, &kit, s) + kit.px(16.));
        let card_text_x = kit.px(8.) + kit.px(TILE) + kit.px(12.);
        width = width
            .max(card_text_x + self.measure(term, &kit, &info.title) + kit.px(8.) + pill_w + kit.px(12.))
            .min(kit.px(MAX_WIDTH))
            .min(win_w - kit.px(8.) - 2. * pad);
        let panel_w = width + 2. * pad;

        let card_h = (kit.px(8.) * 2. + cell * 2. + kit.px(2.)).max(kit.px(TILE) + kit.px(16.));
        let panel_h = pad * 2. + card_h + kit.px(SEP) + Self::rows_height(&kit, &self.rows);

        let x = self.anchor.0.min(win_w - panel_w - kit.px(4.)).max(kit.px(4.));
        let mut y = self.anchor.1 + kit.px(4.);
        if y + panel_h > win_h - kit.px(4.) {
            y = (win_h - panel_h - kit.px(4.)).max(kit.px(4.));
        }
        let main = euclid::rect(x, y, panel_w, panel_h);

        let mut out = vec![];
        let mut hits = vec![];
        Self::panel(term, &kit, &pal, main, &mut out)?;

        // ---- The card
        let cx = x + pad;
        let cy = y + pad;
        let (tile_poly, tint) = match info.kind {
            Kind::Claude => (AI_VIEW, LinearRgba::with_srgba(0xd9, 0x77, 0x57, 0xff)),
            Kind::Ssh => (HOSTS_VIEW, kit.colors.ansi[14]),
            Kind::Program => (TERMINAL, kit.colors.ansi[11]),
            Kind::Shell => (TERMINAL, pal.text),
        };
        let tile = kit.px(TILE);
        let tile_rect = euclid::rect(
            cx + kit.px(8.),
            cy + ((card_h - tile) / 2.).round(),
            tile,
            tile,
        );
        out.push(kit.layout(
            term,
            &field::rounded(&kit, &tile_rect, mix(pal.bg, tint, 0.2), kit.px(8.)),
            tile_rect,
        )?);
        let glyph = kit.px(20.);
        let glyph_rect = euclid::rect(
            tile_rect.min_x() + ((tile - glyph) / 2.).round(),
            tile_rect.min_y() + ((tile - glyph) / 2.).round(),
            glyph,
            glyph,
        );
        out.push(kit.layout(term, &kit.icon(tile_poly, glyph, tint), glyph_rect)?);

        let tx = cx + card_text_x;
        let text_w = x + panel_w - pad - kit.px(10.) - tx;
        let line1 = cy + ((card_h - cell * 2. - kit.px(2.)) / 2.).floor();
        let title_w = self
            .measure(term, &kit, &info.title)
            .min(text_w - if pill_w > 0. { pill_w + kit.px(8.) } else { 0. });
        out.push(Self::text(term, &kit, &info.title, pal.text, tx, line1, title_w)?);
        if let Some(label) = status {
            let color = match info.status.as_deref() {
                Some("working") => kit.colors.accent,
                Some("blocked") => kit.colors.ansi[11],
                Some("done") => kit.colors.ansi[10],
                Some("error") => pal.danger,
                _ => pal.dim,
            };
            let pill = euclid::rect(tx + title_w + kit.px(8.), line1, pill_w, cell);
            out.push(kit.layout(
                term,
                &field::rounded(&kit, &pill, mix(pal.bg, color, 0.18), (cell / 2.).floor()),
                pill,
            )?);
            out.push(Self::text(
                term,
                &kit,
                label,
                color,
                pill.min_x() + kit.px(8.),
                line1,
                pill_w - kit.px(16.),
            )?);
        }
        let place = match (&info.ssh, &info.cwd) {
            (Some(ssh), _) => ssh.target.clone(),
            (None, Some(cwd)) => cwd.clone(),
            (None, None) if !info.program.is_empty() => format!("執行 {}", info.program),
            _ => String::new(),
        };
        let place = self.fit_front(term, &kit, &place, text_w);
        out.push(Self::text(
            term,
            &kit,
            &place,
            pal.dim,
            tx,
            line1 + cell + kit.px(2.),
            text_w,
        )?);

        // ---- The rows
        let sep_y = cy + card_h;
        let line = euclid::rect(
            x + pad + kit.px(4.),
            sep_y + (kit.px(SEP) / 2.).floor(),
            width - kit.px(8.),
            1.,
        );
        out.push(kit.layout(term, &rule(&kit, line.width(), pal.sep), line)?);
        let rows_y = sep_y + kit.px(SEP);
        self.draw_rows(
            term, &kit, &pal, Level::Main, &self.rows, x + pad, rows_y, width, &mut out, &mut hits,
        )?;

        // ---- The submenu, beside its row
        let mut sub_rect = None;
        let open = self.state.borrow().sub_open;
        if let Some(open) = open {
            let sub_rows = self.level_rows(Level::Sub).to_vec();
            let row_rect = hits
                .iter()
                .find(|(level, idx, _)| *level == Level::Main && *idx == open)
                .map(|(_, _, r)| *r);
            if let (Some(row_rect), false) = (row_rect, sub_rows.is_empty()) {
                let mut sw = kit.px(200.);
                for row in &sub_rows {
                    if let Row::Item(item) = row {
                        sw = sw.max(self.row_width(term, &kit, item));
                    }
                }
                let sw = sw.min(kit.px(MAX_WIDTH));
                let sub_w = sw + 2. * pad;
                let sub_h = 2. * pad + Self::rows_height(&kit, &sub_rows);
                let mut sx = main.max_x() + kit.px(2.);
                if sx + sub_w > win_w - kit.px(4.) {
                    sx = (main.min_x() - sub_w - kit.px(2.)).max(kit.px(4.));
                }
                let mut sy = row_rect.min_y() - pad;
                if sy + sub_h > win_h - kit.px(4.) {
                    sy = (win_h - sub_h - kit.px(4.)).max(kit.px(4.));
                }
                let rect = euclid::rect(sx, sy, sub_w, sub_h);
                Self::panel(term, &kit, &pal, rect, &mut out)?;
                self.draw_rows(
                    term, &kit, &pal, Level::Sub, &sub_rows, sx + pad, sy + pad, sw, &mut out,
                    &mut hits,
                )?;
                sub_rect = Some(rect);
            }
        }

        *self.layout.borrow_mut() = Layout {
            main: Some(main),
            sub: sub_rect,
            rows: hits,
        };
        Ok(out)
    }

    /// An item was clicked, or Enter was pressed on it
    fn activate(&self, term: &mut TermWindow, level: Level, idx: usize) {
        let item = match self.item(level, idx) {
            Some(item) if item.enabled => item.clone(),
            _ => return,
        };
        if level == Level::Main && !item.sub.is_empty() {
            self.open_sub(idx, true);
            term.invalidate_modal();
            return;
        }
        if item.confirm.is_some() {
            let mut s = self.state.borrow_mut();
            if s.armed != Some((level, idx)) {
                s.armed = Some((level, idx));
                drop(s);
                term.invalidate_modal();
                return;
            }
        }
        if let Some(act) = item.act {
            term.cancel_modal();
            term.tab_menu_run(&self.info, act);
        }
    }
}

impl Modal for TabMenu {
    fn mouse_event(
        &self,
        _event: wezterm_term::MouseEvent,
        _term_window: &mut TermWindow,
    ) -> anyhow::Result<()> {
        // The window's events come to tab_menu_mouse_event()
        Ok(())
    }

    fn key_down(
        &self,
        key: KeyCode,
        mods: KeyModifiers,
        term: &mut TermWindow,
    ) -> anyhow::Result<bool> {
        let level = if self.state.borrow().keys_in_sub && self.state.borrow().sub_open.is_some() {
            Level::Sub
        } else {
            Level::Main
        };
        let current = {
            let s = self.state.borrow();
            match level {
                Level::Main => s.main,
                Level::Sub => s.sub,
            }
        };
        let set = |idx: Option<usize>| {
            let mut s = self.state.borrow_mut();
            match level {
                Level::Main => {
                    s.main = idx;
                    if s.sub_open != idx {
                        s.sub_open = None;
                        s.sub = None;
                    }
                }
                Level::Sub => s.sub = idx,
            }
        };
        match (key, mods) {
            (KeyCode::Escape, _) | (KeyCode::LeftArrow, KeyModifiers::NONE)
                if level == Level::Sub =>
            {
                let mut s = self.state.borrow_mut();
                s.keys_in_sub = false;
                s.sub = None;
                s.sub_open = None;
            }
            (KeyCode::Escape, _) => {
                term.cancel_modal();
                return Ok(true);
            }
            (KeyCode::DownArrow, KeyModifiers::NONE) | (KeyCode::Tab, KeyModifiers::NONE) => {
                set(self.step(level, current, 1))
            }
            (KeyCode::UpArrow, KeyModifiers::NONE) | (KeyCode::Tab, KeyModifiers::SHIFT) => {
                set(self.step(level, current, -1))
            }
            (KeyCode::Home | KeyCode::PageUp, KeyModifiers::NONE) => {
                set(self.step(level, None, 1))
            }
            (KeyCode::End | KeyCode::PageDown, KeyModifiers::NONE) => {
                set(self.step(level, None, -1))
            }
            (KeyCode::RightArrow, KeyModifiers::NONE) => {
                if let (Level::Main, Some(idx)) = (level, current) {
                    if self
                        .item(Level::Main, idx)
                        .map_or(false, |i| i.enabled && !i.sub.is_empty())
                    {
                        self.open_sub(idx, true);
                    }
                }
            }
            (KeyCode::Enter | KeyCode::Char(' '), KeyModifiers::NONE) => {
                if let Some(idx) = current {
                    self.activate(term, level, idx);
                }
                return Ok(true);
            }
            (_, mods)
                if mods.intersects(
                    KeyModifiers::CTRL | KeyModifiers::ALT | KeyModifiers::SUPER,
                ) =>
            {
                // A key binding: the menu goes, the binding works
                term.cancel_modal();
                return Ok(false);
            }
            // Other keys do nothing, and don't reach the pane
            _ => return Ok(true),
        }
        term.invalidate_modal();
        Ok(true)
    }

    fn computed_element(
        &self,
        term_window: &mut TermWindow,
    ) -> anyhow::Result<Ref<'_, [ComputedElement]>> {
        if self.element.borrow().is_none() {
            let element = self.compute(term_window)?;
            self.element.borrow_mut().replace(element);
        }
        Ok(Ref::map(self.element.borrow(), |v| {
            v.as_ref().unwrap().as_slice()
        }))
    }

    fn reconfigure(&self, _term_window: &mut TermWindow) {
        self.element.borrow_mut().take();
    }
}

impl TermWindow {
    fn tab_menu(&self) -> Option<Rc<TabMenu>> {
        self.get_modal()
            .and_then(|modal| modal.downcast_rc::<TabMenu>().ok())
    }

    /// Takes the menu down, if it is up, as when the window loses the focus
    pub(crate) fn close_tab_menu(&self) {
        if self.tab_menu().is_some() {
            self.cancel_modal();
        }
    }

    /// The right button went down on the tab at tab_idx
    pub(crate) fn open_tab_menu(&mut self, tab_idx: usize, event: &MouseEvent) {
        let info = match self.tab_menu_info(tab_idx) {
            Some(info) => info,
            None => return,
        };
        let rows = self.tab_menu_rows(&info, tab_idx);
        let menu = TabMenu {
            info,
            rows,
            anchor: (event.coords.x as f32, event.coords.y as f32),
            state: RefCell::new(State {
                // The arrow keys start from the top; the mouse resting
                // where it opened the menu selects nothing
                mouse_row: None,
                ..State::default()
            }),
            layout: RefCell::new(Layout::default()),
            element: RefCell::new(None),
            widths: RefCell::new((self.shape_generation, HashMap::new())),
        };
        self.set_modal(Rc::new(menu));
    }

    /// Every mouse event goes here first while the menu is up. Returns
    /// whether the menu took it.
    pub(crate) fn tab_menu_mouse_event(
        &mut self,
        event: &MouseEvent,
        context: &dyn WindowOps,
    ) -> bool {
        let menu = match self.tab_menu() {
            Some(menu) => menu,
            None => return false,
        };
        let (x, y) = (event.coords.x as f32, event.coords.y as f32);
        let hit = menu.hit(x, y);
        let inside = menu.contains(x, y);
        match &event.kind {
            WMEK::Move => {
                if inside {
                    context.set_cursor(Some(CursorIcon::Default));
                }
                if inside && menu.mouse_moved(hit) {
                    self.invalidate_modal();
                }
                // Over the rest of the window, nothing reacts to the mouse
                true
            }
            WMEK::Press(press) => {
                if inside {
                    if *press == MousePress::Left {
                        menu.state.borrow_mut().pressed = hit;
                    }
                    return true;
                }
                // A click elsewhere takes the menu down. Over the tab bar
                // it goes on to the tab bar, so that a right click on
                // another tab opens its menu, and a left click selects it;
                // over the terminal it does nothing more.
                self.cancel_modal();
                let over_tab_bar = self.ui_items.iter().rev().any(|item| {
                    item.hit_test(event.coords.x, event.coords.y)
                        && matches!(
                            item.item_type,
                            crate::termwindow::UIItemType::TabBar(_)
                                | crate::termwindow::UIItemType::CloseTab(_)
                        )
                });
                !over_tab_bar
            }
            WMEK::Release(MousePress::Left) => {
                let pressed = menu.state.borrow_mut().pressed.take();
                if let (Some(pressed), Some(hit)) = (pressed, hit) {
                    if pressed == hit {
                        menu.activate(self, hit.0, hit.1);
                    }
                }
                true
            }
            _ => true,
        }
    }

    /// The key binding of an action, as the command palette shows it
    fn tab_menu_keys(&self, action: &KeyAssignment) -> String {
        let rendering = self.config.ui_key_cap_rendering;
        let mut keys: Vec<(bool, String)> = self
            .input_map
            .locate_app_wide_key_assignment(action)
            .into_iter()
            .map(|(keycode, mods)| {
                let mut s = mods.to_string_with_separator(::window::ModifierToStringArgs {
                    separator: "+",
                    want_none: false,
                    ui_key_cap_rendering: Some(rendering),
                });
                if !s.is_empty() {
                    s.push('+');
                }
                // phys:B shows as b; a key cap reads B
                let key = crate::inputmap::ui_key(&keycode, rendering);
                if key.chars().count() == 1 {
                    s.push_str(&key.to_uppercase());
                } else {
                    s.push_str(&key);
                }
                // The command key on macOS; elsewhere not the Windows key
                let other = mods.contains(::window::Modifiers::SUPER) != cfg!(target_os = "macos");
                (other, s)
            })
            .collect();
        // The bindings come in no set order: the shortest label, every time
        keys.sort_by(|a, b| (a.0, a.1.len(), &a.1).cmp(&(b.0, b.1.len(), &b.1)));
        keys.dedup_by(|a, b| a.1 == b.1);
        keys.into_iter().next().map(|(_, s)| s).unwrap_or_default()
    }

    fn tab_menu_info(&self, tab_idx: usize) -> Option<Info> {
        let mux = Mux::get();
        let tab = Arc::clone(mux.get_window(self.mux_window_id)?.get_tab_at_idx(tab_idx)?);
        let pane = tab.get_active_pane()?;
        let pane_id = pane.pane_id();
        let process = pane.get_foreground_process_info(CachePolicy::AllowStale);
        let base = process
            .as_ref()
            .map(|p| {
                if p.name.is_empty() {
                    base_name(p.argv.first().map(String::as_str).unwrap_or(""))
                } else {
                    base_name(&p.name)
                }
            })
            .unwrap_or_default();
        let base = if base.is_empty() {
            pane.get_foreground_process_name(CachePolicy::AllowStale)
                .map(|n| base_name(&n))
                .unwrap_or_default()
        } else {
            base
        };
        let status = pane
            .copy_user_vars()
            .get("program_status")
            .filter(|s| !s.is_empty())
            .cloned();
        let session = session_of(pane_id);
        let host = super::hosts::connected_host(pane_id);

        let ssh_argv = process
            .as_ref()
            .filter(|_| base.starts_with("ssh"))
            .map(|p| {
                let mut argv = p.argv.clone();
                if let Some(first) = argv.first_mut() {
                    if !p.executable.as_os_str().is_empty() {
                        *first = p.executable.to_string_lossy().to_string();
                    }
                }
                argv
            });
        let ssh = match (&host, &ssh_argv) {
            (Some(h), argv) => {
                let target = if h.user.is_empty() {
                    h.address.clone()
                } else {
                    format!("{}@{}", h.user, h.address)
                };
                Some(Ssh {
                    argv: argv.clone().unwrap_or_default(),
                    target: format!("{} · {target}", h.name),
                })
            }
            (None, Some(argv)) => ssh_destination(argv).map(|target| Ssh {
                argv: argv.clone(),
                target,
            }),
            (None, None) => None,
        };

        let is_shell = base.is_empty() || SHELLS.contains(&base.as_str()) || base == "wsl";
        let kind = if ssh.is_some() {
            Kind::Ssh
        } else if base.starts_with("claude")
            || (session.is_some() && (status.is_some() || !is_shell))
        {
            Kind::Claude
        } else if is_shell {
            Kind::Shell
        } else {
            Kind::Program
        };

        let cwd = if kind == Kind::Ssh {
            None
        } else {
            pane.get_current_working_dir(CachePolicy::AllowStale)
                .filter(|url| {
                    // OSC 7 from a remote shell names its host
                    url.host_str().map_or(true, |h| {
                        h.is_empty()
                            || h == "localhost"
                            || hostname::get()
                                .map(|me| me.to_string_lossy().eq_ignore_ascii_case(h))
                                .unwrap_or(false)
                    })
                })
                .map(|url| {
                    let mut path = percent_decode(url.path());
                    if cfg!(windows) {
                        if path.len() > 2 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':'
                        {
                            path.remove(0);
                        }
                        path = path.replace('/', "\\");
                    }
                    // D:\build\ becomes D:\build; D:\ and / stay as they are
                    while path.len() > 3 && (path.ends_with('\\') || path.ends_with('/')) {
                        path.pop();
                    }
                    path
                })
                .filter(|p| !p.is_empty())
        };

        // As the tab bar shows it (format-tab-title), without the icon in
        // front: the card has its own
        let shown = self
            .tab_bar
            .items()
            .iter()
            .find(|e| matches!(e.item, crate::tabbar::TabBarItem::Tab { tab_idx: i, .. } if i == tab_idx))
            .map(|e| strip_icon(e.title.as_str().trim()))
            .filter(|t| !t.is_empty());
        let title = shown.unwrap_or_else(|| {
            let t = tab.get_title();
            if t.is_empty() {
                pane.get_title()
            } else {
                t
            }
        });

        Some(Info {
            tab_id: tab.tab_id(),
            pane_id,
            kind,
            title,
            program: if is_shell { String::new() } else { base },
            status,
            cwd,
            ssh,
            host: host.map(|h| (h.id, h.group)),
            session: if kind == Kind::Claude { session } else { None },
        })
    }

    fn tab_menu_rows(&self, info: &Info, tab_idx: usize) -> Vec<Row> {
        let mux = Mux::get();
        let tab_ids: Vec<TabId> = mux
            .get_window(self.mux_window_id)
            .map(|w| w.iter_tabs().map(|t| t.tab_id()).collect())
            .unwrap_or_default();
        let count = tab_ids.len();
        let sidebar = self.config.file_sidebar;
        let mut rows = vec![];

        // ---- What this tab is
        let has_dir = info.cwd.is_some();
        let dir_items = |rows: &mut Vec<Row>, files: bool| {
            rows.push(Row::Item(
                Item::new("開啟所在資料夾", FILES_VIEW, Act::OpenDir).enabled(has_dir),
            ));
            if files && sidebar {
                rows.push(Row::Item(
                    Item::new("在側邊欄顯示檔案", TAB_SIDEBAR, Act::ShowFiles)
                        .keys(self.tab_menu_keys(&KeyAssignment::ToggleFileSidebar))
                        .enabled(has_dir),
                ));
            }
            rows.push(Row::Item(
                Item::new("複製目錄路徑", MENU_LINK, Act::CopyDir).enabled(has_dir),
            ));
        };
        match info.kind {
            Kind::Claude => {
                rows.push(Row::Group("Claude Code".to_string()));
                let session = info.session.as_ref();
                rows.push(Row::Item(
                    Item::new("複製會話恢復命令", MENU_KEY, Act::CopyResume)
                        .hint("claude --resume")
                        .enabled(session.is_some()),
                ));
                rows.push(Row::Item(
                    Item::new("開啟會話記錄所在資料夾", MENU_HISTORY, Act::RevealTranscript)
                        .enabled(session.map_or(false, |s| !s.transcript.is_empty())),
                ));
                rows.push(Row::Item(
                    Item::new("開啟所在資料夾", FILES_VIEW, Act::OpenDir).enabled(has_dir),
                ));
            }
            Kind::Ssh => {
                rows.push(Row::Group("SSH".to_string()));
                let ssh = info.ssh.as_ref();
                rows.push(Row::Item(
                    Item::new("複製 ssh 命令", COPY, Act::CopySsh)
                        .enabled(ssh.map_or(false, |s| !s.argv.is_empty())),
                ));
                rows.push(Row::Item(Item::new("複製主機地址", MENU_LINK, Act::CopyHost)));
                if sidebar {
                    rows.push(Row::Item(Item::new(
                        "在側邊欄主機裡顯示",
                        HOSTS_VIEW,
                        Act::ShowHosts,
                    )));
                }
            }
            Kind::Program => {
                rows.push(Row::Group(info.program.clone()));
                rows.push(Row::Item(
                    Item::new("中斷程式", STOP, Act::Interrupt).hint("Ctrl+C"),
                ));
                dir_items(&mut rows, false);
            }
            Kind::Shell => {
                rows.push(Row::Group("目錄".to_string()));
                dir_items(&mut rows, true);
            }
        }

        // ---- What any tab has
        rows.push(Row::Group("標籤".to_string()));
        let dup_hint = match info.kind {
            Kind::Ssh => "再連一次",
            _ if has_dir => "同一目錄",
            _ => "",
        };
        rows.push(Row::Item(
            Item::new("複製標籤", COPY, Act::Duplicate).hint(dup_hint),
        ));
        rows.push(Row::Item(Item::new("重新命名…", MENU_RENAME, Act::Rename)));

        let split = |direction: PaneDirection| {
            KeyAssignment::SplitPane(SplitPane {
                direction,
                size: SplitSize::Percent(50),
                command: SpawnCommand::default(),
                top_level: false,
            })
        };
        rows.push(Row::Item(Item::submenu(
            "分屏",
            SPLIT,
            vec![
                Row::Item(
                    Item::new("左右分屏", SPLIT, Act::Split(PaneDirection::Right))
                        .keys(self.tab_menu_keys(&split(PaneDirection::Right))),
                ),
                Row::Item(
                    Item::new("上下分屏", MENU_SPLIT_DOWN, Act::Split(PaneDirection::Down))
                        .keys(self.tab_menu_keys(&split(PaneDirection::Down))),
                ),
            ],
        )));

        let mut windows = vec![
            Row::Item(Item::new(
                "在新視窗中複製",
                MENU_WINDOW_NEW,
                Act::DuplicateInNewWindow,
            )),
            Row::Item(
                Item::new("移到新視窗", MENU_WINDOW_MOVE, Act::MoveToNewWindow)
                    .hint(if count < 2 { "只有這一個標籤" } else { "" })
                    .enabled(count >= 2),
            ),
        ];
        let workspace = mux.active_workspace();
        let others: Vec<MuxWindowId> = mux
            .iter_windows_in_workspace(&workspace)
            .into_iter()
            .filter(|id| *id != self.mux_window_id)
            .collect();
        if !others.is_empty() {
            windows.push(Row::Group("移到視窗".to_string()));
        }
        for id in others {
            let (title, n) = match mux.get_window(id) {
                Some(w) => {
                    let title = w
                        .get_active_tab()
                        .map(|t| {
                            let title = t.get_title();
                            if title.is_empty() {
                                t.get_active_pane().map(|p| p.get_title()).unwrap_or_default()
                            } else {
                                title
                            }
                        })
                        .unwrap_or_default();
                    (title, w.count_tabs())
                }
                None => continue,
            };
            windows.push(Row::Item(
                Item::new(&title, MENU_WINDOW, Act::MoveToWindow(id))
                    .hint(&format!("{n} 個標籤")),
            ));
        }
        rows.push(Row::Item(Item::submenu("視窗", MENU_WINDOW, windows)));
        rows.push(Row::Item(
            Item::new("所有標籤…", MENU_TABS, Act::Navigator)
                .keys(self.tab_menu_keys(&KeyAssignment::ShowTabNavigator)),
        ));

        // ---- Closing
        rows.push(Row::Sep);
        let busy = |ids: &[TabId]| -> usize {
            ids.iter()
                .filter(|id| {
                    mux.get_tab(**id)
                        .map_or(false, |t| !t.can_close_without_prompting(CloseReason::Tab))
                })
                .count()
        };
        let this = vec![info.tab_id];
        let close_confirm = (busy(&this) > 0).then(|| {
            let why = match info.status.as_deref() {
                Some("working") => "程式正在執行",
                Some("blocked") => "程式在等你確認",
                _ => "有程式在執行",
            };
            format!("再點一次關閉（{why}）")
        });
        rows.push(Row::Item(
            Item::new("關閉標籤", DISMISS, Act::Close(this))
                .danger()
                .confirm(close_confirm),
        ));
        let many = |label: &str, ids: Vec<TabId>| {
            let n = busy(&ids);
            let confirm = (n > 0)
                .then(|| format!("再點一次：關閉 {} 個，{n} 個有程式在執行", ids.len()));
            Item::new(label, MENU_CLOSE_MANY, Act::Close(ids.clone()))
                .enabled(!ids.is_empty())
                .danger()
                .confirm(confirm)
        };
        let others: Vec<TabId> = tab_ids
            .iter()
            .copied()
            .filter(|id| *id != info.tab_id)
            .collect();
        let right: Vec<TabId> = tab_ids.iter().skip(tab_idx + 1).copied().collect();
        rows.push(Row::Item(many("關閉其他標籤", others)));
        rows.push(Row::Item(many("關閉右側標籤", right)));
        rows
    }

    /// Activates the tab of the menu; false if it went away meanwhile
    fn tab_menu_activate(&mut self, tab_id: TabId) -> Option<usize> {
        let idx = Mux::get()
            .get_window(self.mux_window_id)?
            .get_tab_idx_for_id(tab_id)?;
        self.activate_tab(idx as isize).ok()?;
        Some(idx)
    }

    fn tab_menu_run(&mut self, info: &Info, act: Act) {
        let mux = Mux::get();
        let copy = |term: &TermWindow, text: String| {
            term.copy_to_clipboard(ClipboardCopyDestination::Clipboard, text);
        };
        match act {
            Act::CopyResume => {
                if let Some(s) = &info.session {
                    // Claude Code keeps sessions by directory: resume from it
                    let line = match &info.cwd {
                        Some(dir) => format!(
                            "cd '{}' && claude --resume {}",
                            dir.replace('\'', "'\\''"),
                            s.id
                        ),
                        None => format!("claude --resume {}", s.id),
                    };
                    copy(self, line);
                }
            }
            Act::RevealTranscript => {
                if let Some(s) = &info.session {
                    super::reveal(PathBuf::from(&s.transcript));
                }
            }
            Act::OpenDir => {
                if let Some(dir) = &info.cwd {
                    open_dir(dir.clone());
                }
            }
            Act::CopyDir => {
                if let Some(dir) = &info.cwd {
                    copy(self, dir.clone());
                }
            }
            Act::ShowFiles => {
                if self.tab_menu_activate(info.tab_id).is_some() {
                    self.show_file_sidebar_view(SidebarView::Files, false);
                }
            }
            Act::CopySsh => {
                if let Some(ssh) = &info.ssh {
                    copy(self, shell_line(&ssh.argv));
                }
            }
            Act::CopyHost => {
                if let Some(ssh) = &info.ssh {
                    let target = ssh.target.rsplit(" · ").next().unwrap_or(&ssh.target);
                    copy(self, target.to_string());
                }
            }
            Act::ShowHosts => {
                if self.tab_menu_activate(info.tab_id).is_some() {
                    if let Some((id, group)) = &info.host {
                        self.file_sidebar.hosts.list.reveal(id, group);
                    }
                    self.show_file_sidebar_view(SidebarView::Hosts, false);
                }
            }
            Act::Interrupt => {
                if let Some(pane) = mux.get_pane(info.pane_id) {
                    if let Err(err) = pane.key_down(KeyCode::Char('c'), KeyModifiers::CTRL) {
                        log::error!("sending Ctrl+C: {err:#}");
                    }
                }
            }
            Act::Duplicate => self.tab_menu_duplicate(info, false),
            Act::DuplicateInNewWindow => self.tab_menu_duplicate(info, true),
            Act::Rename => {
                if self.tab_menu_activate(info.tab_id).is_none() {
                    return;
                }
                let tab = match mux.get_tab(info.tab_id) {
                    Some(tab) => tab,
                    None => return,
                };
                let title = info.title.clone();
                let (overlay, future) =
                    crate::overlay::start_overlay(self, &tab, move |tab_id, term| {
                        crate::overlay::prompt::show_rename_tab_overlay(term, tab_id, title)
                    });
                self.assign_prompt_overlay(info.tab_id, overlay);
                promise::spawn::spawn(future).detach();
            }
            Act::Split(direction) => {
                if self.tab_menu_activate(info.tab_id).is_none() {
                    return;
                }
                let pane = match self.get_active_pane_or_overlay() {
                    Some(pane) => pane,
                    None => return,
                };
                let split = KeyAssignment::SplitPane(SplitPane {
                    direction,
                    size: SplitSize::Percent(50),
                    command: SpawnCommand {
                        domain: SpawnTabDomain::CurrentPaneDomain,
                        ..SpawnCommand::default()
                    },
                    top_level: false,
                });
                if let Err(err) = self.perform_key_assignment(&pane, &split) {
                    log::error!("splitting from the tab's menu: {err:#}");
                }
            }
            Act::MoveToNewWindow => self.move_tab_to_new_window(info.tab_id),
            Act::MoveToWindow(dst) => self.move_tab_to_other_window(info.tab_id, dst),
            Act::Navigator => self.show_tab_navigator(),
            Act::Close(ids) => {
                for id in ids {
                    self.cancel_overlay_for_tab(id, None);
                    mux.remove_tab(id);
                }
            }
        }
    }

    /// A new tab like this one, next to it or in a new window: the same
    /// directory and domain; for ssh, ssh to the same host
    fn tab_menu_duplicate(&mut self, info: &Info, new_window: bool) {
        // From the hosts view: log in as its button does, which types the
        // password too
        if let (false, Some((id, _))) = (new_window, &info.host) {
            self.host_connect_new_tab(id);
            return;
        }
        let idx = match self.tab_menu_activate(info.tab_id) {
            Some(idx) => idx,
            None => return,
        };
        let args = info
            .ssh
            .as_ref()
            .map(|s| s.argv.clone())
            .filter(|argv| !argv.is_empty());
        let spawn = SpawnCommand {
            args,
            domain: SpawnTabDomain::CurrentPaneDomain,
            ..SpawnCommand::default()
        };
        let spawn_where = if new_window {
            SpawnWhere::NewWindow
        } else {
            SpawnWhere::NewTab
        };
        let size = self.terminal_size;
        let term_config = Arc::new(TermConfig::with_config(self.config.clone()));
        let window_id = self.mux_window_id;
        let window = self.window.clone();
        promise::spawn::spawn(async move {
            match crate::spawn::spawn_command_pane(
                spawn,
                spawn_where,
                size,
                Some(window_id),
                term_config,
            )
            .await
            {
                // A new tab goes right after the one it copies, as in a
                // browser; spawning puts it at the end
                Ok(_) if !new_window => {
                    if let Some(window) = window {
                        window.notify(TermWindowNotif::Apply(Box::new(move |term_window| {
                            let count = Mux::get()
                                .get_window(term_window.mux_window_id)
                                .map_or(0, |w| w.count_tabs());
                            if idx + 1 < count {
                                term_window.move_tab(idx + 1).ok();
                            }
                        })));
                    }
                }
                Ok(_) => {}
                Err(err) => log::error!("duplicating a tab: {err:#}"),
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn argv(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn destination() {
        assert_eq!(ssh_destination(&argv("ssh root@pve2")), Some("root@pve2".into()));
        assert_eq!(
            ssh_destination(&argv("ssh -p 2222 -i key.pem me@host uptime")),
            Some("me@host".into())
        );
        assert_eq!(ssh_destination(&argv("ssh -p2222 -tt host")), Some("host".into()));
        assert_eq!(ssh_destination(&argv("ssh -o Foo=1 -- host")), Some("host".into()));
        assert_eq!(ssh_destination(&argv("ssh ssh://host")), Some("host".into()));
        assert_eq!(ssh_destination(&argv("ssh -v")), None);
    }

    #[test]
    fn command_line() {
        let a = vec![
            "C:\\Program Files\\Git\\usr\\bin\\ssh.exe".to_string(),
            "-i".to_string(),
            "D:/my keys/id".to_string(),
            "root@pve2".to_string(),
        ];
        assert_eq!(shell_line(&a), "ssh -i 'D:/my keys/id' root@pve2");
    }
}
