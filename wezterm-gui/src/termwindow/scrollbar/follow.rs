//! Where a program that draws its own screen has scrolled to (261223).
//!
//! Claude Code, Codex, less and vim use the alternate screen, which has no
//! scrollback: the terminal is only ever given the rows on the screen. But
//! when the program scrolls, the same rows come back further up or down, and
//! that tells by how much. The rows are kept, as hashes, to find the place
//! again after something else was on the screen.
//!
//! What was never on the screen can only be guessed at: more than nothing,
//! until the program stops scrolling at its top.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::time::{Duration, Instant};

/// The text of a row, as a hash. 0 is a blank row.
pub type Row = u64;

/// How many rows are kept to find the place again
const MAX_KEPT: usize = 100_000;
/// The rows of the program that stay in place, such as its input box, get
/// a row taller or shorter at times: this close to the end is the end
const SLACK: isize = 3;
/// Rows at the top of the screen that may stay in place, for a title
const MAX_HEADER: usize = 3;
/// This many blank rows in a row: the output doesn't fill the screen yet
const LOOSE: usize = 5;
/// How long the program has to scroll before it counts as unable to
const NO_ANSWER: Duration = Duration::from_millis(700);
/// What comes within this long of the wheel is an answer to it
const ANSWER: Duration = Duration::from_millis(1000);

pub fn hash_row(text: &str) -> Row {
    use std::hash::{Hash, Hasher};
    let text = text.trim_end();
    if text.is_empty() {
        return 0;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish().max(1)
}

fn filled(rows: &[Row]) -> usize {
    rows.iter().filter(|row| **row != 0).count()
}

/// The output doesn't fill the screen: there is nothing above it
fn is_loose(rows: &[Row]) -> bool {
    rows.split(|row| *row != 0)
        .any(|blank| blank.len() >= LOOSE)
}

/// Mostly the same rows in the same places
fn is_similar(old: &[Row], new: &[Row]) -> bool {
    let same = old
        .iter()
        .zip(new)
        .filter(|(a, b)| a == b && **a != 0)
        .count();
    same > 0 && same * 2 >= filled(old).min(filled(new))
}

/// A session that didn't fill the screen does so now, with its beginning no
/// longer at the top: there is more above, but not how much
fn has_outgrown(old: &[Row], new: &[Row]) -> bool {
    if !is_loose(old) || is_loose(new) {
        return false;
    }
    let first: Vec<usize> = (0..old.len())
        .filter(|&i| old[i] != 0)
        .take(MAX_HEADER + 1)
        .collect();
    let still = first.iter().filter(|&&i| old[i] == new[i]).count();
    still * 2 < first.len()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shift {
    /// How many rows further down in the output the screen is now
    by: isize,
    /// The rows of the new screen that were on the old one
    matched: Range<usize>,
}

/// By how much the program scrolled, from the rows that were there before
fn find_shift(old: &[Row], new: &[Row]) -> Option<Shift> {
    let n = new.len();
    if old.len() != n {
        return None;
    }
    let first_changed = (0..n).find(|&i| old[i] != new[i])?;
    if filled(&new[..first_changed]) > MAX_HEADER {
        // Something further down moved, such as the input box in a session
        // that doesn't fill the screen yet
        return None;
    }
    let mut times: HashMap<Row, usize> = HashMap::new();
    for row in new {
        *times.entry(*row).or_default() += 1;
    }
    // Rows like rules and lone braces are everywhere
    let telling: Vec<usize> = (0..n)
        .filter(|&i| old[i] != new[i] && new[i] != 0 && times[&new[i]] <= 2)
        .collect();

    let mut best: Option<(usize, Shift)> = None;
    for distance in 1..n as isize {
        for by in [distance, -distance] {
            let mut count = 0;
            let mut matched = 0..0;
            for &i in &telling {
                let from = i as isize + by;
                if from >= 0 && from < n as isize && old[from as usize] == new[i] {
                    if count == 0 {
                        matched.start = i;
                    }
                    matched.end = i + 1;
                    count += 1;
                }
            }
            if count > best.as_ref().map_or(0, |(count, _)| *count) {
                best = Some((count, Shift { by, matched }));
            }
        }
    }
    let (count, shift) = best?;
    let expected = telling.len().saturating_sub(shift.by.unsigned_abs());
    (count >= 3 && count * 2 >= expected && count * 5 >= telling.len()).then_some(shift)
}

/// The rows seen so far, by their place in the output
#[derive(Debug, Clone, Default)]
struct Kept {
    first: isize,
    rows: VecDeque<Row>,
}

impl Kept {
    fn end(&self) -> isize {
        self.first + self.rows.len() as isize
    }

    fn set(&mut self, at: isize, row: Row) {
        if self.rows.is_empty() {
            self.first = at;
        }
        while at < self.first {
            self.rows.push_front(0);
            self.first -= 1;
        }
        while at >= self.end() {
            self.rows.push_back(0);
        }
        self.rows[(at - self.first) as usize] = row;
        while self.rows.len() > MAX_KEPT {
            // Away from the end that is being written to
            if at - self.first > MAX_KEPT as isize / 2 {
                self.rows.pop_front();
                self.first += 1;
            } else {
                self.rows.pop_back();
            }
        }
    }

    fn truncate(&mut self, end: isize) {
        self.rows.truncate((end - self.first).max(0) as usize);
    }
}

/// What a scroll bar has to show, in rows
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extent {
    pub total: f32,
    pub view: f32,
    /// Rows above the view
    pub above: f32,
}

/// The output of the program, and where in it the screen is. Places are
/// rows of the output, with 0 where following it began.
#[derive(Debug, Clone)]
struct View {
    kept: Kept,
    /// The place of the first row of the screen
    pos: isize,
    /// The rows of the screen that scroll
    region: Range<usize>,
    /// What has been on the screen
    seen: Range<isize>,
    /// Rows beyond that, as far as can be told
    above: isize,
    below: isize,
    /// The program didn't scroll further up from here
    top: Option<isize>,
    /// It has scrolled: `region` is known
    moved: bool,
    /// The rows below `region` that stayed the last time it scrolled
    stayed: Vec<(usize, Row)>,
    /// Those that did so more than once: the input box
    foot: Vec<Row>,
}

impl View {
    fn new(screen: &[Row]) -> Self {
        let n = screen.len();
        let mut view = Self {
            kept: Kept::default(),
            pos: 0,
            region: 0..n,
            seen: 0..n as isize,
            above: 0,
            below: 0,
            top: is_loose(screen).then_some(0),
            moved: false,
            stayed: vec![],
            foot: vec![],
        };
        view.store(screen);
        view
    }

    fn view_rows(&self) -> isize {
        self.region.len() as isize
    }

    fn rows_above_seen(&self) -> isize {
        if self.top.is_some() {
            0
        } else {
            self.above.max(self.view_rows())
        }
    }

    fn first(&self) -> isize {
        self.pos + self.region.start as isize
    }

    fn end(&self) -> isize {
        self.pos + self.region.end as isize
    }

    fn at_bottom(&self) -> bool {
        self.below == 0 && self.seen.end - self.end() <= SLACK
    }

    fn store(&mut self, screen: &[Row]) {
        for i in self.region.clone() {
            self.kept.set(self.pos + i as isize, screen[i]);
        }
        let (first, end) = (self.first(), self.end());
        if first < self.seen.start {
            self.above = (self.above - (self.seen.start - first)).max(0);
            self.seen.start = first;
        }
        if end > self.seen.end {
            self.below = (self.below - (end - self.seen.end)).max(0);
            self.seen.end = end;
        }
        if self.top.map_or(false, |top| first < top - SLACK) {
            self.top = None;
        }
    }

    /// False when it was the input box that got taller or shorter
    fn scrolled(&mut self, shift: &Shift, old: &[Row], new: &[Row]) -> bool {
        let n = new.len();
        let was_at_bottom = self.at_bottom();
        let moved_along: HashSet<Row> = (0..n)
            .filter(|&i| {
                let from = i as isize + shift.by;
                from >= self.region.end as isize
                    && from < n as isize
                    && old[from as usize] == new[i]
                    && old[i] != new[i]
                    && self.foot.contains(&new[i])
            })
            .map(|i| new[i])
            .collect();
        // One row alone may be output, like a brace that happened to be in
        // the same place a few times
        let foot_moved =
            moved_along.len() >= 2 || (moved_along.len() == 1 && shift.by.abs() <= SLACK);
        if self.moved && foot_moved {
            // The input box got taller or shorter: it takes the place of
            // the output, or gives it back
            let end = self.region.end as isize - shift.by;
            self.region.end = end.clamp(self.region.start as isize + 1, n as isize) as usize;
            self.pos += shift.by;
            self.store(new);
            return false;
        }

        let mut start = 0;
        for i in 0..shift.matched.start {
            if old[i] != new[i] {
                break;
            }
            if new[i] != 0 {
                start = i + 1;
            }
        }
        let still = n - (0..n).rev().take_while(|&i| old[i] == new[i]).count();
        let entered = shift.by.max(0) as usize;
        let end = if still >= shift.matched.end && still - shift.matched.end <= entered + 4 {
            still
        } else {
            (shift.matched.end + entered).min(n)
        };
        self.region = start..end.max(start + 1);
        // Once isn't enough: Codex writes the last row before it moves the
        // others up. Such a row would take the end of the region along with
        // it on its way up.
        let stayed: Vec<(usize, Row)> = (self.region.end..n)
            .filter(|&i| new[i] != 0 && old[i] == new[i])
            .map(|i| (i, new[i]))
            .collect();
        self.foot = stayed
            .iter()
            .filter(|row| self.stayed.contains(row))
            .map(|(_, row)| *row)
            .collect();
        self.stayed = stayed;
        if !self.moved {
            // The input box was taken for output until now
            self.moved = true;
            self.seen = self.first()..self.end();
            self.kept.truncate(self.seen.end);
        }
        self.pos += shift.by;
        self.store(new);
        if was_at_bottom && shift.by > 0 {
            // More output, or what it was taken for: this is the end now
            self.seen.end = self.end();
        }
        true
    }

    /// A key for a page took it to other rows before it ever scrolled: what
    /// stayed at the top and at the bottom is what doesn't scroll
    fn paged(&mut self, up: bool, old: &[Row], new: &[Row]) {
        let n = new.len();
        let same = |i: &usize| old[*i] == new[*i];
        let start = (0..n).take_while(same).count();
        let end = n - (0..n).rev().take_while(same).count();
        self.region = if start <= MAX_HEADER { start } else { 0 }..end;
        self.moved = true;
        self.seen = self.first()..self.end();
        self.kept.truncate(self.seen.end);
        self.jumped(up, new);
    }

    /// The input box and such are where they were: it isn't a menu
    fn has_same_foot(&self, old: &[Row], new: &[Row]) -> bool {
        let below = self.region.end.min(new.len())..new.len();
        let same = below
            .clone()
            .filter(|&i| new[i] != 0 && old[i] == new[i])
            .count();
        same >= 2 && same * 2 >= filled(&new[below])
    }

    /// The wheel took it so far that none of the rows are left. All that
    /// can be told is which way, and that it was a screenful or more.
    fn jumped(&mut self, up: bool, screen: &[Row]) {
        let by = self.view_rows();
        let start = self.region.start as isize;
        if up {
            self.pos = match self.top {
                Some(top) => (self.pos - by).max(top - start),
                None => self.pos - by,
            };
        } else if self.at_bottom() {
            self.pos += by;
        } else {
            let bottom = self.seen.end + self.below - self.region.end as isize;
            self.pos = (self.pos + by).min(bottom);
        }
        self.store(screen);
    }

    /// Looks for the screen in what was kept
    fn find(&mut self, screen: &[Row]) -> bool {
        let mut rows: HashMap<Row, Option<usize>> = HashMap::new();
        for i in self.region.clone() {
            if screen[i] != 0 {
                rows.entry(screen[i])
                    .and_modify(|at| *at = None)
                    .or_insert(Some(i));
            }
        }
        rows.retain(|_, at| at.is_some());
        let mut votes: HashMap<isize, usize> = HashMap::new();
        for (k, row) in self.kept.rows.iter().enumerate() {
            if let Some(Some(i)) = rows.get(row) {
                *votes
                    .entry(self.kept.first + k as isize - *i as isize)
                    .or_default() += 1;
            }
        }
        let best = votes
            .into_iter()
            .max_by_key(|(pos, count)| (*count, -(pos - self.pos).abs()));
        let needed = (rows.len() * 2 / 5).max(rows.len().min(4)).max(2);
        match best {
            Some((pos, count)) if count >= needed => {
                self.pos = pos;
                self.store(screen);
                true
            }
            _ => false,
        }
    }

    fn extent(&self) -> Option<Extent> {
        let view = self.view_rows();
        let above_seen = self.rows_above_seen();
        let total = above_seen + (self.seen.end - self.seen.start) + self.below;
        if view <= 0 || total - view <= SLACK {
            return None;
        }
        let above = if self.at_bottom() {
            total - view
        } else {
            (above_seen + self.first() - self.seen.start).clamp(0, total - view)
        };
        Some(Extent {
            total: total as f32,
            view: view as f32,
            above: above as f32,
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Wheel {
    up: bool,
    at: Instant,
    pos: isize,
}

/// The user did something that may scroll the program
#[derive(Debug, Clone, Copy)]
struct Asked {
    up: bool,
    at: Instant,
}

#[derive(Debug)]
pub struct Follow {
    cols: usize,
    screen: Vec<Row>,
    view: View,
    /// What was followed before, to go back to when it is back
    earlier: Option<View>,
    /// The screen shows none of the output, such as while a menu is up
    lost: bool,
    lost_moved: isize,
    /// It was cleared while lost: what is there now is all of it
    lost_loose: bool,
    wheel: Option<Wheel>,
    /// Which way the wheel was turned last, by the user or for the user
    turned: Option<(bool, Instant)>,
    /// That was a key for a page or more
    by_page: bool,
    /// What the user did last, until the program scrolls that way
    asked: Option<Asked>,
    /// It did, see take_answer()
    answered: bool,
    /// How many times it went too far to follow
    pub jumps: usize,
    /// Rows that the program scrolls by for a notch of the wheel, once known
    pub rows_per_notch: Option<f32>,
    /// The most it ever were
    pub most_per_notch: f32,
}

impl Follow {
    pub fn new(cols: usize, screen: Vec<Row>) -> Self {
        Self {
            cols,
            view: View::new(&screen),
            screen,
            earlier: None,
            lost: false,
            lost_moved: 0,
            lost_loose: false,
            wheel: None,
            turned: None,
            by_page: false,
            asked: None,
            answered: false,
            jumps: 0,
            rows_per_notch: None,
            most_per_notch: 1.,
        }
    }

    pub fn update(&mut self, cols: usize, screen: Vec<Row>, now: Instant) {
        if filled(&screen) == 0 {
            // Cleared, to be drawn again
            return;
        }
        if cols != self.cols || screen.len() != self.screen.len() {
            self.resized(cols, screen);
            return;
        }
        if filled(&self.screen) == 0 {
            *self = Self::new(cols, screen);
            return;
        }
        let old = std::mem::replace(&mut self.screen, screen);
        if old != self.screen {
            let by = self.changed(&old, now);
            if self.is_asked(by, now) {
                self.asked = None;
                self.answered = true;
            }
        }
        self.check_wheel(now);
    }

    /// Gives how many rows further down in the output the screen is now
    fn changed(&mut self, old: &[Row], now: Instant) -> isize {
        let was = self.view.pos;
        let shift = find_shift(old, &self.screen);
        if !self.lost {
            match shift {
                Some(shift) if self.view.moved || !is_loose(old) => {
                    let scrolled = self.view.scrolled(&shift, old, &self.screen);
                    return if scrolled { shift.by } else { 0 };
                }
                _ if is_similar(old, &self.screen)
                    && (self.view.moved || !has_outgrown(old, &self.screen)) =>
                {
                    self.view.store(&self.screen);
                    return 0;
                }
                _ => {}
            }
        }
        if self.view.find(&self.screen) {
            self.lost = false;
            return self.view.pos - was;
        }
        if let Some(mut earlier) = self.earlier.take() {
            if earlier.region.end <= self.screen.len() && earlier.find(&self.screen) {
                self.view = earlier;
                self.lost = false;
                return 0;
            }
            self.earlier = Some(earlier);
        }
        if let Some((up, _)) = self.turned {
            if !self.lost && self.is_turning(now) {
                if !self.view.moved && self.by_page {
                    self.view.paged(up, old, &self.screen);
                    self.jumps += 1;
                    return self.view.pos - was;
                }
                if self.view.moved && self.view.has_same_foot(old, &self.screen) {
                    self.view.jumped(up, &self.screen);
                    self.jumps += 1;
                    return self.view.pos - was;
                }
            }
        }
        if !self.lost {
            self.lost = true;
            self.lost_moved = 0;
            self.lost_loose = false;
            self.wheel = None;
        }
        if is_loose(&self.screen) {
            self.lost_loose = true;
        } else if shift.is_none() && !is_similar(old, &self.screen) {
            self.lost_loose = false;
        }
        if let Some(shift) = shift {
            if self.is_asked(shift.by, now) {
                self.resume_with(old);
                self.view.scrolled(&shift, old, &self.screen);
                return shift.by;
            }
            self.lost_moved += shift.by.abs();
            if self.lost_moved >= (self.screen.len() as isize / 3).max(3) {
                self.resume_here();
            }
        }
        if self.view.extent().is_none() {
            // Such as a long answer that came at once in a new session.
            // There was no scroll bar to keep, and without one there is
            // nothing for the mouse to get near to.
            self.resume_here();
        }
        0
    }

    /// The user did something that may scroll the program: a turn of the
    /// wheel, or a key. Whether it did is told by the screen.
    pub fn ask(&mut self, up: bool, now: Instant) {
        self.asked = Some(Asked { up, at: now });
    }

    /// The same with a key for a page or more, which may leave none of the
    /// rows on the screen
    pub fn ask_for_page(&mut self, up: bool, now: Instant) {
        self.resume_here();
        self.turned(up, now);
        self.by_page = true;
        self.ask(up, now);
    }

    /// Whether the output moved by so many rows because of the user. It does
    /// on its own too, as there is more of it: what the user did counts only
    /// for a moment, once, and for the way it goes.
    fn is_asked(&self, by: isize, now: Instant) -> bool {
        self.asked.map_or(false, |asked| {
            by != 0 && (by < 0) == asked.up && now.saturating_duration_since(asked.at) <= ANSWER
        })
    }

    /// Whether the user scrolled it since this was asked last
    pub fn take_answer(&mut self) -> bool {
        std::mem::take(&mut self.answered)
    }

    /// There is nothing further down, give or take a few rows
    pub fn at_bottom(&self) -> bool {
        self.view.at_bottom()
    }

    /// The same to the row: a notch of the wheel may be no more than SLACK
    pub fn at_last_row(&self) -> bool {
        self.view.below == 0 && self.view.end() >= self.view.seen.end
    }

    /// Follows what is on the screen now, when that is something else
    pub fn resume_here(&mut self) {
        if self.lost {
            let screen = std::mem::take(&mut self.screen);
            self.resume_with(&screen);
            self.screen = screen;
        }
    }

    fn resume_with(&mut self, screen: &[Row]) {
        self.lost = false;
        let mut view = View::new(screen);
        view.moved = false;
        if self.lost_loose {
            view.above = self.lost_moved;
            if self.lost_moved == 0 {
                view.top = Some(0);
            }
        } else if view.top.is_none() {
            view.above = self.view.rows_above_seen() + self.view.seen.end - self.view.seen.start;
        }
        self.earlier = Some(std::mem::replace(&mut self.view, view));
    }

    /// The output wraps in other places now. The rows can't be found any
    /// more, but about as much as before is above and below.
    fn resized(&mut self, cols: usize, screen: Vec<Row>) {
        let scale = self.cols.max(1) as f32 / cols.max(1) as f32;
        let old = &self.view;
        let above = old.rows_above_seen() + old.first() - old.seen.start;
        let below = if old.at_bottom() {
            0
        } else {
            old.below + old.seen.end - old.end()
        };
        let mut view = View::new(&screen);
        if old.top.is_some() && above <= SLACK {
            view.top = Some(0);
        }
        view.above = (above as f32 * scale) as isize;
        view.below = (below as f32 * scale) as isize;
        *self = Self {
            rows_per_notch: self.rows_per_notch,
            most_per_notch: self.most_per_notch,
            ..Self::new(cols, screen)
        };
        self.view = view;
    }

    /// The wheel was turned: if nothing comes of it, that is the end
    pub fn wheel(&mut self, up: bool, now: Instant) {
        self.resume_here();
        self.turned(up, now);
        if self.wheel.map_or(true, |wheel| wheel.up != up) {
            self.wheel = Some(Wheel {
                up,
                at: now,
                pos: self.view.pos,
            });
        }
    }

    /// Something turns the wheel: what comes next is likely to be further
    /// that way
    pub fn turned(&mut self, up: bool, now: Instant) {
        self.turned = Some((up, now));
        self.by_page = false;
    }

    pub fn is_turning(&self, now: Instant) -> bool {
        self.turned
            .map_or(false, |(_, at)| now.saturating_duration_since(at) <= ANSWER)
    }

    pub fn check_wheel(&mut self, now: Instant) {
        let Some(wheel) = self.wheel else {
            return;
        };
        if self.lost || wheel.pos != self.view.pos {
            self.wheel = None;
        } else if now.duration_since(wheel.at) > NO_ANSWER {
            self.wheel = None;
            self.reached_end(wheel.up);
        }
    }

    /// The program doesn't scroll any further than this
    pub fn reached_end(&mut self, up: bool) {
        let view = &mut self.view;
        if up {
            view.top = Some(view.first());
            view.above = 0;
            view.seen.start = view.first();
        } else {
            view.below = 0;
            view.seen.end = view.end();
        }
    }

    pub fn has_moved(&self) -> bool {
        self.view.moved || self.earlier.as_ref().map_or(false, |view| view.moved)
    }

    pub fn pos(&self) -> isize {
        self.view.pos
    }

    pub fn region(&self) -> Range<usize> {
        self.view.region.clone()
    }

    /// pos() at the top, once that is known
    pub fn top_pos(&self) -> Option<isize> {
        self.view
            .top
            .map(|_| self.view.seen.start - self.view.region.start as isize)
    }

    pub fn bottom_pos(&self) -> isize {
        self.view.seen.end - self.view.region.end as isize
    }

    /// All of the way there has been on the screen: it can be found again,
    /// however far it goes at once
    pub fn has_seen(&self, pos: isize) -> bool {
        let first = pos + self.view.region.start as isize;
        self.jumps == 0
            && self.view.moved
            && first >= self.view.seen.start
            && first <= self.view.seen.end
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// None when there is nothing to scroll to
    pub fn extent(&self) -> Option<Extent> {
        self.view.extent()
    }

    /// `pos()` for a scroll bar with this many rows above the view
    pub fn pos_for(&self, above: f32) -> isize {
        let view = &self.view;
        above.round() as isize - view.rows_above_seen() + view.seen.start
            - view.region.start as isize
    }
}

#[cfg(test)]
mod test {
    use super::*;

    /// A program with a transcript, an input box of `foot` rows and a title
    struct Program {
        lines: Vec<String>,
        top: usize,
        rows: usize,
        foot: usize,
    }

    impl Program {
        fn new(lines: usize, rows: usize, foot: usize) -> Self {
            let mut program = Self {
                lines: vec![],
                top: 0,
                rows,
                foot,
            };
            program.print(lines);
            program
        }

        fn view(&self) -> usize {
            self.rows - self.foot
        }

        fn print(&mut self, lines: usize) {
            for _ in 0..lines {
                let n = self.lines.len();
                // Blank rows and repeated ones, as in real output
                self.lines.push(match n % 7 {
                    3 => String::new(),
                    5 => "}".to_string(),
                    _ => format!("line {n}"),
                });
            }
            self.top = self.lines.len().saturating_sub(self.view());
        }

        fn scroll(&mut self, by: isize) {
            let max = self.lines.len().saturating_sub(self.view()) as isize;
            self.top = (self.top as isize + by).clamp(0, max) as usize;
        }

        fn screen(&self) -> Vec<Row> {
            let mut rows: Vec<Row> = (0..self.view())
                .map(|i| self.lines.get(self.top + i).map_or(0, |l| hash_row(l)))
                .collect();
            for i in 0..self.foot {
                rows.push(hash_row(&format!("foot {i}")));
            }
            rows
        }
    }

    fn follow(program: &Program) -> Follow {
        Follow::new(100, program.screen())
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= SLACK as f32
    }

    #[test]
    fn output_makes_it_longer() {
        let now = Instant::now();
        let mut program = Program::new(4, 40, 6);
        let mut f = follow(&program);
        assert_eq!(f.extent(), None);
        for _ in 0..300 {
            program.print(1);
            f.update(100, program.screen(), now);
        }
        let extent = f.extent().unwrap();
        assert!(near(extent.total, 304.), "{:?}", extent);
        assert!(near(extent.view, 34.), "{:?}", extent);
        assert_eq!(extent.above + extent.view, extent.total);
        assert!(f.top_pos().is_some());
    }

    #[test]
    fn scrolling_up_finds_the_top() {
        let now = Instant::now();
        let mut program = Program::new(500, 40, 6);
        let mut f = follow(&program);
        // Nothing but a screenful is known: it is taken for half of it
        let extent = f.extent().unwrap();
        assert_eq!(extent.above + extent.view, extent.total);
        assert!(!f.top_pos().is_some());
        for _ in 0..100 {
            program.scroll(-5);
            f.update(100, program.screen(), now);
        }
        assert!(!f.top_pos().is_some());
        f.wheel(true, now);
        f.check_wheel(now + Duration::from_secs(1));
        let extent = f.extent().unwrap();
        assert!(near(extent.total, 500.), "{:?}", extent);
        assert_eq!(extent.above, 0.);
        assert!(f.top_pos().is_some());
        // And back down, half of the way
        for _ in 0..50 {
            program.scroll(5);
            f.update(100, program.screen(), now);
        }
        let extent = f.extent().unwrap();
        assert!(near(extent.above, 250.), "{:?}", extent);
        assert_eq!(f.pos_for(extent.above), f.pos());
    }

    #[test]
    fn a_menu_and_back() {
        let now = Instant::now();
        let mut program = Program::new(20, 40, 6);
        let mut f = follow(&program);
        for _ in 0..200 {
            program.print(1);
            f.update(100, program.screen(), now);
        }
        for _ in 0..10 {
            program.scroll(-5);
            f.update(100, program.screen(), now);
        }
        let before = f.extent();
        let menu: Vec<Row> = (0..40).map(|i| hash_row(&format!("menu {i}"))).collect();
        f.update(100, menu.clone(), now);
        assert!(f.lost);
        f.update(100, program.screen(), now);
        assert!(!f.lost);
        assert_eq!(f.extent(), before);
        // Even when the menu got a scroll bar in the meantime
        f.update(100, menu, now);
        f.resume_here();
        f.update(100, program.screen(), now);
        assert_eq!(f.extent(), before);
    }

    #[test]
    fn a_long_answer_at_once() {
        let now = Instant::now();
        let mut program = Program::new(4, 40, 6);
        let mut f = follow(&program);
        program.print(150);
        f.update(100, program.screen(), now);
        let extent = f.extent().unwrap();
        assert!(extent.total > extent.view * 1.5, "{:?}", extent);
        assert_eq!(extent.above + extent.view, extent.total);
        for _ in 0..40 {
            program.scroll(-5);
            f.update(100, program.screen(), now);
        }
        f.wheel(true, now);
        f.check_wheel(now + Duration::from_secs(1));
        let extent = f.extent().unwrap();
        assert!(near(extent.total, 154.), "{:?}", extent);
        assert_eq!(extent.above, 0.);
    }

    #[test]
    fn the_last_row_is_written_before_the_others_move() {
        let now = Instant::now();
        // As Codex does while it is answering
        let screen = |first: usize, last: usize| -> Vec<Row> {
            let mut rows: Vec<Row> = (first..first + 33)
                .chain(Some(last))
                .map(|i| hash_row(&format!("line {i}")))
                .collect();
            rows.extend((0..6).map(|i| hash_row(&format!("foot {i}"))));
            rows
        };
        let mut f = Follow::new(100, screen(0, 33));
        for first in 1..10 {
            f.update(100, screen(first, first + 33), now);
        }
        f.update(100, screen(9, 44), now);
        f.update(100, screen(11, 44), now);
        for first in 12..60 {
            f.update(100, screen(first, first + 33), now);
            let view = f.region().len();
            assert!((32..=34).contains(&view), "{} at {}", view, first);
        }
        let extent = f.extent().unwrap();
        // And a screenful that may be above where it began
        assert!(near(extent.total, 93. + 34.), "{:?}", extent);
    }

    #[test]
    fn a_menu_in_a_short_session() {
        let now = Instant::now();
        let program = Program::new(12, 40, 6);
        let mut f = follow(&program);
        assert_eq!(f.extent(), None);
        let menu: Vec<Row> = (0..40).map(|i| hash_row(&format!("menu {i}"))).collect();
        f.update(100, menu, now);
        f.update(100, program.screen(), now);
        assert_eq!(f.extent(), None);
    }

    #[test]
    fn a_common_row_is_no_input_box() {
        let now = Instant::now();
        let screen = |top: usize| -> Vec<Row> {
            (top..top + 27)
                .map(|n| match n % 7 {
                    5 => hash_row("    }"),
                    _ => hash_row(&format!("line {n}")),
                })
                .chain((0..6).map(|n| hash_row(&format!("foot {n}"))))
                .collect()
        };
        // The last row above the foot is a brace each time, as if it stayed
        let mut top = 7;
        let mut f = Follow::new(100, screen(top));
        for by in [7, 7, 15, 15, 9] {
            top += by;
            f.update(100, screen(top), now);
            assert!(f.region().len() >= 26, "{} {:?}", top, f.region());
        }
        assert_eq!(f.pos(), 53);
    }

    #[test]
    fn a_taller_input_box_is_still_the_bottom() {
        let now = Instant::now();
        let mut program = Program::new(20, 40, 6);
        let mut f = follow(&program);
        for _ in 0..100 {
            program.print(1);
            f.update(100, program.screen(), now);
        }
        let total = f.extent().unwrap().total;
        program.foot = 14;
        program.scroll(1000);
        f.update(100, program.screen(), now);
        program.foot = 6;
        program.scroll(1000);
        f.update(100, program.screen(), now);
        let extent = f.extent().unwrap();
        assert!(near(extent.total, total), "{:?} {}", extent, total);
        assert_eq!(extent.above + extent.view, extent.total);
    }

    #[test]
    fn an_input_box_that_moves_down_is_no_scrolling() {
        let now = Instant::now();
        let screen = |lines: usize| -> Vec<Row> {
            let mut rows: Vec<Row> = (0..lines).map(|i| hash_row(&format!("line {i}"))).collect();
            rows.extend((0..5).map(|i| hash_row(&format!("foot {i}"))));
            rows.resize(40, 0);
            rows
        };
        let mut f = Follow::new(100, screen(2));
        for lines in 3..30 {
            f.update(100, screen(lines), now);
            assert_eq!(f.extent(), None, "{lines}");
        }
    }

    #[test]
    fn a_new_width_keeps_the_length() {
        let now = Instant::now();
        let mut program = Program::new(20, 40, 6);
        let mut f = follow(&program);
        for _ in 0..400 {
            program.print(1);
            f.update(100, program.screen(), now);
        }
        f.update(50, program.screen(), now);
        let extent = f.extent().unwrap();
        assert!((700. ..900.).contains(&extent.total), "{:?}", extent);
        assert_eq!(extent.above + extent.view, extent.total);
    }

    #[test]
    fn typing_is_no_scrolling() {
        let now = Instant::now();
        let program = Program::new(100, 40, 6);
        let mut f = follow(&program);
        let before = (f.pos(), f.extent());
        for i in 0..20 {
            let mut screen = program.screen();
            screen[36] = hash_row(&format!("> {i}"));
            screen[38] = hash_row(&format!("{i} s"));
            f.update(100, screen, now);
        }
        assert_eq!((f.pos(), f.extent()), before);
    }

    /// Whether it counts as scrolled by the user after the program did something
    fn answer(f: &mut Follow, program: &Program, now: Instant) -> bool {
        f.update(100, program.screen(), now);
        f.take_answer()
    }

    #[test]
    fn output_is_not_the_user_scrolling() {
        let now = Instant::now();
        let mut program = Program::new(200, 40, 6);
        let mut f = follow(&program);
        for n in [1, 3, 10, 100] {
            program.print(n);
            assert!(!answer(&mut f, &program, now), "{}", n);
        }
        // The user scrolls up while there is more output
        f.ask(true, now);
        program.print(1);
        assert!(!answer(&mut f, &program, now));
        program.scroll(-3);
        assert!(answer(&mut f, &program, now));
        assert!(!answer(&mut f, &program, now));
        assert!(f.at_bottom() && !f.at_last_row());
        // Once is once
        program.scroll(-3);
        assert!(!answer(&mut f, &program, now));
        // What comes a while after has nothing to do with it
        f.ask(false, now);
        program.scroll(3);
        assert!(!answer(&mut f, &program, now + ANSWER * 2));
    }

    #[test]
    fn a_key_for_a_page_as_the_first() {
        let now = Instant::now();
        // By half of the rows, all but one, and more than there are
        for page in [17, 33, 34, 60] {
            let mut program = Program::new(500, 40, 6);
            let mut f = follow(&program);
            f.ask_for_page(true, now);
            program.scroll(-page);
            assert!(answer(&mut f, &program, now), "{}", page);
            assert_eq!(f.region(), 0..34, "{}", page);
            let extent = f.extent().unwrap();
            assert!(extent.above + extent.view < extent.total, "{:?}", extent);
            f.ask_for_page(false, now);
            program.scroll(page);
            assert!(answer(&mut f, &program, now), "{}", page);
            assert!(f.at_last_row(), "{}", page);
        }
    }

    #[test]
    fn a_key_that_does_not_scroll() {
        let now = Instant::now();
        let mut program = Program::new(20, 40, 6);
        let mut f = follow(&program);
        for _ in 0..100 {
            program.print(1);
            f.update(100, program.screen(), now);
        }
        // The input box gets taller, and shorter again
        for (foot, up) in [(14, false), (6, true)] {
            f.ask(up, now);
            program.foot = foot;
            program.scroll(1000);
            assert!(!answer(&mut f, &program, now), "{}", foot);
        }
        // A menu comes, and goes again
        f.ask(true, now);
        let menu = (0..40).map(|i| hash_row(&format!("menu {i}"))).collect();
        f.update(100, menu, now);
        assert!(!f.take_answer());
        assert!(!answer(&mut f, &program, now));
    }
}
