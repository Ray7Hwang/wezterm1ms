//! The picture behind everything on the desktop, for windows that draw a
//! blurred part of it as their background. Only Windows tells it so far.

use crate::ScreenRect;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

/// How the picture goes on its screen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperFit {
    /// Its middle, as large as the screen
    Fill,
    /// All of it, with the color around it
    Fit,
    /// All of it, out of proportion
    Stretch,
    /// Pixel for pixel, in the middle
    Center,
    /// Pixel for pixel, again and again
    Tile,
    /// One picture over all screens
    Span,
}

/// What one screen shows
#[derive(Debug, Clone, PartialEq)]
pub struct Wallpaper {
    pub screen: ScreenRect,
    /// The files that may have the picture, the best one first, and when
    /// each was written. Without any the screen has just the color
    pub pictures: Vec<(PathBuf, Option<SystemTime>)>,
    pub fit: WallpaperFit,
    /// Red, green and blue
    pub color: [u8; 3],
}

static CHANGES: AtomicUsize = AtomicUsize::new(0);

/// Counts up when the wallpapers or the screens may have changed
pub fn wallpaper_changes() -> usize {
    CHANGES.load(Ordering::Relaxed)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn wallpaper_changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
}

/// What the screens show now. Takes a moment: call it on a thread of its own.
/// Empty where it can't be told.
#[cfg(windows)]
pub fn wallpapers() -> Vec<Wallpaper> {
    crate::os::windows::wallpaper::wallpapers().unwrap_or_else(|err| {
        log::warn!("can't tell the wallpaper: {err:#}");
        vec![]
    })
}

#[cfg(not(windows))]
pub fn wallpapers() -> Vec<Wallpaper> {
    vec![]
}
