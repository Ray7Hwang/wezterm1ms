//! What moves in the tab bar and the sidebar (ui_motion, pointer_light):
//! the highlights that slide from one thing to the next, the panel of the
//! sidebar, and the light under the mouse. The terminal never moves.
//!
//! Everything is on a spring, worked out from the time that passed, so that
//! it is where it should be however many frames were painted. Sent somewhere
//! else on the way, it goes on from where it is, at the speed it has. The
//! window is painted again and again only until all of it has arrived.

use crate::termwindow::box_model::ComputedElement;
use mux::tab::TabId;
use std::cell::Cell;
use std::time::{Duration, Instant};
use window::{MouseEvent, RectF, WindowOps};

/// The light goes out when the mouse is this far inside of a card, in
/// pixels at 96 dpi
const LIGHT_REACH: f32 = 46.;

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    /// How fast it goes, in radians per second
    omega: f32,
    /// 1 stops without going too far; less goes a little too far, and back
    damping: f32,
    /// What is too little to be seen
    rest: f32,
}

/// The highlights of the tabs and of the sidebar's buttons, in pixels
const HIGHLIGHT: Spring = Spring {
    omega: 36.,
    damping: 0.86,
    rest: 0.2,
};
/// The panel of the sidebar, 1 being all of its width
const PANEL: Spring = Spring {
    omega: 34.,
    damping: 0.95,
    rest: 0.0005,
};
/// The light, in pixels
const LIGHT: Spring = Spring {
    omega: 48.,
    damping: 1.,
    rest: 0.5,
};
/// What comes and goes, 1 being all there
const FADE: Spring = Spring {
    omega: 40.,
    damping: 1.,
    rest: 0.004,
};

impl Spring {
    /// Where something is and how fast, `t` seconds after it left `from`
    /// for 0 at `speed`
    fn sample(&self, from: f32, speed: f32, t: f32) -> (f32, f32) {
        let Spring { omega, damping, .. } = *self;
        let decay = (-damping * omega * t).exp();
        if damping >= 1. {
            let c = speed + omega * from;
            ((from + c * t) * decay, (speed - omega * c * t) * decay)
        } else {
            let wave = omega * (1. - damping * damping).sqrt();
            let b = (speed + damping * omega * from) / wave;
            let (sin, cos) = (wave * t).sin_cos();
            (
                (from * cos + b * sin) * decay,
                (speed * cos - (damping * omega * b + wave * from) * sin) * decay,
            )
        }
    }

    /// When it is as good as there
    fn settles_after(&self, from: f32, speed: f32) -> Duration {
        let far = from.abs() + speed.abs() / self.omega;
        if far <= self.rest {
            return Duration::ZERO;
        }
        // A bit more than what the decay alone would need, for the part that
        // grows with the time
        Duration::from_secs_f32((far / self.rest).ln() * 1.3 / (self.damping * self.omega))
    }
}

/// A number on its way to another one
#[derive(Debug, Clone, Copy)]
pub struct Moving {
    spring: Spring,
    from: f32,
    speed: f32,
    to: f32,
    start: Instant,
    takes: Duration,
}

impl Moving {
    fn new(spring: Spring, at: f32) -> Self {
        Self {
            spring,
            from: at,
            speed: 0.,
            to: at,
            start: Instant::now(),
            takes: Duration::ZERO,
        }
    }

    fn sample(&self, now: Instant) -> (f32, f32) {
        if !self.is_moving(now) {
            return (self.to, 0.);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        let (left, speed) = self.spring.sample(self.from - self.to, self.speed, t);
        (self.to + left, speed)
    }

    pub fn at(&self, now: Instant) -> f32 {
        self.sample(now).0
    }

    pub fn speed(&self, now: Instant) -> f32 {
        self.sample(now).1
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        // Without the first part a jump, which starts a little after the `now`
        // of the paint that it is for, would count as going on
        !self.takes.is_zero() && now < self.start + self.takes
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn jump(&mut self, to: f32) {
        *self = Self::new(self.spring, to);
    }

    pub fn go(&mut self, to: f32, now: Instant) {
        if self.to == to {
            return;
        }
        let (from, speed) = self.sample(now);
        *self = Self {
            spring: self.spring,
            from,
            speed,
            to,
            start: now,
            takes: self.spring.settles_after(from - to, speed),
        };
    }

    fn send(&mut self, to: f32, now: Instant, slide: bool) {
        if slide {
            self.go(to, now);
        } else {
            self.jump(to);
        }
    }
}

/// A highlight that goes from one thing in a row to the next
#[derive(Debug, Clone, Copy)]
pub struct Highlight {
    /// What it is on
    on: Option<usize>,
    start: Moving,
    length: Moving,
    seen: Moving,
}

impl Highlight {
    fn new() -> Self {
        Self {
            on: None,
            start: Moving::new(HIGHLIGHT, 0.),
            length: Moving::new(HIGHLIGHT, 0.),
            seen: Moving::new(FADE, 0.),
        }
    }

    /// Puts it on something that starts there and is that long, or takes it
    /// away. When what it is on moves by itself, it stays on it: only from
    /// one thing to another does it slide.
    pub fn put_on(&mut self, target: Option<(usize, f32, f32)>, now: Instant, moves: bool) {
        let Some((on, start, length)) = target else {
            self.seen.send(0., now, moves);
            if self.seen.at(now) <= 0. {
                self.on = None;
            }
            return;
        };
        let slide = moves
            && self.on.is_some()
            && (self.on != Some(on) || self.start.is_moving(now) || self.length.is_moving(now));
        self.on = Some(on);
        self.start.send(start, now, slide);
        self.length.send(length, now, slide);
        self.seen.send(1., now, moves);
    }

    /// Where it starts and ends, and how much of it is to be seen. The
    /// faster it goes the longer it is, up to `stretch`.
    pub fn at(&self, now: Instant, stretch: f32) -> Option<(f32, f32, f32)> {
        let seen = self.seen.at(now).clamp(0., 1.);
        if self.on.is_none() || seen <= 0. {
            return None;
        }
        let more = (self.start.speed(now).abs() * 0.008).min(stretch) / 2.;
        let start = self.start.at(now);
        Some((start - more, start + self.length.at(now) + more, seen))
    }

    pub fn is_moving(&self, now: Instant) -> bool {
        [self.start, self.length, self.seen]
            .iter()
            .any(|m| m.is_moving(now))
    }
}

/// The light under the mouse
#[derive(Debug, Clone, Copy)]
struct Light {
    x: Moving,
    y: Moving,
    on: Moving,
}

pub struct UiMotion {
    pub active_tab: Highlight,
    pub hovered_tab: Highlight,
    pub view_button: Highlight,
    /// 1 with the panel of the sidebar out, 0 with it put in
    panel: Option<Moving>,
    /// The panel on its way in: what is on it, and where it was
    pub leaving_panel: Option<(RectF, Vec<ComputedElement>)>,
    light: Light,
    /// Something moved in the last paint
    pub going_on: Cell<bool>,
}

impl UiMotion {
    pub fn new() -> Self {
        Self {
            active_tab: Highlight::new(),
            hovered_tab: Highlight::new(),
            view_button: Highlight::new(),
            panel: None,
            leaving_panel: None,
            light: Light {
                x: Moving::new(LIGHT, 0.),
                y: Moving::new(LIGHT, 0.),
                on: Moving::new(FADE, 0.),
            },
            going_on: Cell::new(false),
        }
    }

    /// How much of the panel is out
    pub fn panel_out(&mut self, out: bool, now: Instant, moves: bool) -> f32 {
        let to = if out { 1. } else { 0. };
        let panel = self.panel.get_or_insert_with(|| Moving::new(PANEL, to));
        panel.send(to, now, moves);
        panel.at(now)
    }

    pub fn panel_is_moving(&self, now: Instant) -> bool {
        self.panel.map_or(false, |panel| panel.is_moving(now))
    }

    /// Where the light is, and how bright
    pub fn light_at(&self, now: Instant) -> Option<(f32, f32, f32)> {
        let on = self.light.on.at(now).clamp(0., 1.);
        (on > 0.).then(|| (self.light.x.at(now), self.light.y.at(now), on))
    }

    pub fn light_is_moving(&self, now: Instant) -> bool {
        let Light { x, y, on } = &self.light;
        [x, y, on].iter().any(|m| m.is_moving(now))
    }
}

pub fn highlight_id(tab: TabId) -> usize {
    tab as usize
}

impl crate::TermWindow {
    /// What this is about is there only with the cards
    pub fn has_cards(&self) -> bool {
        crate::termwindow::render::card::card_gap(&self.config, self.dimensions.dpi) > 0
    }

    pub fn ui_moves(&self) -> bool {
        self.config.ui_motion && self.has_cards()
    }

    /// Something isn't there yet: paint again as soon as the next frame is
    /// due (max_fps)
    pub fn keep_moving(&self) {
        self.motion.borrow().going_on.set(true);
        self.update_next_frame_time(Some(Instant::now()));
    }

    /// The mouse moved, or left the window. Nothing is painted for a mouse
    /// that moves over the terminal.
    pub fn light_follows_mouse(&mut self, event: Option<&MouseEvent>, context: &dyn WindowOps) {
        if !self.config.pointer_light || !self.has_cards() {
            return;
        }
        let now = Instant::now();
        let scale = self.dimensions.dpi as f32 / 96.;
        let at = event
            .map(|event| (event.coords.x as f32, event.coords.y as f32))
            .filter(|&(x, y)| {
                let panel = self.file_sidebar_geometry().and_then(|g| g.panel);
                let reach = LIGHT_REACH * scale;
                std::iter::once(self.content_area())
                    .chain(panel)
                    .all(|card| {
                        x < card.min_x() + reach
                            || x > card.max_x() - reach
                            || y < card.min_y() + reach
                            || y > card.max_y() - reach
                    })
            });
        let moves = self.config.ui_motion;
        let motion = &mut *self.motion.borrow_mut();
        let light = &mut motion.light;
        let was = (light.x.target(), light.y.target(), light.on.target());
        match at {
            Some((x, y)) => {
                // Where it wasn't on it comes on, rather than fly there
                let slide = moves && light.on.at(now) > 0.05;
                light.x.send(x, now, slide);
                light.y.send(y, now, slide);
                light.on.send(1., now, moves);
            }
            None => light.on.send(0., now, moves),
        }
        if was != (light.x.target(), light.y.target(), light.on.target()) {
            context.invalidate();
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn it_arrives_and_stops() {
        for spring in [HIGHLIGHT, LIGHT] {
            let mut x = Moving::new(spring, 0.);
            let start = Instant::now();
            x.go(300., start);
            assert_eq!(x.at(start), 0.);
            assert!(x.at(after(start, 30)) > 20.);
            // The jump at the end, when it is taken to be there, isn't seen
            let last = start + x.takes - Duration::from_micros(100);
            assert!((x.at(last) - 300.).abs() < 1., "{}", x.at(last));
            assert!(x.takes < Duration::from_millis(400), "{:?}", x.takes);
            assert_eq!(x.at(start + x.takes), 300.);
            assert!(!x.is_moving(start + x.takes));
        }
    }

    #[test]
    fn it_goes_on_from_where_it_is() {
        let mut x = Moving::new(HIGHLIGHT, 0.);
        let start = Instant::now();
        x.go(300., start);
        let turn = after(start, 40);
        let (at, speed) = x.sample(turn);
        x.go(0., turn);
        let (at_now, speed_now) = x.sample(turn);
        assert!((at - at_now).abs() < 0.01 && (speed - speed_now).abs() < 1.);
        assert!(speed > 0.);
    }

    #[test]
    fn a_highlight_slides_only_to_something_else() {
        let mut on = Highlight::new();
        let start = Instant::now();
        let at = |on: &Highlight, now| on.at(now, 0.).map(|(from, to, _)| (from, to));
        on.put_on(Some((1, 10., 100.)), start, true);
        assert_eq!(at(&on, after(start, 1)), Some((10., 110.)));
        // The tab became longer
        on.put_on(Some((1, 10., 150.)), after(start, 500), true);
        assert_eq!(at(&on, after(start, 501)), Some((10., 160.)));
        // Another tab
        on.put_on(Some((2, 200., 100.)), after(start, 600), true);
        assert_eq!(at(&on, after(start, 600)), Some((10., 160.)));
        assert_eq!(at(&on, after(start, 1600)), Some((200., 300.)));
        // Without motion
        on.put_on(Some((1, 10., 100.)), after(start, 1700), false);
        assert_eq!(at(&on, after(start, 1700)), Some((10., 110.)));
        assert!(!on.is_moving(after(start, 1700)));
        // Nor for the paint that put it there, a moment before
        assert!(!on.is_moving(start));
    }
}
