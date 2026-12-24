//! A click in the text that is being typed moves the text cursor there.
//!
//! Programs that ask for the mouse place their cursor themselves. The others
//! (shells, REPLs, agy in its default mode) only know the arrow keys, so those
//! are pressed for them: Left and Right only, because Up and Down go through
//! the history in a shell.
//!
//! What was typed is found by looking at the screen around the cursor. How a
//! program wraps its lines isn't visible there: a row may end in a line break,
//! or in a space that isn't shown. So the count is never more than what is
//! certain, and the cursor is looked at again until it is where it should be.
use mux::pane::{Pane, PaneId};
use std::convert::TryFrom;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use termwiz::cell::Intensity;
use termwiz::color::ColorAttribute;
use termwiz::surface::{CursorVisibility, Line};
use wezterm_term::input::ClickPosition;
use wezterm_term::{KeyCode, KeyModifiers, SemanticType, StableRowIndex};

/// How often the arrow keys are corrected before giving up
const MAX_ROUNDS: usize = 12;
/// The cursor has arrived when it rests for this long
const SETTLED: Duration = Duration::from_millis(80);
/// A program (or a slow connection) that doesn't react within this time
const NO_REACTION: Duration = Duration::from_millis(1000);
/// A program that is drawing its input box again may take this long
const REDRAW: Duration = Duration::from_millis(300);
const POLL: Duration = Duration::from_millis(10);

/// Blanks between what is typed and something on the right of the same row,
/// like the right prompt of zsh
const GAP: usize = 4;

/// Changes with each click and key press: a move that is still under way
/// must not go on after that
static LATEST_MOVE: AtomicUsize = AtomicUsize::new(0);

pub fn cancel_move() -> usize {
    LATEST_MOVE.fetch_add(1, Ordering::Relaxed) + 1
}

/// The lines above and below an input box
const RULES: &str = "─━═╌╍┄┅┈┉╴╶╸╺▔▁▂▄▀";
/// The sides of an input box
const SIDES: &str = "│┃║▌▐▏▕";
/// What a prompt may draw in front of its marker
const CORNERS: &str = "└╰├─╴";
/// What stands between a prompt and what is typed
const MARKERS: &str = ">❯›»$%#λ➜";

struct Glyph {
    col: usize,
    width: usize,
    text: String,
    /// A suggestion, or the hint in an empty box: it isn't there to go to
    ghost: bool,
    /// Marked as part of the prompt by the shell (OSC 133)
    prompt: bool,
}

impl Glyph {
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    fn is_in(&self, set: &str) -> bool {
        !self.is_blank() && set.contains(self.text.as_str())
    }

    fn end(&self) -> usize {
        self.col + self.width
    }
}

/// A row of the screen
struct Row {
    glyphs: Vec<Glyph>,
    /// The terminal wrapped it: the next row goes on with the same line
    wrapped: bool,
}

impl Row {
    fn new(line: &Line) -> Self {
        let glyphs = line
            .visible_cells()
            .map(|cell| {
                let attrs = cell.attrs();
                Glyph {
                    col: cell.cell_index(),
                    width: cell.width().max(1),
                    text: cell.str().to_string(),
                    ghost: attrs.intensity() == Intensity::Half
                        || attrs.foreground() == ColorAttribute::PaletteIndex(8),
                    prompt: attrs.semantic_type() == SemanticType::Prompt,
                }
            })
            .collect();
        Self {
            glyphs,
            wrapped: line.last_cell_was_wrapped(),
        }
    }

    fn is_blank(&self) -> bool {
        self.glyphs.iter().all(Glyph::is_blank)
    }

    /// Where its text ends
    fn end(&self) -> usize {
        self.glyphs
            .iter()
            .rev()
            .find(|g| !g.is_blank())
            .map_or(0, Glyph::end)
    }

    /// Where its text starts, not counting the side of a box
    fn indent(&self) -> Option<usize> {
        self.glyphs
            .iter()
            .find(|g| !g.is_blank() && !g.is_in(SIDES))
            .map(|g| g.col)
    }

    fn is_rule(&self) -> bool {
        let ink = self.glyphs.iter().filter(|g| !g.is_blank()).count();
        let rule = self.glyphs.iter().filter(|g| g.is_in(RULES)).count();
        rule >= 8 && rule * 2 >= ink
    }

    /// For a row that starts with a prompt like `> `, `└─# ` or `>>> `,
    /// where its text starts
    fn marker(&self) -> Option<usize> {
        let mut ink = self
            .glyphs
            .iter()
            .skip_while(|g| g.is_blank() || g.is_in(SIDES) || g.is_in(CORNERS))
            .peekable();
        let first = ink.next()?;
        if !(first.is_in(MARKERS) || first.is_in("!.")) {
            return None;
        }
        let (mut count, mut end) = (1, first.end());
        while let Some(more) = ink.next_if(|g| g.text == first.text) {
            count += 1;
            end = more.end();
        }
        let ends = ink.peek().map_or(true, |g| g.is_blank());
        let known = match first.text.as_str() {
            "." => count == 3,
            ">" => count <= 3,
            _ => count == 1,
        };
        (ends && known).then_some(end + 1)
    }

    /// Where the prompt ends on the row of a shell, looking left of `before`
    fn prompt_end(&self, before: usize) -> usize {
        let left = || self.glyphs.iter().filter(|g| g.col < before);
        if let Some(prompt) = left().filter(|g| g.prompt).last() {
            return prompt.end();
        }
        if let Some(col) = self.marker() {
            return col.min(before);
        }
        let blank_at = |col| {
            self.glyphs
                .iter()
                .find(|g| g.col == col)
                .map_or(true, Glyph::is_blank)
        };
        if let Some(marker) = left().find(|g| g.is_in(MARKERS) && blank_at(g.end())) {
            return (marker.end() + 1).min(before);
        }
        // C:\Users\me>
        let mut start = left();
        let drive = start
            .next()
            .map_or(false, |g| g.text.chars().all(|c| c.is_ascii_alphabetic()))
            && start.next().map_or(false, |g| g.text == ":");
        if drive {
            if let Some(marker) = left().find(|g| g.text == ">") {
                return marker.end();
            }
        }
        0
    }
}

/// The part of a row that was typed
#[derive(Debug)]
struct Span {
    start: usize,
    end: usize,
    /// Column and width of each character
    chars: Vec<(usize, usize)>,
    text: String,
    /// Typed right after its last character and before the next row: a line
    /// break, when it is certain that there is one
    breaks: usize,
}

/// A place in the typed text: which of its rows, and the column
type Place = (usize, usize);

/// The text being typed
#[derive(Debug)]
struct Input {
    /// The row of the screen it starts on
    top: usize,
    rows: Vec<Span>,
    cursor: Place,
}

impl Input {
    /// `cx` and `cy` are where the cursor is on the screen
    fn find(lines: &[Line], cols: usize, cx: usize, cy: usize) -> Option<Self> {
        let rows: Vec<Row> = lines.iter().map(Row::new).collect();
        if rows.get(cy)?.is_rule() {
            return None;
        }
        let above = rows[..cy].iter().rposition(Row::is_rule);
        let below = rows[cy..].iter().position(Row::is_rule).map(|n| cy + n);
        let boxed = above.is_some() && below.is_some();

        // In a shell, a row goes on in the next one when it is full. When
        // readline draws it again, the terminal isn't told that it wraps; and
        // the last character of the row may be a blank.
        let joined = |row: usize| {
            let (this, Some(next)) = (&rows[row], rows.get(row + 1)) else {
                return false;
            };
            let next_is_wide = next.glyphs.first().map_or(false, |g| g.width > 1);
            let is_full = this.end() >= cols
                || (this.end() + 1 + usize::from(next_is_wide) >= cols && !next.is_blank());
            !boxed && (this.wrapped || (is_full && !this.is_rule() && next.marker().is_none()))
        };
        let mut top = cy;
        while top > 0 && joined(top - 1) {
            top -= 1;
        }
        let mut bottom = cy;
        while bottom + 1 < rows.len() && joined(bottom) {
            bottom += 1;
        }

        // Where the text starts on the first row, and on the others
        let (first_left, left);
        if let (Some(above), Some(below)) = (above, below) {
            top = (above + 1..cy)
                .find(|&row| !rows[row].is_blank())
                .unwrap_or(cy);
            bottom = (cy..below)
                .rev()
                .find(|&row| !rows[row].is_blank())
                .unwrap_or(cy);
            left = rows[top].marker().unwrap_or_else(|| {
                rows[top..=bottom]
                    .iter()
                    .filter_map(Row::indent)
                    .min()
                    .unwrap_or(cx)
                    .min(cx)
            });
            first_left = left;
        } else if let Some((row, col)) = Self::marker_above(&rows, top, cx) {
            top = row;
            left = col;
            first_left = col;
        } else {
            let before = if top == cy { cx } else { cols };
            first_left = rows[top].prompt_end(before);
            left = 0;
        }

        let mut spans = vec![];
        for (row, this) in rows.iter().enumerate().take(bottom + 1).skip(top) {
            let start = if row == top { first_left } else { left };
            let mut end = if joined(row) {
                // Blanks at its end were typed, but not the one that is left
                // when a wide character has to go to the next row
                let filler = rows[row + 1].glyphs.first().map_or(false, |g| g.width > 1)
                    && this.glyphs.last().map_or(false, |g| g.is_blank());
                this.glyphs.last().map_or(0, Glyph::end) - usize::from(filler)
            } else if boxed {
                this.glyphs
                    .iter()
                    .rev()
                    .find(|g| !g.is_blank() && !g.is_in(SIDES))
                    .map_or(0, Glyph::end)
            } else {
                this.end()
            };
            if row >= cy {
                let from = if row == cy { cx } else { start };
                end = Self::without_extras(this, from, end, !boxed);
            }
            if row == cy {
                if cx < start {
                    return None;
                }
                end = end.max(cx);
            }
            let end = end.max(start);
            let mut chars: Vec<(usize, usize)> = vec![];
            let mut text = String::new();
            for g in this.glyphs.iter().filter(|g| g.col >= start && g.col < end) {
                chars.push((g.col, g.width));
                text.push_str(&g.text);
            }
            // Blanks may not be stored at the end of a line
            let stored = chars.last().map_or(start, |(col, width)| col + width);
            chars.extend((stored..end).map(|col| (col, 1)));
            spans.push(Span {
                start,
                end,
                chars,
                text: text.trim_end().to_string(),
                breaks: 0,
            });
        }

        // A row is wrapped where the next word has no room. If it had, there
        // is a line break.
        let widest = spans.iter().map(|span| span.end).max().unwrap_or(0);
        for i in 0..spans.len() - 1 {
            let next = &spans[i + 1];
            let word = match next.chars.first() {
                Some((_, width)) if *width > 1 => *width,
                _ => next.text.chars().take_while(|c| !c.is_whitespace()).count(),
            };
            let certain = if next.text.is_empty() {
                i + 2 < spans.len()
            } else {
                spans[i].end + 1 + word <= widest
            };
            spans[i].breaks = usize::from(certain && !joined(top + i));
        }

        Some(Self {
            top,
            rows: spans,
            cursor: (cy - top, cx),
        })
    }

    /// Without a box around it: when the rows from one with a prompt down to
    /// the cursor are indented to line up with it, they belong together
    fn marker_above(rows: &[Row], from: usize, cx: usize) -> Option<(usize, usize)> {
        if rows[from].marker().is_some() || rows[from].indent() == Some(0) {
            return None;
        }
        let mut indent = rows[from].indent().unwrap_or(cx).min(cx);
        for row in (0..from).rev() {
            if let Some(col) = rows[row].marker() {
                return (col <= indent).then_some((row, col));
            }
            indent = indent.min(rows[row].indent()?);
            if indent == 0 {
                return None;
            }
        }
        None
    }

    /// Leaves out what a program shows after the typed text
    fn without_extras(row: &Row, from: usize, mut end: usize, gaps: bool) -> usize {
        if gaps {
            let mut blanks = 0;
            for g in row.glyphs.iter().filter(|g| g.col >= from && g.col < end) {
                if g.is_blank() {
                    blanks += 1;
                } else if blanks >= GAP {
                    end = g.col - blanks;
                    break;
                } else {
                    blanks = 0;
                }
            }
        }
        for g in row.glyphs.iter().rev() {
            if g.col < from || g.col >= end {
                continue;
            }
            if g.ghost {
                end = g.col;
            } else if !g.is_blank() {
                break;
            }
        }
        end
    }

    /// The place in the text for a click on this row and column of the
    /// screen. `right_half`: the click was on the right half of the cell left
    /// of `col`, rather than on the left half of the one at `col`.
    fn place_at(&self, row: usize, col: usize, right_half: bool) -> Option<Place> {
        let i = row.checked_sub(self.top)?;
        let span = self.rows.get(i)?;
        let mut col = col.clamp(span.start, span.end);
        if let Some((start, width)) = span
            .chars
            .iter()
            .find(|(start, width)| *start < col && col < start + width)
        {
            col = if right_half { *start } else { start + width };
        }
        Some((i, col))
    }

    /// How many times to press Right (or, below zero, Left) to get to `to`
    fn distance(&self, to: Place) -> isize {
        let from = self.cursor;
        let (a, b) = (from.min(to), from.max(to));
        let count = (a.0..=b.0)
            .map(|i| {
                let span = &self.rows[i];
                let start = if i == a.0 { a.1 } else { 0 };
                let end = if i == b.0 { b.1 } else { usize::MAX };
                let chars = span
                    .chars
                    .iter()
                    .filter(|(col, _)| *col >= start && *col < end)
                    .count();
                chars + if i < b.0 { span.breaks } else { 0 }
            })
            .sum::<usize>() as isize;
        match (count, from.0.cmp(&to.0)) {
            // The end of one row and the start of the next may be the same
            // place, or have a line break or a space between them: try
            (0, std::cmp::Ordering::Less) => 1,
            (0, std::cmp::Ordering::Greater) => -1,
            (count, _) if from < to => count,
            (count, _) => -count,
        }
    }

    fn text(&self) -> Vec<&str> {
        self.rows.iter().map(|span| span.text.as_str()).collect()
    }
}

/// The text being typed in this pane, and the row of the first line of the
/// screen. None while the program doesn't show a cursor.
fn read_input(pane: &Arc<dyn Pane>) -> Option<(StableRowIndex, Input)> {
    let mut tries = 0;
    loop {
        let seqno = pane.get_current_seqno();
        let input = read_input_once(pane);
        tries += 1;
        // Else the rows may be from before it drew, and the cursor from after
        if pane.get_current_seqno() == seqno || tries == 5 {
            return input;
        }
    }
}

fn read_input_once(pane: &Arc<dyn Pane>) -> Option<(StableRowIndex, Input)> {
    let dims = pane.get_dimensions();
    let (top, lines) =
        pane.get_lines(dims.physical_top..dims.physical_top + dims.viewport_rows as StableRowIndex);
    let cursor = pane.get_cursor_position();
    let cy = usize::try_from(cursor.y - top).ok()?;
    if cursor.visibility != CursorVisibility::Visible {
        // Some draw one of their own there
        let drawn = lines.get(cy)?.get_cell(cursor.x)?.attrs().reverse();
        if !drawn {
            return None;
        }
    }
    Some((top, Input::find(&lines, dims.cols, cursor.x, cy)?))
}

/// The text of a row, whatever is on it
fn row_text(pane: &Arc<dyn Pane>, row: StableRowIndex) -> Option<String> {
    let (first, lines) = pane.get_lines(row..row + 1);
    (first == row).then_some(())?;
    Some(lines.first()?.as_str().trim_end().to_string())
}

/// Whether this row was written just now, which is a few writes ago
fn was_just_written(pane: &Arc<dyn Pane>, row: StableRowIndex) -> bool {
    let seqno = pane.get_current_seqno().saturating_sub(3);
    pane.get_changed_since(row..row + 1, seqno).contains(row)
}

/// A place in the text that is being typed, and that text
#[derive(Debug, Clone)]
struct Target {
    text: Vec<String>,
    to: Place,
}

impl Target {
    fn at(
        pane: &Arc<dyn Pane>,
        row: StableRowIndex,
        column: usize,
        right_half: bool,
    ) -> Option<Option<Self>> {
        let (top, input) = read_input(pane)?;
        let to = usize::try_from(row - top)
            .ok()
            .and_then(|row| input.place_at(row, column, right_half));
        Some(to.map(|to| Self {
            text: input.text().into_iter().map(String::from).collect(),
            to,
        }))
    }
}

/// Where the left button went down. What is there is looked up at once: a
/// program that is at work may draw its input box on another row before the
/// button is up again.
#[derive(Debug, Clone)]
pub struct Press {
    /// The cell of the screen, and how far it was scrolled back
    column: usize,
    screen_row: i64,
    viewport: Option<StableRowIndex>,

    /// Whether the cursor was seen since then. Programs that show it hide it
    /// while they draw, which may be right when the button goes down.
    cursor_shown: bool,

    row: StableRowIndex,
    right_half: bool,
    /// None if there was no text being typed to be seen, as when the program
    /// is halfway through drawing. Some(None): the press wasn't on it.
    target: Option<Option<Target>>,
    row_text: Option<String>,
}

impl Press {
    /// Whether the mouse is still where the button went down
    pub fn is_at(&self, click: &ClickPosition, viewport: Option<StableRowIndex>) -> bool {
        self.column == click.column
            && self.screen_row == click.row
            && self.viewport == viewport
            // Above the window counts as the first row
            && click.y_pixel_offset >= 0
    }
}

/// Waits for the cursor to move in the text and come to rest. False if it
/// didn't move. The rows of the screen don't matter: the program may draw the
/// text on another one, and the cursor goes elsewhere while it draws.
async fn cursor_moved(pane: &Arc<dyn Pane>, text: &[String], from: Place) -> bool {
    let start = Instant::now();
    let (mut last, mut since) = (from, start);
    let mut seqno = None;
    while start.elapsed() < NO_REACTION {
        smol::Timer::after(POLL).await;
        let now = pane.get_current_seqno();
        if seqno.replace(now) != Some(now) {
            match read_input(pane) {
                Some((_, input)) if input.text() == text && input.cursor != last => {
                    last = input.cursor;
                    since = Instant::now();
                }
                _ => {}
            }
        }
        if last != from && since.elapsed() >= SETTLED {
            return true;
        }
    }
    last != from
}

async fn move_cursor(pane: Arc<dyn Pane>, cookie: usize, target: Target) {
    let Target { text, to } = target;
    let mut seen: Vec<Place> = vec![];
    for _ in 0..MAX_ROUNDS {
        let start = Instant::now();
        let input = loop {
            if LATEST_MOVE.load(Ordering::Relaxed) != cookie {
                return;
            }
            match read_input(&pane) {
                Some((_, input)) if input.text() == text => break input,
                // Halfway through drawing it, or it is something else now
                _ if start.elapsed() < REDRAW => smol::Timer::after(POLL).await,
                _ => return,
            };
        };
        if input.cursor == to || seen.contains(&input.cursor) {
            return;
        }
        seen.push(input.cursor);

        let distance = input.distance(to);
        let key = if distance < 0 {
            KeyCode::LeftArrow
        } else {
            KeyCode::RightArrow
        };
        for _ in 0..distance.unsigned_abs() {
            let sent = pane
                .key_down(key, KeyModifiers::NONE)
                .and_then(|_| pane.key_up(key, KeyModifiers::NONE));
            if let Err(err) = sent {
                log::warn!("moving the cursor to a click: {err:#}");
                return;
            }
        }
        if !cursor_moved(&pane, &text, input.cursor).await {
            return;
        }
    }
}

/// For a click while the program was drawing: what is there afterwards, if
/// that row still is what was clicked
async fn target_after_drawing(pane: &Arc<dyn Pane>, cookie: usize, press: &Press) -> Option<Target> {
    let start = Instant::now();
    while start.elapsed() < REDRAW && LATEST_MOVE.load(Ordering::Relaxed) == cookie {
        if let Some(target) = Target::at(pane, press.row, press.column, press.right_half) {
            return target.filter(|_| row_text(pane, press.row) == press.row_text);
        }
        smol::Timer::after(POLL).await;
    }
    None
}

impl super::TermWindow {
    /// The left button went down in this pane
    pub fn text_cursor_press(&mut self, pane: &Arc<dyn Pane>) {
        let pane_id = pane.pane_id();
        let coords = self.pane_state(pane_id).mouse_terminal_coords.clone();
        let press = coords.map(|(click, row)| {
            // The column was rounded to the closest edge of a cell
            let right_half = click.x_pixel_offset * 2 >= self.render_metrics.cell_size.width;
            let used = self.config.click_moves_cursor
                && !pane.is_mouse_grabbed()
                && !pane.is_alt_screen_active();
            Press {
                column: click.column,
                screen_row: click.row,
                viewport: self.get_viewport(pane_id),
                cursor_shown: pane.get_cursor_position().visibility == CursorVisibility::Visible,
                row,
                right_half,
                target: if used {
                    // Halfway through drawing the box on another row, there
                    // is no telling what was there when the user aimed
                    Target::at(pane, row, click.column, right_half)
                        .or_else(|| was_just_written(pane, row).then_some(None))
                } else {
                    Some(None)
                },
                row_text: row_text(pane, row),
            }
        });
        self.pane_state(pane_id).press = press;
    }

    /// Whether the left button is down, or was let go, where it was pressed
    pub fn is_at_press(&self, pane_id: PaneId) -> bool {
        let viewport = self.get_viewport(pane_id);
        let state = self.pane_state(pane_id);
        match (&state.press, &state.mouse_terminal_coords) {
            (Some(press), Some((click, _))) => press.is_at(click, viewport),
            _ => false,
        }
    }

    /// Called for each frame, and for each step of a drag
    pub fn note_cursor(&self, pane: &Arc<dyn Pane>) {
        if let Some(press) = self.pane_state(pane.pane_id()).press.as_mut() {
            press.cursor_shown |=
                pane.get_cursor_position().visibility == CursorVisibility::Visible;
        }
    }

    /// Whether the program, which showed the cursor since the left button went
    /// down, hides it now, as when it is halfway through drawing
    pub fn is_drawing(&self, pane: &Arc<dyn Pane>) -> bool {
        self.pane_state(pane.pane_id())
            .press
            .as_ref()
            .map_or(false, |press| press.cursor_shown)
            && pane.get_cursor_position().visibility != CursorVisibility::Visible
    }

    /// The left button was clicked in this pane, and the program there
    /// doesn't use the mouse
    pub fn move_text_cursor_to_click(&mut self, pane: &Arc<dyn Pane>) {
        let cookie = cancel_move();
        let Some(press) = self.pane_state(pane.pane_id()).press.take() else {
            return;
        };
        // Last, as it may have to look at the processes
        if matches!(press.target, Some(None)) || !pane.is_editing_line() {
            return;
        }
        let pane = Arc::clone(pane);
        promise::spawn::spawn(async move {
            let target = match press.target.clone() {
                Some(target) => target,
                None => target_after_drawing(&pane, cookie, &press).await,
            };
            if let Some(target) = target {
                move_cursor(pane, cookie, target).await;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use termwiz::cell::CellAttributes;

    const COLS: usize = 40;

    fn lines(text: &[&str]) -> Vec<Line> {
        text.iter()
            .map(|s| Line::from_text(s, &CellAttributes::default(), 1, None))
            .collect()
    }

    /// The typed text on each row, and where it starts
    fn typed(screen: &[&str], cx: usize, cy: usize) -> Vec<(usize, String)> {
        let input = Input::find(&lines(screen), COLS, cx, cy).unwrap();
        input
            .rows
            .iter()
            .map(|span| (span.start, span.text.clone()))
            .collect()
    }

    /// How far a click on `row`, `col` is from the cursor
    fn click(screen: &[&str], cursor: (usize, usize), row: usize, col: usize) -> Option<isize> {
        let input = Input::find(&lines(screen), COLS, cursor.0, cursor.1)?;
        Some(input.distance(input.place_at(row, col, false)?))
    }

    const RULE: &str = "────────────────────────────────────────";

    #[test]
    fn shell_prompts() {
        for (screen, cx, start, text) in [
            ("└─# ls -la", 10, 4, "ls -la"),
            ("me@host:~/src$ ls", 17, 15, "ls"),
            ("PS C:\\Users\\me> ls", 18, 16, "ls"),
            ("C:\\Users\\me>dir", 15, 12, "dir"),
            (">>> print(1)", 12, 4, "print(1)"),
            ("... x > 1", 9, 4, "x > 1"),
            ("$ echo a > b", 12, 2, "echo a > b"),
            ("$ ", 2, 2, ""),
        ] {
            let found = typed(&["output", screen], cx, 1);
            assert_eq!(found, [(start, text.to_string())], "{screen}");
        }
    }

    #[test]
    fn click_in_a_shell() {
        let screen = ["a file", "$ echo 你好 abc"];
        let end = (15, 1);
        assert_eq!(click(&screen, end, 1, 12), Some(-3));
        // Wide characters are one step
        assert_eq!(click(&screen, end, 1, 7), Some(-6));
        assert_eq!(click(&screen, (2, 1), 1, 11), Some(7));
        // In the prompt and after the end: as far as the text goes
        assert_eq!(click(&screen, end, 1, 0), Some(-11));
        assert_eq!(click(&screen, (2, 1), 1, 39), Some(11));
        // Not what was printed before
        assert_eq!(click(&screen, end, 0, 3), None);
    }

    #[test]
    fn half_of_a_wide_character() {
        let input = Input::find(&lines(&["$ 你好"]), COLS, 6, 0).unwrap();
        assert_eq!(input.place_at(0, 3, true), Some((0, 2)));
        assert_eq!(input.place_at(0, 3, false), Some((0, 4)));
    }

    #[test]
    fn wrapped_by_the_terminal() {
        let first = format!("$ {}", "a".repeat(38));
        let screen = [first.as_str(), "bbb"];
        assert_eq!(click(&screen, (3, 1), 0, 30), Some(-13));
        assert_eq!(click(&screen, (5, 0), 1, 2), Some(37));
        // The blank at the end of a full row is one of its characters
        let first = format!("$ {}", "a".repeat(37));
        let screen = [first.as_str(), "bbb"];
        assert_eq!(click(&screen, (3, 1), 0, 38), Some(-4));
        // The row above a prompt is not part of the line, even if it is full
        let screen = [&"x".repeat(40), "$ ls"];
        assert_eq!(click(&screen, (4, 1), 0, 30), None);
    }

    #[test]
    fn box_with_prompt() {
        // As agy draws it
        let screen = [
            "> asked before",
            RULE,
            "> 我们让程序自己运行",
            "  second line",
            RULE,
            "  status",
        ];
        assert_eq!(
            typed(&screen, 8, 3),
            [
                (2, "我们让程序自己运行".to_string()),
                (2, "second line".to_string())
            ]
        );
        assert_eq!(click(&screen, (8, 3), 2, 8), Some(-12));
        assert_eq!(click(&screen, (8, 3), 3, 2), Some(-6));
        assert_eq!(click(&screen, (8, 3), 0, 4), None);
        assert_eq!(click(&screen, (8, 3), 1, 4), None);
        assert_eq!(click(&screen, (8, 3), 5, 4), None);
    }

    #[test]
    fn box_without_prompt() {
        let screen = [RULE, "first", "", "# third", RULE];
        assert_eq!(click(&screen, (7, 3), 1, 0), Some(-14));
        assert_eq!(click(&screen, (7, 3), 2, 5), Some(-8));
    }

    #[test]
    fn box_with_sides() {
        let screen = [
            "╭──────────────────────────────────────╮",
            "│ > hello world                        │",
            "╰──────────────────────────────────────╯",
        ];
        assert_eq!(typed(&screen, 15, 1), [(4, "hello world".to_string())]);
        assert_eq!(click(&screen, (4, 1), 1, 38), Some(11));
        let screen = [
            screen[0],
            screen[1],
            "│   again                              │",
            screen[2],
        ];
        assert_eq!(click(&screen, (9, 2), 1, 10), Some(-10));
    }

    #[test]
    fn line_breaks_that_are_certain() {
        // "bb" had room after "a", so it was put on a new line
        let screen = [RULE, "> a", "  bb cc", RULE];
        assert_eq!(click(&screen, (4, 2), 1, 3), Some(-3));
        // Nothing says why this one ends here
        let screen = [RULE, "> aa bb", "  cc", RULE];
        assert_eq!(click(&screen, (4, 2), 1, 7), Some(-2));
        // At the start of a row, the end of the one above is worth a try
        assert_eq!(click(&screen, (2, 2), 1, 7), Some(-1));
        assert_eq!(click(&screen, (7, 1), 2, 2), Some(1));
    }

    #[test]
    fn indented_without_a_box() {
        let screen = ["output", "› first", "  second"];
        assert_eq!(typed(&screen, 8, 2).len(), 2);
        // Indented output above a prompt is not part of it
        let screen = ["$ ls", "  a", "  b", "$ x"];
        assert_eq!(typed(&screen, 3, 3), [(2, "x".to_string())]);
    }

    #[test]
    fn what_was_not_typed() {
        // A right prompt
        let screen = ["$ ls -la                   12:30"];
        assert_eq!(typed(&screen, 4, 0), [(2, "ls -la".to_string())]);
        // A suggestion after the cursor
        let mut line = lines(&["$ git status"]);
        let mut dim = CellAttributes::default();
        dim.set_intensity(Intensity::Half);
        let suggestion = Line::from_text(" --short", &dim, 1, None);
        line[0].append_line(suggestion, 1);
        let input = Input::find(&line, COLS, 12, 0).unwrap();
        assert_eq!(input.place_at(0, 18, false), Some((0, 12)));
    }
}
