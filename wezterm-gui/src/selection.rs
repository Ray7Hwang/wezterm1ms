// The range_plus_one lint can't see when the LHS is not compatible with
// and inclusive range
#![allow(clippy::range_plus_one)]

use mux::pane::Pane;
use std::cmp::Ordering;
use std::ops::Range;
use std::time::Instant;
use termwiz::surface::line::DoubleClickRange;
use termwiz::surface::{Line, SequenceNo};
use wezterm_term::{SemanticZone, StableRowIndex};

#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct Selection {
    /// Remembers the starting coordinate of the selection prior to
    /// dragging.
    pub origin: Option<SelectionCoordinate>,
    /// Holds the not-normalized selection range.
    pub range: Option<SelectionRange>,
    /// When the selection was made wrt. the pane content
    pub seqno: SequenceNo,
    /// Whether the selection is rectangular
    pub rectangular: bool,
}

pub use config::keyassignment::SelectionMode;

impl Selection {
    pub fn clear(&mut self) {
        self.range = None;
        self.origin = None;
    }

    pub fn begin(&mut self, origin: SelectionCoordinate) {
        self.range = None;
        self.origin = Some(origin);
    }

    pub fn is_empty(&self) -> bool {
        self.range.is_none()
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum SelectionX {
    /// Zero-based cell index
    Cell(usize),
    /// Exactly before the 0th cell
    BeforeZero,
}

impl SelectionX {
    pub const fn saturating_add(self, rhs: usize) -> Self {
        match self {
            Self::Cell(x) => Self::Cell(x.saturating_add(rhs)),
            Self::BeforeZero => {
                if rhs == 0 {
                    Self::BeforeZero
                } else {
                    Self::Cell(rhs - 1)
                }
            }
        }
    }

    pub const fn saturating_sub(self, rhs: usize) -> Self {
        match self {
            Self::Cell(x) => match x.checked_sub(rhs) {
                Some(x) => Self::Cell(x),
                None => Self::BeforeZero,
            },
            Self::BeforeZero => Self::BeforeZero,
        }
    }

    pub const fn range(self, rhs: Self) -> Range<usize> {
        match self {
            Self::Cell(left) => match rhs {
                Self::Cell(right) => left..right,
                Self::BeforeZero => 0..0,
            },
            Self::BeforeZero => match rhs {
                Self::Cell(right) => 0..right,
                Self::BeforeZero => 0..0,
            },
        }
    }
}

impl Default for SelectionX {
    // Default is 0th cell
    fn default() -> Self {
        Self::Cell(0)
    }
}

impl PartialEq<usize> for SelectionX {
    fn eq(&self, other: &usize) -> bool {
        match self {
            Self::Cell(x) => x == other,
            _ => false,
        }
    }
}

impl PartialEq<SelectionX> for usize {
    fn eq(&self, other: &SelectionX) -> bool {
        other == self
    }
}

impl Ord for SelectionX {
    fn cmp(&self, other: &Self) -> Ordering {
        match self {
            Self::Cell(x1) => match other {
                Self::Cell(x2) => x1.cmp(x2),
                Self::BeforeZero => Ordering::Greater,
            },
            Self::BeforeZero => match other {
                Self::Cell(_) => Ordering::Less,
                Self::BeforeZero => Ordering::Equal,
            },
        }
    }
}

impl PartialOrd for SelectionX {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialOrd<usize> for SelectionX {
    fn partial_cmp(&self, other: &usize) -> Option<Ordering> {
        self.partial_cmp(&Self::Cell(*other))
    }
}

impl PartialOrd<SelectionX> for usize {
    fn partial_cmp(&self, other: &SelectionX) -> Option<Ordering> {
        SelectionX::Cell(*self).partial_cmp(other)
    }
}

/// The x,y coordinates of either the start or end of a selection region
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct SelectionCoordinate {
    pub x: SelectionX,
    pub y: StableRowIndex,
}

impl SelectionCoordinate {
    pub const fn x_y(x: usize, y: StableRowIndex) -> Self {
        Self {
            x: SelectionX::Cell(x),
            y,
        }
    }
}

/// Represents the selected text range.
/// The end coordinates are inclusive.
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub struct SelectionRange {
    pub start: SelectionCoordinate,
    pub end: SelectionCoordinate,
}

fn is_double_click_word(s: &str) -> bool {
    match s.chars().count() {
        1 => !config::configuration().selection_word_boundary.contains(s),
        0 => false,
        _ => true,
    }
}

impl SelectionRange {
    /// Create a new range that starts at the specified location
    pub fn start(start: SelectionCoordinate) -> Self {
        let end = start;
        Self { start, end }
    }

    /// Computes the selection range for the line around the specified coords
    pub fn line_around(start: SelectionCoordinate, pane: &dyn Pane) -> Self {
        for logical in pane.get_logical_lines(start.y..start.y + 1) {
            if logical.contains_y(start.y) {
                return Self {
                    start: SelectionCoordinate::x_y(0, logical.first_row),
                    end: SelectionCoordinate::x_y(
                        usize::MAX,
                        logical.first_row + (logical.physical_lines.len() - 1) as StableRowIndex,
                    ),
                };
            }
        }
        // Shouldn't happen, but return a reasonable fallback
        Self { start, end: start }
    }

    pub fn zone_around(start: SelectionCoordinate, pane: &dyn mux::pane::Pane) -> Self {
        let zones = match pane.get_semantic_zones() {
            Ok(z) => z,
            Err(_) => return Self { start, end: start },
        };

        fn find_zone(start: &SelectionCoordinate, zone: &SemanticZone) -> Ordering {
            match zone.start_y.cmp(&start.y) {
                Ordering::Greater => return Ordering::Greater,
                // If the zone starts on the same line then check that the
                // x position is within bounds
                Ordering::Equal => match SelectionX::Cell(zone.start_x).cmp(&start.x) {
                    Ordering::Greater => return Ordering::Greater,
                    Ordering::Equal | Ordering::Less => {}
                },
                Ordering::Less => {}
            }
            match zone.end_y.cmp(&start.y) {
                Ordering::Less => Ordering::Less,
                // If the zone ends on the same line then check that the
                // x position is within bounds
                Ordering::Equal => match SelectionX::Cell(zone.end_x).cmp(&start.x) {
                    Ordering::Less => Ordering::Less,
                    Ordering::Equal | Ordering::Greater => Ordering::Equal,
                },
                Ordering::Greater => Ordering::Equal,
            }
        }

        if let Ok(idx) = zones.binary_search_by(|zone| find_zone(&start, zone)) {
            let zone = &zones[idx];
            Self {
                start: SelectionCoordinate::x_y(zone.start_x, zone.start_y),
                end: SelectionCoordinate::x_y(zone.end_x, zone.end_y),
            }
        } else {
            Self { start, end: start }
        }
    }

    /// Computes the selection range for the word around the specified coords
    pub fn word_around(start: SelectionCoordinate, pane: &dyn Pane) -> Self {
        for logical in pane.get_logical_lines(start.y..start.y + 1) {
            if !logical.contains_y(start.y) {
                continue;
            }

            if let SelectionX::Cell(start_x) = start.x {
                let start_idx = logical.xy_to_logical_x(start_x, start.y);
                return match logical
                    .logical
                    .compute_double_click_range(start_idx, is_double_click_word)
                {
                    DoubleClickRange::RangeWithWrap(click_range)
                    | DoubleClickRange::Range(click_range) => {
                        let (start_y, start_x) =
                            logical.logical_x_to_physical_coord(click_range.start);
                        let (end_y, end_x) =
                            logical.logical_x_to_physical_coord(click_range.end - 1);
                        Self {
                            start: SelectionCoordinate::x_y(start_x, start_y),
                            end: SelectionCoordinate::x_y(end_x, end_y),
                        }
                    }
                };
            }
        }

        // Shouldn't happen, but return a reasonable fallback
        Self { start, end: start }
    }

    /// Extends the current selection by unioning it with another selection range
    pub fn extend_with(&self, other: Self) -> Self {
        let norm = self.normalize();
        let other = other.normalize();
        let (start, end) = if (norm.start.y < other.start.y)
            || (norm.start.y == other.start.y && norm.start.x <= other.start.x)
        {
            (norm, other)
        } else {
            (other, norm)
        };
        Self {
            start: start.start,
            end: end.end,
        }
    }

    /// Returns an extended selection that it ends at the specified location
    pub fn extend(&self, end: SelectionCoordinate) -> Self {
        Self {
            start: self.start,
            end,
        }
    }

    /// Return a normalized selection such that the starting y coord
    /// is <= the ending y coord.
    pub fn normalize(&self) -> Self {
        if self.start.y <= self.end.y {
            *self
        } else {
            Self {
                start: self.end,
                end: self.start,
            }
        }
    }

    /// Yields a range representing the row indices.
    /// Make sure that you invoke this on a normalized range!
    pub fn rows(&self) -> Range<StableRowIndex> {
        let norm = self.normalize();
        norm.start.y..norm.end.y + 1
    }

    /// Yields a range representing the selected columns for the specified row.
    /// Note that the range may include `usize::MAX` for some rows; this
    /// indicates that the selection extends to the end of that row.
    /// Since this struct has no knowledge of line length, it cannot be
    /// more precise than that.
    /// Must be called on a normalized range!
    pub fn cols_for_row(&self, row: StableRowIndex, rectangular: bool) -> Range<usize> {
        let norm = self.normalize();

        if rectangular {
            if row < norm.start.y || row > norm.end.y {
                0..0
            } else {
                if norm.start.x <= norm.end.x {
                    norm.start.x.range(norm.end.x.saturating_add(1))
                } else {
                    norm.end.x.range(norm.start.x.saturating_add(1))
                }
            }
        } else {
            if row < norm.start.y || row > norm.end.y {
                0..0
            } else if norm.start.y == norm.end.y {
                // A single line selection
                if norm.start.x <= norm.end.x {
                    norm.start.x.range(norm.end.x.saturating_add(1))
                } else {
                    norm.end.x.range(norm.start.x.saturating_add(1))
                }
            } else if row == norm.end.y {
                // last line of multi-line
                SelectionX::Cell(0).range(norm.end.x.saturating_add(1))
            } else if row == norm.start.y {
                // first line of multi-line
                norm.start.x.range(SelectionX::Cell(usize::MAX))
            } else {
                // some "middle" line of multi-line
                0..usize::MAX
            }
        }
    }
}

/// The rows that a selection is in, as they were when it was made. Programs
/// that draw their own screen write the same text again, often on another
/// row: the input box of a coding agent moves down with each line of the
/// answer above it. The selection then follows its text (261222).
#[derive(Debug, Clone)]
pub struct SelectionMemory {
    pub range: Option<SelectionRange>,
    pub origin: Option<SelectionCoordinate>,
    pub rectangular: bool,
    pub first_row: StableRowIndex,
    pub rows: Vec<Line>,
    /// What is selected
    pub text: String,
    /// The text is not on the screen, since then: the program may be in the
    /// middle of drawing it again
    pub lost_since: Option<Instant>,
}

impl SelectionMemory {
    /// Selections of more rows than this don't follow their text
    const MAX_ROWS: StableRowIndex = 500;

    /// The rows of the selection, or of its origin before there is one
    pub fn rows_of(selection: &Selection) -> Option<Range<StableRowIndex>> {
        let origin = selection.origin.map(|o| o.y..o.y + 1);
        let rows = match (selection.range.map(|r| r.rows()), origin) {
            (Some(r), Some(o)) => r.start.min(o.start)..r.end.max(o.end),
            (Some(r), None) | (None, Some(r)) => r,
            (None, None) => return None,
        };
        (rows.end - rows.start <= Self::MAX_ROWS).then_some(rows)
    }

    pub fn row_range(&self) -> Range<StableRowIndex> {
        self.first_row..self.first_row + self.rows.len() as StableRowIndex
    }

    /// Whether it still is about this selection
    pub fn matches(&self, selection: &Selection) -> bool {
        self.origin == selection.origin
            && (self.range == selection.range
                || (self.lost_since.is_some() && selection.range.is_none()))
    }

    /// Whether `now`, the same rows, has the same text selected
    pub fn same_text(&self, now: &[Line]) -> bool {
        now.len() == self.rows.len()
            && self.rows.iter().zip(now).enumerate().all(|(i, (a, b))| {
                let cols = match &self.range {
                    Some(range) => {
                        range.cols_for_row(self.first_row + i as StableRowIndex, self.rectangular)
                    }
                    None => 0..usize::MAX,
                };
                a.columns_as_str(cols.clone()).trim_end() == b.columns_as_str(cols).trim_end()
            })
    }

    /// How many rows down the text moved. `screen` starts at `screen_top`,
    /// and `changed` tells which rows were written since the selection was
    /// made: the same text on a row that wasn't is just the same text.
    /// Whole rows have to match, and the nearest ones win.
    pub fn moved_by(
        &self,
        screen_top: StableRowIndex,
        screen: &[Line],
        changed: impl Fn(StableRowIndex) -> bool,
    ) -> Option<StableRowIndex> {
        let text = |line: &Line| line.as_str().trim_end().to_string();
        let wanted: Vec<String> = self.rows.iter().map(text).collect();
        if wanted.iter().all(|row| row.is_empty()) {
            return None;
        }
        let screen: Vec<String> = screen.iter().map(text).collect();
        screen
            .windows(wanted.len())
            .enumerate()
            .filter(|(_, rows)| *rows == &wanted[..])
            .map(|(i, _)| screen_top + i as StableRowIndex)
            .filter(|top| (*top..*top + wanted.len() as StableRowIndex).any(&changed))
            .map(|top| top - self.first_row)
            .min_by_key(|delta| delta.abs())
    }

    pub fn shift(&mut self, delta: StableRowIndex) {
        self.first_row += delta;
        if let Some(range) = self.range.as_mut() {
            range.start.y += delta;
            range.end.y += delta;
        }
        if let Some(origin) = self.origin.as_mut() {
            origin.y += delta;
        }
    }
}

#[cfg(test)]
mod memory_test {
    use super::*;

    fn lines(text: &[&str]) -> Vec<Line> {
        text.iter()
            .map(|s| Line::from_text(s, &Default::default(), 1, None))
            .collect()
    }

    /// "copy me" selected in the input box on row 12
    fn memory() -> SelectionMemory {
        SelectionMemory {
            range: Some(
                SelectionRange::start(SelectionCoordinate::x_y(2, 12))
                    .extend(SelectionCoordinate::x_y(8, 12)),
            ),
            origin: Some(SelectionCoordinate::x_y(2, 12)),
            rectangular: false,
            first_row: 12,
            rows: lines(&["> copy me"]),
            text: "copy me".to_string(),
            lost_since: None,
        }
    }

    #[test]
    fn redrawn_in_place() {
        assert!(memory().same_text(&lines(&["> copy me   "])));
        // Something else on the row changed
        assert!(memory().same_text(&lines(&["* copy me, and more"])));
        assert!(!memory().same_text(&lines(&["> copy it"])));
        assert!(!memory().same_text(&[]));
    }

    #[test]
    fn moved_down() {
        let mut m = memory();
        let screen = lines(&["> copy me", "  1", "  2", "-----", "> copy me", "-----"]);
        // The text on row 10 was there before, on row 14 it is new
        assert_eq!(m.moved_by(10, &screen, |row| row > 10), Some(2));
        m.shift(2);
        assert_eq!(m.first_row, 14);
        assert_eq!(m.origin, Some(SelectionCoordinate::x_y(2, 14)));
        assert_eq!(m.range.unwrap().rows(), 14..15);
    }

    #[test]
    fn gone() {
        assert_eq!(memory().moved_by(10, &lines(&["$", "", ""]), |_| true), None);
        // Blank rows are everywhere: they are not followed
        let mut m = memory();
        m.rows = lines(&["  "]);
        assert_eq!(m.moved_by(10, &lines(&["", "", ""]), |_| true), None);
    }
}
