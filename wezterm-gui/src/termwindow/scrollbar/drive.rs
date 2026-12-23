//! Scrolls a program that draws its own screen to where the thumb of the
//! scroll bar was dragged to (261223). Such a program can't be told a
//! place: the wheel is turned a few notches at a time, and each time the
//! screen shows how far that went, until it is there.

use super::follow::Follow;
use std::time::{Duration, Instant};

/// The program may answer a few notches with several screens; when none
/// came for this long, that was all
const QUIET: Duration = Duration::from_millis(50);
/// It doesn't scroll any further when nothing came for this long, twice
const NO_ANSWER: Duration = Duration::from_millis(500);
/// A screen halfway through being drawn is waited for
const REDRAW: Duration = Duration::from_millis(150);
/// How far past the end it is asked to go, to see whether it is the end
const CHECK_ROWS: isize = 9;
/// While the program prints, the end moves on all the time: when it hasn't
/// come any closer for this long, it won't
const NO_CLOSER: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Top,
    Bottom,
    /// Follow::pos()
    Pos(isize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// For the next screen
    Wait,
    Turn {
        up: bool,
        notches: usize,
    },
    Done,
}

#[derive(Debug, Clone, Copy)]
struct Sent {
    up: bool,
    notches: usize,
    at: Instant,
    from: isize,
    last_pos: isize,
    last_moved: Instant,
    jumps: usize,
    /// Only to see whether this really is the end
    check: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Drive {
    goal: Option<Goal>,
    sent: Option<Sent>,
    misses: usize,
    /// Answers in a row that were less than usual
    short: usize,
    turns: usize,
    /// How near the end was at best, and since when
    closest: Option<(isize, Instant)>,
    last_up: Option<bool>,
}

impl Drive {
    pub fn go(&mut self, goal: Goal) {
        if self.goal != Some(goal) {
            self.goal = Some(goal);
            self.misses = 0;
            self.turns = 0;
            self.closest = None;
        }
    }

    pub fn step(&mut self, follow: &mut Follow, now: Instant) -> Step {
        let Some(goal) = self.goal else {
            return Step::Done;
        };
        if follow.is_lost() {
            if self
                .sent
                .map_or(false, |s| now.duration_since(s.at) < REDRAW)
            {
                return Step::Wait;
            }
            // Places are counted from here now
            follow.resume_here();
            self.sent = None;
            if matches!(goal, Goal::Pos(_)) {
                return self.done();
            }
        }

        let pos = follow.pos();
        if let Some(sent) = &mut self.sent {
            if pos != sent.last_pos {
                sent.last_pos = pos;
                sent.last_moved = now;
            }
            let moved = if sent.up {
                sent.from - pos
            } else {
                pos - sent.from
            } as f32;
            let expected = follow.rows_per_notch.map(|rows| rows * sent.notches as f32);
            let quiet = pos != sent.from && now.duration_since(sent.last_moved) >= QUIET;
            if expected.map_or(false, |rows| moved >= rows * 0.9) || quiet {
                // Less than usual is what is left at either end, unless it
                // is so again and again: then it was taken for more than it
                // is, which happens when a slow program answers late
                let mut as_usual = moved > 0. && expected.map_or(true, |rows| moved >= rows * 0.5);
                self.short = if as_usual { 0 } else { self.short + 1 };
                as_usual |= moved > 0. && self.short >= 2;
                if follow.jumps != sent.jumps {
                    // Too much at once: it could have been any number of
                    // rows, but no less than this
                    let rows = follow.region().len() as f32 / sent.notches as f32;
                    follow.most_per_notch = (follow.most_per_notch * 1.5).max(rows);
                } else if as_usual {
                    // Claude Code scrolls 3 rows for one notch, 7 for five
                    // that it reads at once, and 15 when it doesn't
                    let rows = moved / sent.notches as f32;
                    follow.rows_per_notch =
                        Some(follow.rows_per_notch.map_or(rows, |r| (r + rows) / 2.));
                    follow.most_per_notch = follow.most_per_notch.max(rows);
                }
                self.misses = 0;
                self.sent = None;
            } else if pos == sent.from && now.duration_since(sent.at) >= NO_ANSWER {
                let (up, check) = (sent.up, sent.check);
                self.sent = None;
                self.misses += 1;
                if check || self.misses >= 2 {
                    follow.reached_end(up);
                    return self.done();
                }
            } else {
                return Step::Wait;
            }
        }

        let screen = follow.region().len() as isize;
        let mut check = false;
        let away = match goal {
            Goal::Top => follow.top_pos().map_or(-screen, |top| top - pos),
            Goal::Bottom => {
                let away = follow.bottom_pos() - pos;
                match self.closest {
                    Some((closest, since)) if away >= closest => {
                        if now.duration_since(since) >= NO_CLOSER {
                            return self.done();
                        }
                    }
                    _ => self.closest = Some((away, now)),
                }
                if away <= 3 {
                    // More may have come in below, and some programs only
                    // stay at the end once scrolled past it. It is the end
                    // when nothing moves: less than usual may be a slow
                    // program that has only read the first notch
                    check = true;
                    CHECK_ROWS
                } else {
                    away
                }
            }
            Goal::Pos(goal) => goal - pos,
        };
        let distance = away.abs() as f32;
        if distance
            < follow
                .rows_per_notch
                .map_or(1., |rows| (rows * 0.6).max(1.))
        {
            return self.done();
        }
        let up = away < 0;
        if self.last_up.replace(up).map_or(false, |last| last != up) {
            self.turns += 1;
            if self.turns > 3 {
                // Back and forth around it: as close as it gets
                return self.done();
            }
        }
        let notches = match follow.rows_per_notch {
            Some(rows) => {
                let known = match goal {
                    Goal::Top => follow.top_pos().is_some(),
                    Goal::Bottom => true,
                    Goal::Pos(_) => true,
                } && follow.has_seen(pos + away);
                let wanted = if known {
                    distance.min(screen as f32 * 3.) / rows
                } else {
                    // Part of the old screen has to be on the new one
                    let most = follow.most_per_notch.max(rows);
                    (distance / rows).min(screen as f32 * 0.7 / most)
                };
                wanted.round().clamp(1., 60.) as usize
            }
            None => 1,
        };
        self.sent = Some(Sent {
            up,
            notches,
            at: now,
            from: pos,
            last_pos: pos,
            last_moved: now,
            jumps: follow.jumps,
            check,
        });
        follow.turned(up, now);
        Step::Turn { up, notches }
    }

    fn done(&mut self) -> Step {
        self.goal = None;
        Step::Done
    }
}

#[cfg(test)]
mod test {
    use super::super::follow::{hash_row, Row};
    use super::*;

    /// Scrolls `rows` rows per notch, a frame later
    struct Program {
        lines: usize,
        top: isize,
        /// 0: as Claude Code does, depending on whether it reads the
        /// notches all at once
        rows: isize,
        turns: usize,
        /// Reads one notch at a time, and takes so long for each
        delay: Option<Duration>,
    }

    impl Program {
        fn screen(&self) -> Vec<Row> {
            (0..34)
                .map(|i| hash_row(&format!("line {}", self.top + i)))
                .chain((0..6).map(|i| hash_row(&format!("foot {i}"))))
                .collect()
        }

        fn max(&self) -> isize {
            self.lines as isize - 34
        }

        fn scroll(&mut self, by: isize) {
            self.top = (self.top + by).clamp(0, self.max());
        }
    }

    fn run(program: &mut Program, follow: &mut Follow, goal: Goal) -> Duration {
        let mut drive = Drive::default();
        let start = Instant::now();
        let mut now = start;
        let (mut unread, mut read_at) = (0isize, start);
        drive.go(goal);
        for _ in 0..2000 {
            now += Duration::from_millis(16);
            if unread != 0 && now - read_at >= program.delay.unwrap_or_default() {
                read_at = now;
                program.scroll(program.rows * unread.signum());
                unread -= unread.signum();
            }
            follow.update(100, program.screen(), now);
            match drive.step(follow, now) {
                Step::Wait => {}
                Step::Done => {
                    // What it has not read yet still counts
                    program.scroll(program.rows * unread);
                    return now - start;
                }
                Step::Turn { up, notches } if program.delay.is_some() => {
                    if unread == 0 {
                        read_at = now;
                    }
                    unread += if up { -1 } else { 1 } * notches as isize;
                }
                Step::Turn { up, notches } => {
                    program.turns += 1;
                    let by = match (program.rows, program.turns % 5) {
                        (0, 1 | 3) => 3 * notches as isize,
                        (0, _) => notches as isize + 2,
                        (rows, _) => rows * notches as isize,
                    };
                    program.scroll(if up { -by } else { by });
                }
            }
        }
        panic!("never done");
    }

    #[test]
    fn goes_there() {
        for rows in [0, 1, 3, 5] {
            let mut program = Program {
                lines: 1000,
                top: 966,
                rows,
                turns: 0,
                delay: None,
            };
            let mut follow = Follow::new(100, program.screen());
            let took = run(&mut program, &mut follow, Goal::Top);
            assert_eq!(program.top, 0, "{rows}");
            assert!(took < Duration::from_secs(7), "{} {:?}", rows, took);
            assert_eq!(follow.jumps, 0, "{}", rows);
            let extent = follow.extent().unwrap();
            assert!((extent.total - 1000.).abs() <= 6., "{:?}", extent);
            assert_eq!(extent.above, 0.);

            let pos = follow.pos_for(extent.total / 2.);
            run(&mut program, &mut follow, Goal::Pos(pos));
            assert!((program.top - 500).abs() <= 6, "{rows} {}", program.top);

            let took = run(&mut program, &mut follow, Goal::Bottom);
            assert_eq!(program.top, 966, "{rows}");
            assert!(took < Duration::from_secs(2), "{} {:?}", rows, took);
        }
    }

    #[test]
    fn a_slow_program_to_the_end() {
        for rows in [1, 3, 5] {
            let mut program = Program {
                lines: 150,
                top: 116,
                rows,
                turns: 0,
                delay: Some(Duration::from_millis(150)),
            };
            let mut follow = Follow::new(100, program.screen());
            run(&mut program, &mut follow, Goal::Top);
            assert_eq!(program.top, 0, "{}", rows);

            // The end is not where it was
            program.lines += 23;
            run(&mut program, &mut follow, Goal::Bottom);
            assert_eq!(program.top, program.max(), "{}", rows);
        }
    }

    #[test]
    fn stops_while_the_program_prints() {
        let mut program = Program {
            lines: 150,
            top: 116,
            rows: 3,
            turns: 0,
            delay: None,
        };
        let mut follow = Follow::new(100, program.screen());
        run(&mut program, &mut follow, Goal::Top);
        let mut drive = Drive::default();
        drive.go(Goal::Bottom);
        let mut now = Instant::now();
        for i in 0..1000 {
            now += Duration::from_millis(16);
            let at_end = program.top == program.max();
            if i % 2 == 0 {
                program.lines += 1;
                program.top += at_end as isize;
            }
            follow.update(100, program.screen(), now);
            match drive.step(&mut follow, now) {
                Step::Wait => {}
                Step::Done => return assert!(program.max() - program.top <= 3),
                Step::Turn { up, notches } => {
                    program.scroll(if up { -3 } else { 3 } * notches as isize)
                }
            }
        }
        panic!("never done");
    }
}
