//! The scroll bar: a hairline over the right edge of the terminal, that is
//! only there while the mouse is near it (261223), and for a while after the
//! user scrolled in any way (261224). It takes no room: it is drawn over the
//! padding, or over the text next to a split.
//!
//! Output that makes the terminal scroll doesn't bring it. In the shell that
//! is simple: only the user moves the viewport. In programs that draw their
//! own screen the user turned the wheel or pressed a key that scrolls, and
//! then the rows moved that way.
//!
//! In the shell it shows the scrollback. Programs that draw their own
//! screen, such as Claude Code and Codex, have none: there it follows how
//! the rows move on the screen (follow.rs), and dragging the thumb turns
//! the wheel for the user until the program is there (drive.rs).

mod drive;
mod follow;

use super::{TermWindow, UIItem, UIItemType};
use crate::quad::TripleLayerQuadAllocator;
use ::window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};
use drive::{Drive, Goal, Step};
pub use follow::Follow;
use follow::{hash_row, Extent, Row};
use mux::pane::{CachePolicy, Pane, PaneId, WithPaneLines};
use mux::renderable::RenderableDimensions;
use mux::tab::PositionedPane;
use mux::Mux;
use std::sync::Arc;
use std::time::{Duration, Instant};
use termwiz::input::{KeyCode, Modifiers};
use wezterm_term::{Line, MouseButton, StableRowIndex};
use window::color::LinearRgba;

// All in pixels at 96 dpi
/// The bar is there when the mouse is this close to the edge
const NEAR: f32 = 48.;
/// The same on the other side of the edge
const NEAR_OUTSIDE: f32 = 12.;
/// Where the thumb can be grabbed: a lot wider than it looks
const GRAB: f32 = 16.;
const GRAB_BY_SPLIT: f32 = 10.;
/// Between the bar and the edge
const INSET: f32 = 6.;
const INSET_BY_SPLIT: f32 = 3.;
/// Above and below the bar
const PAD: f32 = 10.;
/// The ends of the thumb fade out over this much
const FADE_ENDS: f32 = 16.;

const FADE_IN: Duration = Duration::from_millis(120);
const FADE_OUT_AFTER: Duration = Duration::from_millis(2500);
const FADE_OUT: Duration = Duration::from_millis(350);
const THICKEN: Duration = Duration::from_millis(130);
const FRAME: Duration = Duration::from_millis(16);
/// Between two looks at the output of a pane, besides those to paint it
const HIDDEN_PANE_INTERVAL: Duration = Duration::from_millis(100);
const SHOWN_PANE_INTERVAL: Duration = Duration::from_millis(8);
const CHECK_PROGRAM_INTERVAL: Duration = Duration::from_secs(1);

/// A value on its way to another one
#[derive(Debug, Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl Fade {
    fn new() -> Self {
        Self {
            from: 0.,
            to: 0.,
            start: Instant::now(),
            duration: Duration::ZERO,
        }
    }

    fn at(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            self.to
        } else {
            let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
            self.from + (self.to - self.from) * t
        }
    }

    fn go(&mut self, to: f32, duration: Duration, now: Instant) {
        if self.to != to {
            let from = self.at(now);
            *self = Self {
                from,
                to,
                start: now,
                duration: duration.mul_f32((to - from).abs()),
            };
        }
    }

    /// When it looks different next
    fn next_frame(&self, now: Instant) -> Option<Instant> {
        if now >= self.start + self.duration || self.from == self.to {
            None
        } else {
            Some(now + FRAME)
        }
    }
}

/// How much of the bar is to be seen. It goes by itself, also while nothing
/// is painted: it isn't there for a moment when there is something to scroll
/// again much later.
#[derive(Debug, Clone, Copy)]
struct Shown {
    appear: Fade,
    /// The mouse is near it
    near: bool,
    /// It stays until then, and for as long as the mouse is near
    until: Instant,
}

impl Shown {
    fn new() -> Self {
        Self {
            appear: Fade::new(),
            near: false,
            until: Instant::now(),
        }
    }

    fn at(&self, now: Instant) -> f32 {
        let going = if self.near {
            Duration::ZERO
        } else {
            now.saturating_duration_since(self.until)
        };
        let gone = (going.as_secs_f32() / FADE_OUT.as_secs_f32()).min(1.);
        self.appear.at(now) * (1. - gone)
    }

    /// There is a reason for it now
    fn show(&mut self, now: Instant) {
        let from = self.at(now);
        self.appear = Fade {
            from,
            to: 1.,
            start: now,
            duration: FADE_IN.mul_f32(1. - from),
        };
        self.until = now + FADE_OUT_AFTER;
    }

    fn mouse(&mut self, near: bool, now: Instant) {
        if near && !self.near {
            self.show(now);
        } else if self.near && !near {
            self.until = now + FADE_OUT_AFTER;
        }
        self.near = near;
    }

    fn next_frame(&self, now: Instant) -> Option<Instant> {
        let appears = self.appear.next_frame(now);
        if appears.is_some() || self.near || self.at(now) <= 0. {
            appears
        } else {
            Some(self.until.max(now + FRAME))
        }
    }
}

/// Where the scroll bar of a pane is, from the last time it was painted,
/// whether it could be seen or not
#[derive(Debug, Clone, Copy)]
struct Bar {
    pane_id: PaneId,
    /// The edge of the terminal, or of the text next to a split
    right: f32,
    grab_left: f32,
    pane_top: f32,
    pane_bottom: f32,
    top: f32,
    height: f32,
    thumb_top: f32,
    thumb_height: f32,
    extent: Extent,
}

impl Bar {
    /// 0 with the thumb at the top, 1 at the bottom
    fn fraction_at(&self, thumb_top: f32) -> f32 {
        let room = self.height - self.thumb_height;
        if room <= 0. {
            1.
        } else {
            ((thumb_top - self.top) / room).clamp(0., 1.)
        }
    }
}

#[derive(Debug, Clone)]
struct Drag {
    pane_id: PaneId,
    /// From the top of the thumb to the mouse
    grabbed_at: f32,
    thumb_top: f32,
    /// The mouse button is down. When it no longer is, the thumb stays
    /// until the program has scrolled there.
    held: bool,
    drive: Drive,
}

pub struct ScrollBar {
    bars: Vec<Bar>,
    /// The pane whose bar is to be seen
    pane_id: Option<PaneId>,
    shown: Shown,
    /// The mouse is on it
    hot: Fade,
    drag: Option<Drag>,
}

impl ScrollBar {
    pub fn new() -> Self {
        Self {
            bars: vec![],
            pane_id: None,
            shown: Shown::new(),
            hot: Fade::new(),
            drag: None,
        }
    }

    /// The bar to be seen is that of this pane. True if it was another one.
    fn turn_to(&mut self, pane_id: PaneId) -> bool {
        let other = self.pane_id.replace(pane_id) != Some(pane_id);
        if other {
            self.shown = Shown::new();
            self.hot = Fade::new();
        }
        other
    }

    /// The user scrolled the pane
    fn scrolled(&mut self, pane_id: PaneId) {
        let held = self.drag.as_ref().filter(|drag| drag.held);
        if held.map_or(true, |drag| drag.pane_id == pane_id) {
            self.turn_to(pane_id);
            self.shown.show(Instant::now());
        }
    }

    /// The panes are about to be painted
    pub fn clear(&mut self) {
        if let Some(drag) = &self.drag {
            if !drag.held && self.bar(drag.pane_id).is_none() {
                // Another tab is shown, or the program quit
                self.drag = None;
            }
        }
        self.bars.clear();
    }

    fn bar(&self, pane_id: PaneId) -> Option<Bar> {
        self.bars.iter().find(|b| b.pane_id == pane_id).copied()
    }

    fn next_frame(&self, now: Instant) -> Option<Instant> {
        if self.drag.is_some() {
            return Some(now + FRAME);
        }
        let due = [self.shown.next_frame(now), self.hot.next_frame(now)];
        due.iter().flatten().min().copied()
    }

    /// It has to be painted again soon, even in a window without focus
    pub fn is_animating(&self) -> bool {
        self.next_frame(Instant::now()).is_some()
    }
}

/// What is followed of a pane with a program that draws its own screen
pub struct FollowedPane {
    follow: Follow,
    seqno: termwiz::surface::SequenceNo,
    at: Instant,
    own_bar: bool,
    /// A program with a transcript, which may be longer than what can be
    /// seen of it before it was ever scrolled
    has_transcript: bool,
    checked_program: Option<Instant>,
}

impl FollowedPane {
    /// What moves further down at the end of a transcript is its output, not
    /// what the user did
    fn may_scroll(&self, up: bool) -> bool {
        up || !(self.has_transcript && self.follow.at_last_row())
    }
}

/// What a key does in programs that draw their own screen, if it scrolls
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollKey {
    Rows { up: bool },
    Page { up: bool },
}

fn scroll_key(key: KeyCode, mods: Modifiers) -> Option<ScrollKey> {
    use KeyCode::*;
    let ctrl = mods.remove_positional_mods() == Modifiers::CTRL;
    Some(match key {
        UpArrow | ApplicationUpArrow => ScrollKey::Rows { up: true },
        DownArrow | ApplicationDownArrow => ScrollKey::Rows { up: false },
        PageUp | KeyPadPageUp | Home | KeyPadHome => ScrollKey::Page { up: true },
        PageDown | KeyPadPageDown | End | KeyPadEnd => ScrollKey::Page { up: false },
        // As in less and vim, and in the transcript of Claude Code and Codex
        Char('u' | 'b') if ctrl => ScrollKey::Page { up: true },
        Char('d' | 'f') if ctrl => ScrollKey::Page { up: false },
        _ => return None,
    })
}

/// Programs that keep a transcript on a screen of their own
fn has_transcript(pane: &Arc<dyn Pane>) -> bool {
    // Reported with OSC 7501, or by what is running
    if pane.copy_user_vars().contains_key("program_status") {
        return true;
    }
    let Some(name) = pane.get_foreground_process_name(CachePolicy::AllowStale) else {
        return false;
    };
    let name = name.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    matches!(
        name,
        "claude" | "codex" | "agy" | "gemini" | "opencode" | "copilot"
    )
}

struct Screen {
    rows: Vec<Row>,
    /// The program draws a scroll bar of its own
    own_bar: bool,
}

/// Whether most of the rows, one below the other, end in what scroll bars
/// are drawn with
fn is_own_bar(ends: &[bool]) -> bool {
    let longest = ends.split(|end| !*end).map(|run| run.len()).max();
    longest.unwrap_or(0) * 10 >= ends.len() * 6
}

fn read_screen(pane: &Arc<dyn Pane>, dims: &RenderableDimensions) -> Screen {
    struct Reader {
        cols: usize,
        rows: Vec<Row>,
        ends: Vec<bool>,
    }
    impl WithPaneLines for Reader {
        fn with_lines_mut(&mut self, _first_row: StableRowIndex, lines: &mut [&mut Line]) {
            for line in lines {
                // Without the last columns: that is where programs such as
                // pi draw a scroll bar of their own
                let last = self.cols.saturating_sub(2);
                self.rows.push(hash_row(&line.columns_as_str(0..last)));
                let end = line.columns_as_str(last..self.cols);
                self.ends.push(end.trim().chars().next().map_or(false, |c| {
                    matches!(
                        c,
                        '│' | '┃' | '║' | '|' | '\u{2580}'..='\u{2595}' | '╏' | '┆' | '╎'
                    )
                }));
            }
        }
    }
    let mut reader = Reader {
        cols: dims.cols,
        rows: Vec::with_capacity(dims.viewport_rows),
        ends: Vec::with_capacity(dims.viewport_rows),
    };
    let screen = dims.physical_top..dims.physical_top + dims.viewport_rows as StableRowIndex;
    pane.with_lines_mut(screen, &mut reader);
    reader.rows.resize(dims.viewport_rows, 0);
    Screen {
        rows: reader.rows,
        own_bar: is_own_bar(&reader.ends),
    }
}

impl TermWindow {
    /// Reads the screen of a program that draws its own, to tell how far it
    /// scrolled since the last time
    fn follow_pane(&self, pane: &Arc<dyn Pane>) {
        let pane_id = pane.pane_id();
        if self.pane_state(pane_id).overlay.is_some() {
            return;
        }
        if !pane.is_alt_screen_active() {
            self.pane_state(pane_id).followed = None;
            return;
        }
        let now = Instant::now();
        let dims = pane.get_dimensions();
        // Before reading the rows: what is written after is seen next time
        let seqno = pane.get_current_seqno();
        let mut state = self.pane_state(pane_id);
        match &mut state.followed {
            Some(followed) if followed.seqno == seqno => followed.follow.check_wheel(now),
            Some(followed) => {
                let screen = read_screen(pane, &dims);
                followed.follow.update(dims.cols, screen.rows, now);
                followed.own_bar = screen.own_bar;
                followed.seqno = seqno;
                followed.at = now;
            }
            None => {
                let screen = read_screen(pane, &dims);
                state.followed = Some(FollowedPane {
                    follow: Follow::new(dims.cols, screen.rows),
                    own_bar: screen.own_bar,
                    seqno,
                    at: now,
                    has_transcript: false,
                    checked_program: None,
                });
            }
        }
    }

    /// Output in a pane: with more than a screenful between two looks at it,
    /// it couldn't be followed. Programs scroll in several steps between two
    /// frames, so while the wheel turns none of them is left out.
    pub fn follow_pane_output(&self, pane_id: PaneId, visible: bool) {
        let due = self
            .pane_state
            .borrow()
            .get(&pane_id)
            .and_then(|state| state.followed.as_ref())
            .map_or(false, |f| {
                let interval = match visible {
                    true if f.follow.is_turning(Instant::now()) => Duration::ZERO,
                    true => SHOWN_PANE_INTERVAL,
                    false => HIDDEN_PANE_INTERVAL,
                };
                f.at.elapsed() >= interval
            });
        if due {
            if let Some(pane) = Mux::get().get_pane(pane_id) {
                self.follow_pane(&pane);
            }
        }
    }

    fn scroll_extent(&self, pane: &Arc<dyn Pane>) -> Option<Extent> {
        let pane_id = pane.pane_id();
        if pane.is_alt_screen_active() {
            self.follow_pane(pane);
            let mut state = self.pane_state(pane_id);
            if state.overlay.is_some() {
                return None;
            }
            let followed = state.followed.as_mut()?;
            if followed.own_bar {
                return None;
            }
            if !followed.follow.has_moved() && !followed.has_transcript {
                let due = followed
                    .checked_program
                    .map_or(true, |at| at.elapsed() >= CHECK_PROGRAM_INTERVAL);
                if due {
                    followed.checked_program = Some(Instant::now());
                    followed.has_transcript = has_transcript(pane);
                }
                if !followed.has_transcript {
                    return None;
                }
            }
            return followed.follow.extent();
        }
        self.pane_state(pane_id).followed = None;
        let dims = pane.get_dimensions();
        if dims.scrollback_rows <= dims.viewport_rows {
            return None;
        }
        let top = self.get_viewport(pane_id).unwrap_or(dims.physical_top);
        Some(Extent {
            total: dims.scrollback_rows as f32,
            view: dims.viewport_rows as f32,
            above: (top - dims.scrollback_top).max(0) as f32,
        })
    }

    /// `area` is the pane's background, up to the edges of the terminal
    pub fn paint_scroll_bar(
        &mut self,
        pos: &PositionedPane,
        area: RectF,
        layers: &mut TripleLayerQuadAllocator,
    ) -> anyhow::Result<()> {
        if !self.show_scroll_bar {
            return Ok(());
        }
        let pane_id = pos.pane.pane_id();
        let extent = self.scroll_extent(&pos.pane);
        let scrolled = match &mut self.pane_state(pane_id).followed {
            Some(followed) => followed.follow.take_answer(),
            None => false,
        };
        if scrolled {
            self.scroll_bar.scrolled(pane_id);
        }
        self.drive_scroll_bar(&pos.pane);
        let Some(extent) = extent else {
            return Ok(());
        };

        let scale = self.dimensions.dpi as f32 / 96.;
        let px = |v: f32| (v * scale).round().max(1.);
        let border = self.get_os_border();
        let by_split = pos.left + pos.width < self.terminal_size.cols;
        let right = if by_split {
            let cell_width = self.render_metrics.cell_size.width as f32;
            self.padding_left_top().0
                + border.left.get() as f32
                + (pos.left + pos.width) as f32 * cell_width
        } else {
            let insets = self.content_card_insets(self.dimensions.dpi);
            let sidebar =
                self.file_sidebar_reserved_width(self.dimensions.dpi, self.dimensions.pixel_width);
            let edge = self.dimensions.pixel_width as f32
                - (border.right.get() + insets.right + sidebar) as f32;
            area.max_x().min(edge)
        }
        .round();
        let top = (area.min_y() + px(PAD)).round();
        let height = (area.max_y() - px(PAD)).round() - top;
        if height < px(PAD) * 4. {
            return Ok(());
        }
        let thumb_height = (height * extent.view / extent.total)
            .max(self.min_scroll_bar_height())
            .min(height * 0.9)
            .round();
        let room = height - thumb_height;
        let scrolled = (extent.above / (extent.total - extent.view)).clamp(0., 1.);
        let drag = self.scroll_bar.drag.as_ref();
        let thumb_top = match drag.filter(|drag| drag.pane_id == pane_id) {
            Some(drag) => drag.thumb_top.clamp(top, top + room),
            None => top + room * scrolled,
        }
        .round();

        let grab = px(if by_split { GRAB_BY_SPLIT } else { GRAB });
        let bar = Bar {
            pane_id,
            right,
            grab_left: right - grab,
            pane_top: area.min_y(),
            pane_bottom: area.max_y(),
            top,
            height,
            thumb_top,
            thumb_height,
            extent,
        };
        self.scroll_bar.bars.push(bar);
        self.ui_items.push(UIItem {
            x: bar.grab_left.max(0.) as usize,
            y: area.min_y().max(0.) as usize,
            width: grab as usize,
            height: area.height().max(0.) as usize,
            item_type: UIItemType::ScrollBar(pane_id),
        });

        if self.scroll_bar.pane_id != Some(pane_id) {
            return Ok(());
        }
        let now = Instant::now();
        self.update_next_frame_time(self.scroll_bar.next_frame(now));
        let visible = self.scroll_bar.shown.at(now);
        let hot = self.scroll_bar.hot.at(now);
        if visible <= 0. {
            return Ok(());
        }

        let inset = px(if by_split { INSET_BY_SPLIT } else { INSET });
        let thin = px(1.);
        let x = right - inset - thin;
        if hot > 0. {
            let track = self
                .scroll_bar_track_color()
                .mul_alpha(0.22 * hot * visible);
            self.paint_faded_line(layers, x, top, thin, height, height * 0.08, track)?;
        }
        let color = self.tab_line_color().mul_alpha(visible);
        let fade = px(FADE_ENDS).min(thumb_height * 0.45);
        self.paint_faded_line(layers, x, thumb_top, thin, thumb_height, fade, color)?;
        if hot > 0. {
            // As thick again, to the left
            let thicker = px(2.) - thin;
            self.paint_faded_line(
                layers,
                x - thicker,
                thumb_top,
                thicker,
                thumb_height,
                fade,
                color.mul_alpha(hot),
            )?;
        }
        Ok(())
    }

    fn scroll_bar_track_color(&mut self) -> LinearRgba {
        self.config
            .ui_colors
            .as_ref()
            .and_then(|ui| ui.text_tertiary)
            .map(|color| color.to_linear())
            .unwrap_or_else(|| self.palette().foreground.to_linear())
    }

    /// An upright line whose ends fade out over `fade` pixels
    fn paint_faded_line(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        fade: f32,
        color: LinearRgba,
    ) -> anyhow::Result<()> {
        const LAYER: usize = 2;
        const MOST_STEPS: f32 = 32.;
        let steps = fade.min(MOST_STEPS).floor();
        let step = if steps > 0. {
            (fade / steps).floor()
        } else {
            0.
        };
        for i in 0..steps as usize {
            let color = color.mul_alpha((i as f32 + 0.5) / steps);
            let from = i as f32 * step;
            for y in [y + from, y + height - from - step] {
                self.filled_rectangle(layers, LAYER, euclid::rect(x, y, width, step), color)?;
            }
        }
        let faded = steps * step;
        let rest = euclid::rect(x, y + faded, width, height - 2. * faded);
        self.filled_rectangle(layers, LAYER, rest, color)?;
        Ok(())
    }

    /// The mouse moved, or left the window: the bar comes and goes
    pub fn scroll_bar_mouse_moved(&mut self, event: Option<&MouseEvent>, context: &dyn WindowOps) {
        if !self.show_scroll_bar || self.scroll_bar.drag.as_ref().map_or(false, |d| d.held) {
            return;
        }
        let scale = self.dimensions.dpi as f32 / 96.;
        let near = event.and_then(|event| {
            let (x, y) = (event.coords.x as f32, event.coords.y as f32);
            // Not under the sidebar and the like
            if !matches!(
                self.resolve_ui_item(event).map(|item| item.item_type),
                None | Some(UIItemType::ScrollBar(_) | UIItemType::Split(_))
            ) {
                return None;
            }
            self.scroll_bar
                .bars
                .iter()
                .find(|bar| {
                    x >= bar.right - NEAR * scale
                        && x <= bar.right + NEAR_OUTSIDE * scale
                        && y >= bar.pane_top
                        && y < bar.pane_bottom
                })
                .map(|bar| (bar.pane_id, x >= bar.grab_left))
        });

        let now = Instant::now();
        let was = (self.scroll_bar.shown.near, self.scroll_bar.hot.to);
        let other_pane = near.map_or(false, |(pane_id, _)| self.scroll_bar.turn_to(pane_id));
        let appears = near.is_some() && self.scroll_bar.shown.at(now) <= 0.;
        self.scroll_bar.shown.mouse(near.is_some(), now);
        let hot = near.map_or(false, |(_, hot)| hot);
        self.scroll_bar
            .hot
            .go(if hot { 1. } else { 0. }, THICKEN, now);
        if appears {
            // Something else may be on the screen of the program by now
            if let Some(followed) = &mut self.pane_state(near.unwrap().0).followed {
                followed.follow.resume_here();
            }
        }
        if other_pane || was != (self.scroll_bar.shown.near, self.scroll_bar.hot.to) {
            context.invalidate();
        }
    }

    pub fn mouse_event_scroll_bar(
        &mut self,
        item: UIItem,
        pane_id: PaneId,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        context.set_cursor(Some(CursorIcon::Default));
        if event.kind != WMEK::Press(MousePress::Left) {
            return;
        }
        let Some(bar) = self.scroll_bar.bar(pane_id) else {
            return;
        };
        let y = event.coords.y as f32;
        let slack = 4. * self.dimensions.dpi as f32 / 96.;
        let on_thumb = y >= bar.thumb_top - slack && y <= bar.thumb_top + bar.thumb_height + slack;
        self.scroll_bar.drag = Some(Drag {
            pane_id,
            grabbed_at: if on_thumb {
                y - bar.thumb_top
            } else {
                bar.thumb_height / 2.
            },
            thumb_top: bar.thumb_top,
            held: true,
            drive: Drive::default(),
        });
        if !on_thumb {
            self.pull_scroll_bar(y);
        }
        self.dragging.replace((item, event));
        context.invalidate();
    }

    pub fn drag_scroll_bar(
        &mut self,
        item: UIItem,
        start_event: MouseEvent,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        self.pull_scroll_bar(event.coords.y as f32);
        self.dragging.replace((item, start_event));
        context.invalidate();
    }

    pub fn scroll_bar_released(&mut self, event: &MouseEvent, context: &dyn WindowOps) {
        if let Some(drag) = &mut self.scroll_bar.drag {
            drag.held = false;
            let pane = Mux::get().get_pane(drag.pane_id);
            if !pane.map_or(false, |pane| pane.is_alt_screen_active()) {
                self.scroll_bar.drag = None;
            }
        }
        self.scroll_bar_mouse_moved(Some(event), context);
        context.invalidate();
    }

    /// Something else is to be scrolled now, or typed into the program
    pub fn let_go_of_scroll_bar(&mut self) {
        if self.scroll_bar.drag.as_ref().map_or(false, |d| !d.held) {
            self.scroll_bar.drag = None;
        }
    }

    /// The mouse is at `y`, with the thumb in its grip
    fn pull_scroll_bar(&mut self, y: f32) {
        let Some(drag) = &self.scroll_bar.drag else {
            return;
        };
        let (pane_id, thumb_top) = (drag.pane_id, y - drag.grabbed_at);
        let Some(bar) = self.scroll_bar.bar(pane_id) else {
            return;
        };
        let fraction = bar.fraction_at(thumb_top);
        let above = fraction * (bar.extent.total - bar.extent.view);
        let Some(pane) = self.scroll_bar_pane(pane_id) else {
            return;
        };
        let alt_screen = pane.is_alt_screen_active();
        let goal = if !alt_screen {
            let dims = pane.get_dimensions();
            let row = dims.scrollback_top + above.round() as StableRowIndex;
            self.set_viewport(pane_id, Some(row), dims);
            None
        } else if fraction <= 0. {
            Some(Goal::Top)
        } else if fraction >= 1. {
            Some(Goal::Bottom)
        } else {
            let state = self.pane_state(pane_id);
            state
                .followed
                .as_ref()
                .map(|followed| Goal::Pos(followed.follow.pos_for(above)))
        };
        if let Some(drag) = &mut self.scroll_bar.drag {
            drag.thumb_top = thumb_top;
            if let Some(goal) = goal {
                drag.drive.go(goal);
            }
        }
    }

    /// The pane as it is shown: copy mode has the pane_id of what it covers
    fn scroll_bar_pane(&self, pane_id: PaneId) -> Option<Arc<dyn Pane>> {
        self.get_panes_to_render()
            .into_iter()
            .map(|pos| pos.pane)
            .find(|pane| pane.pane_id() == pane_id)
    }

    /// Turns the wheel of the program for the thumb
    fn drive_scroll_bar(&mut self, pane: &Arc<dyn Pane>) {
        let pane_id = pane.pane_id();
        let Some(mut drag) = self.scroll_bar.drag.take() else {
            return;
        };
        if drag.pane_id != pane_id || !pane.is_alt_screen_active() {
            self.scroll_bar.drag = Some(drag);
            return;
        }
        let now = Instant::now();
        let (step, region) = match &mut self.pane_state(pane_id).followed {
            Some(followed) => (
                drag.drive.step(&mut followed.follow, now),
                followed.follow.region(),
            ),
            None => (Step::Done, 0..0),
        };
        match step {
            Step::Done if !drag.held => return,
            Step::Done | Step::Wait => {}
            Step::Turn { up, notches } => {
                let event = wezterm_term::MouseEvent {
                    kind: wezterm_term::MouseEventKind::Press,
                    button: if up {
                        MouseButton::WheelUp(1)
                    } else {
                        MouseButton::WheelDown(1)
                    },
                    x: pane.get_dimensions().cols / 2,
                    y: ((region.start + region.end) / 2) as i64,
                    x_pixel_offset: 0,
                    y_pixel_offset: 0,
                    modifiers: Default::default(),
                };
                for _ in 0..notches {
                    if let Err(err) = pane.mouse_event(event) {
                        log::error!("scrolling for the scroll bar: {err:#}");
                        return;
                    }
                }
            }
        }
        self.scroll_bar.drag = Some(drag);
    }

    /// The wheel was turned over a pane
    pub fn scroll_bar_wheel(&mut self, pane: &Arc<dyn Pane>, up: bool) {
        self.let_go_of_scroll_bar();
        self.with_followed(pane, |followed, now| {
            if followed.may_scroll(up) {
                followed.follow.ask(up, now);
            }
            followed.follow.wheel(up, now);
        });
    }

    /// A key was sent to the program in a pane
    pub fn scroll_bar_key(&mut self, pane: &Arc<dyn Pane>, key: KeyCode, mods: Modifiers) {
        let Some(key) = scroll_key(key, mods) else {
            return;
        };
        self.with_followed(pane, |followed, now| match key {
            ScrollKey::Rows { up } if followed.may_scroll(up) => followed.follow.ask(up, now),
            ScrollKey::Page { up } if followed.may_scroll(up) => {
                followed.follow.ask_for_page(up, now)
            }
            _ => {}
        });
    }

    /// Something was typed or pasted into a pane. That takes a transcript
    /// back to its end.
    pub fn scroll_bar_input(&mut self, pane: &Arc<dyn Pane>) {
        self.let_go_of_scroll_bar();
        self.with_followed(pane, |followed, now| {
            if followed.has_transcript && !followed.follow.at_bottom() {
                followed.follow.ask(false, now);
            }
        });
    }

    fn with_followed(&self, pane: &Arc<dyn Pane>, f: impl FnOnce(&mut FollowedPane, Instant)) {
        if self.show_scroll_bar && pane.is_alt_screen_active() {
            if let Some(followed) = &mut self.pane_state(pane.pane_id()).followed {
                f(followed, Instant::now());
            }
        }
    }

    /// The viewport of a pane was moved, which only the user does
    pub fn scroll_bar_viewport_moved(&mut self, pane_id: PaneId) {
        if self.show_scroll_bar {
            self.scroll_bar.scrolled(pane_id);
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn comes_and_goes() {
        let ms = |ms: u64| Duration::from_millis(ms);
        let start = Instant::now();
        let mut shown = Shown::new();
        assert_eq!(shown.at(start), 0.);
        assert_eq!(shown.next_frame(start), None);

        // Scrolled, and again after 2 seconds
        shown.show(start);
        assert_eq!(shown.next_frame(start), Some(start + FRAME));
        let t = start + ms(2000);
        assert_eq!(shown.at(t), 1.);
        assert_eq!(shown.next_frame(t), Some(start + FADE_OUT_AFTER));
        shown.show(t);
        assert_eq!(shown.at(t), 1.);
        assert_eq!(shown.at(t + FADE_OUT_AFTER), 1.);
        let half = shown.at(t + FADE_OUT_AFTER + FADE_OUT / 2);
        assert!((half - 0.5).abs() < 0.01, "{}", half);
        let t = t + FADE_OUT_AFTER + FADE_OUT;
        assert_eq!(shown.at(t), 0.);
        assert_eq!(shown.next_frame(t), None);

        // It stays while the mouse is near, however long ago it was scrolled
        shown.mouse(true, t);
        let t = t + ms(60_000);
        assert_eq!(shown.at(t), 1.);
        assert_eq!(shown.next_frame(t), None);
        shown.mouse(false, t);
        assert_eq!(shown.at(t + FADE_OUT_AFTER), 1.);
        // A mouse that moves elsewhere doesn't keep it
        shown.mouse(false, t + ms(2000));
        assert_eq!(shown.at(t + FADE_OUT_AFTER + FADE_OUT), 0.);
    }

    #[test]
    fn keys_that_scroll() {
        let none = Modifiers::NONE;
        assert_eq!(
            scroll_key(KeyCode::PageUp, none),
            Some(ScrollKey::Page { up: true })
        );
        assert_eq!(
            scroll_key(KeyCode::DownArrow, Modifiers::SHIFT),
            Some(ScrollKey::Rows { up: false })
        );
        assert_eq!(
            scroll_key(KeyCode::Char('d'), Modifiers::CTRL),
            Some(ScrollKey::Page { up: false })
        );
        assert_eq!(scroll_key(KeyCode::Char('d'), none), None);
        assert_eq!(scroll_key(KeyCode::Enter, none), None);
    }

    #[test]
    fn a_bar_is_longer_than_a_box() {
        let rows = |bar: usize| -> Vec<bool> { (0..40).map(|i| i < bar).collect() };
        assert!(is_own_bar(&rows(34)));
        // Such as the welcome of Claude Code
        assert!(!is_own_bar(&rows(12)));
        assert!(!is_own_bar(&rows(0)));
    }
}
