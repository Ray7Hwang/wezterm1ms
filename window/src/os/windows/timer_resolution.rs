//! Waits that end on time. Unless a program asks for better, Windows ends a
//! wait only with its next tick, up to 15.6 ms late: then `max_fps = 120`
//! paints 64 frames a second, and the 3 ms that the mux waits for the rest of
//! some output (mux_output_parser_coalesce_delay_ms) are 16 before a typed
//! letter shows.
//!
//! Better costs power, so it is asked for only while somebody types or
//! scrolls or something moves, and given back soon after.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use winapi::um::timeapi::{timeBeginPeriod, timeEndPeriod};

/// It is given back when this long nothing needed it
const HOLD: Duration = Duration::from_millis(500);
const PERIOD_MS: u32 = 1;

/// Until when it is needed; None while it isn't asked for
static NEEDED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// Waits are to end on time from now on, for a moment. Call it on the main
/// thread, as often as you like.
pub fn need_precise_timers() {
    let until = Instant::now() + HOLD;
    if NEEDED_UNTIL.lock().unwrap().replace(until).is_some() {
        return;
    }
    unsafe { timeBeginPeriod(PERIOD_MS) };
    promise::spawn::spawn(async move {
        let mut until = until;
        loop {
            async_io::Timer::at(until).await;
            let mut needed = NEEDED_UNTIL.lock().unwrap();
            match *needed {
                Some(later) if later > Instant::now() => until = later,
                _ => {
                    *needed = None;
                    unsafe { timeEndPeriod(PERIOD_MS) };
                    return;
                }
            }
        }
    })
    .detach();
}

/// When to paint the frame after the one that is painted `now`, when that was
/// `due`. Counted from there rather than from now, so that being a little
/// late each time doesn't add up to fewer frames.
pub fn next_frame_due(due: Option<Instant>, now: Instant, max_fps: usize) -> Instant {
    let interval = Duration::from_secs_f64(1. / max_fps.max(1) as f64);
    match due {
        Some(due) if due <= now && now < due + interval => due + interval,
        _ => now + interval,
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn frames_keep_their_pace() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        // The first one, and one after a pause
        assert_eq!(next_frame_due(None, start, 100), start + ms(10));
        assert_eq!(
            next_frame_due(Some(start), start + ms(500), 100),
            start + ms(510)
        );
        // Late by 3 ms, the next one is on time again
        assert_eq!(
            next_frame_due(Some(start), start + ms(3), 100),
            start + ms(10)
        );
        // One that took too long isn't caught up with
        assert_eq!(
            next_frame_due(Some(start), start + ms(10), 100),
            start + ms(20)
        );
        assert_eq!(next_frame_due(None, start, 0), start + ms(1000));
    }
}
