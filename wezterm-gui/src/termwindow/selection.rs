use crate::overlay::{CopyOverlay, QuickSelectOverlay};
use crate::selection::{
    Selection, SelectionCoordinate, SelectionMemory, SelectionMode, SelectionRange, SelectionX,
};
use ::window::WindowOps;
use mux::pane::{Pane, PaneId};
use std::cell::RefMut;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};
use termwiz::surface::Line;
use wezterm_term::StableRowIndex;

/// How long the selected text may be gone from the screen before the
/// selection is cleared
const LOST_SELECTION: Duration = Duration::from_millis(500);

/// These rows, unless some of them are not there any more
fn exact_lines(pane: &Arc<dyn Pane>, rows: Range<StableRowIndex>) -> Option<Vec<Line>> {
    let len = (rows.end - rows.start) as usize;
    let (first, lines) = pane.get_lines(rows.clone());
    (first == rows.start && lines.len() == len).then_some(lines)
}

impl super::TermWindow {
    pub fn selection(&self, pane_id: PaneId) -> RefMut<'_, Selection> {
        RefMut::map(self.pane_state(pane_id), |state| &mut state.selection)
    }

    /// Returns the selection region as a series of Line
    pub fn selection_lines(&self, pane: &Arc<dyn Pane>) -> Vec<Line> {
        let mut result = vec![];

        let rectangular = self.selection(pane.pane_id()).rectangular;
        if let Some(sel) = self
            .selection(pane.pane_id())
            .range
            .as_ref()
            .map(|r| r.normalize())
        {
            let mut last_was_wrapped = false;
            let first_row = sel.rows().start;
            let last_row = sel.rows().end;

            for line in pane.get_logical_lines(sel.rows()) {
                if result.is_empty() || !last_was_wrapped {
                    result.push(Line::with_width(0, line.physical_lines[0].current_seqno()));
                }
                let last_idx = line.physical_lines.len().saturating_sub(1);
                for (idx, phys) in line.physical_lines.iter().enumerate() {
                    let this_row = line.first_row + idx as StableRowIndex;
                    if this_row >= first_row && this_row < last_row {
                        let last_phys_idx = phys.len().saturating_sub(1);
                        let cols = sel.cols_for_row(this_row, rectangular);
                        let last_col_idx = cols.end.saturating_sub(1).min(last_phys_idx);
                        let mut col_span = phys.columns_as_line(cols);
                        let seqno = col_span.current_seqno();
                        // Only trim trailing whitespace if we are the last line
                        // in a wrapped sequence
                        if idx == last_idx {
                            col_span.prune_trailing_blanks(seqno);
                        }

                        result
                            .last_mut()
                            .map(|line| line.append_line(col_span, seqno));

                        last_was_wrapped = last_col_idx == last_phys_idx
                            && phys
                                .get_cell(last_col_idx)
                                .map(|c| c.attrs().wrapped())
                                .unwrap_or(false);
                    }
                }
            }
        }

        result
    }

    /// Returns the selection text only
    pub fn selection_text(&self, pane: &Arc<dyn Pane>) -> String {
        let mut s = String::new();
        // As it was selected: the program may be drawing it on another row
        // right now, or be halfway through that
        {
            let state = self.pane_state(pane.pane_id());
            if let Some(memory) = &state.selection_memory {
                if memory.matches(&state.selection)
                    && memory.rectangular == state.selection.rectangular
                {
                    return memory.text.clone();
                }
            }
        }
        let rectangular = self.selection(pane.pane_id()).rectangular;
        if let Some(sel) = self
            .selection(pane.pane_id())
            .range
            .as_ref()
            .map(|r| r.normalize())
        {
            let mut last_was_wrapped = false;
            let first_row = sel.rows().start;
            let last_row = sel.rows().end;

            for line in pane.get_logical_lines(sel.rows()) {
                if !s.is_empty() && !last_was_wrapped {
                    s.push('\n');
                }
                let last_idx = line.physical_lines.len().saturating_sub(1);
                for (idx, phys) in line.physical_lines.iter().enumerate() {
                    let this_row = line.first_row + idx as StableRowIndex;
                    if this_row >= first_row && this_row < last_row {
                        let last_phys_idx = phys.len().saturating_sub(1);
                        let cols = sel.cols_for_row(this_row, rectangular);
                        let last_col_idx = cols.end.saturating_sub(1).min(last_phys_idx);
                        let col_span = phys.columns_as_str(cols);
                        // Only trim trailing whitespace if we are the last line
                        // in a wrapped sequence
                        if idx == last_idx {
                            s.push_str(col_span.trim_end());
                        } else {
                            s.push_str(&col_span);
                        }

                        last_was_wrapped = last_col_idx == last_phys_idx
                            && phys
                                .get_cell(last_col_idx)
                                .map(|c| c.attrs().wrapped())
                                .unwrap_or(false);
                    }
                }
            }
        }

        s
    }

    pub fn clear_selection(&mut self, pane: &Arc<dyn Pane>) {
        let mut selection = self.selection(pane.pane_id());
        selection.clear();
        selection.seqno = pane.get_current_seqno();
        self.window.as_ref().unwrap().invalidate();
    }

    /// Keeps the rows of the selection, for it to follow its text
    fn remember_selection(&mut self, pane: &Arc<dyn Pane>) {
        let selection = *self.selection(pane.pane_id());
        self.pane_state(pane.pane_id()).selection_memory = None;
        let text = self.selection_text(pane);
        let memory = SelectionMemory::rows_of(&selection).and_then(|rows| {
            Some(SelectionMemory {
                range: selection.range,
                origin: selection.origin,
                rectangular: selection.rectangular,
                first_row: rows.start,
                rows: exact_lines(pane, rows)?,
                text,
                lost_since: None,
            })
        });
        self.pane_state(pane.pane_id()).selection_memory = memory;
    }

    /// When the rows of the selection were written to since it was made: it
    /// stays if its text is still there, follows it if the program drew it
    /// on other rows, and is cleared otherwise. While a program is halfway
    /// through drawing, the text may be nowhere, so that takes a moment.
    pub fn update_selection_for_changed_lines(&mut self, pane: &Arc<dyn Pane>) {
        // The search overlay marks lines as dirty to force invalidate them
        // for highlighting purpose but also manipulates the selection and we
        // want to allow it to retain the selection it made!
        if pane.downcast_ref::<CopyOverlay>().is_some()
            || pane.downcast_ref::<QuickSelectOverlay>().is_some()
        {
            return;
        }
        let pane_id = pane.pane_id();
        self.note_cursor(pane);
        let extend_later = self.pane_state(pane_id).extend_later.take();
        if let Some(mode) = extend_later {
            self.extend_selection_at_mouse_cursor(mode, pane);
        }
        let selection = *self.selection(pane_id);
        let memory = self
            .pane_state(pane_id)
            .selection_memory
            .take()
            .filter(|memory| memory.matches(&selection));
        let rows = match (&memory, &selection.range) {
            (Some(memory), _) => memory.row_range(),
            (None, Some(range)) => range.rows(),
            (None, None) => return,
        };
        let lost = memory.as_ref().map_or(false, |m| m.lost_since.is_some());

        let dims = pane.get_dimensions();
        let viewport = self.get_viewport(pane_id).unwrap_or(dims.physical_top);
        let visible = viewport..viewport + dims.viewport_rows as StableRowIndex;
        // Before reading the lines: what is written after is seen next time
        let seqno = pane.get_current_seqno();
        let dirty = pane.get_changed_since(visible, selection.seqno);
        if !lost && !rows.clone().any(|row| dirty.contains(row)) {
            self.pane_state(pane_id).selection_memory = memory;
            return;
        }

        let Some(mut memory) = memory else {
            let mut selection = self.selection(pane_id);
            selection.clear();
            selection.seqno = seqno;
            return;
        };

        let mut now = exact_lines(pane, rows).filter(|lines| memory.same_text(lines));
        if now.is_none() {
            let screen = dims.physical_top..dims.physical_top + dims.viewport_rows as StableRowIndex;
            let changed = pane.get_changed_since(screen.clone(), selection.seqno);
            let (top, lines) = pane.get_lines(screen);
            if let Some(delta) = memory.moved_by(top, &lines, |row| changed.contains(row)) {
                memory.shift(delta);
                let start = (memory.first_row - top) as usize;
                now = Some(lines[start..start + memory.rows.len()].to_vec());
            }
        }

        if let Some(rows) = now {
            memory.rows = rows;
            memory.lost_since = None;
            let mut selection = self.selection(pane_id);
            selection.range = memory.range;
            selection.origin = memory.origin;
            selection.seqno = seqno;
        } else if memory.range.is_some() {
            let since = *memory.lost_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= LOST_SELECTION {
                let mut selection = self.selection(pane_id);
                selection.clear();
                selection.seqno = seqno;
                return;
            }
            // Not over whatever is there now
            self.selection(pane_id).range = None;
            self.update_next_frame_time(Some(Instant::now() + Duration::from_millis(50)));
        }
        self.pane_state(pane_id).selection_memory = Some(memory);
    }

    pub fn extend_selection_at_mouse_cursor(&mut self, mode: SelectionMode, pane: &Arc<dyn Pane>) {
        let pane_id = pane.pane_id();
        // The program may draw between looking where the text is and keeping
        // what is selected: that would be the text of another row. Then it is
        // done again.
        for tries_left in (0..5).rev() {
            let selection = *self.selection(pane_id);
            let memory = self.pane_state(pane_id).selection_memory.clone();
            let seqno = pane.get_current_seqno();
            self.extend_selection_once(mode, pane);
            if tries_left == 0 || pane.get_current_seqno() == seqno {
                break;
            }
            *self.selection(pane_id) = selection;
            self.pane_state(pane_id).selection_memory = memory;
        }

        let dims = pane.get_dimensions();
        let (position, y) = match self.pane_state(pane_id).mouse_terminal_coords {
            Some(coords) => coords,
            None => return,
        };

        // Scroll viewport when mouse mouves out of its vertical bounds
        if position.row == 0 && position.y_pixel_offset < 0 {
            self.set_viewport(pane.pane_id(), Some(y.saturating_sub(1)), dims);
        } else if position.row >= dims.viewport_rows as i64 {
            let top = self
                .get_viewport(pane.pane_id())
                .unwrap_or(dims.physical_top);
            self.set_viewport(pane.pane_id(), Some(top + 1), dims);
        }

        self.window.as_ref().unwrap().invalidate();
    }

    /// Whether the text of the selection, or the row of its origin, is where
    /// it was last seen
    fn selection_is_there(&self, pane: &Arc<dyn Pane>) -> bool {
        match &self.pane_state(pane.pane_id()).selection_memory {
            Some(memory) => {
                memory.lost_since.is_none()
                    && exact_lines(pane, memory.row_range())
                        .map_or(false, |lines| memory.same_text(&lines))
            }
            None => true,
        }
    }

    fn extend_selection_once(&mut self, mode: SelectionMode, pane: &Arc<dyn Pane>) {
        self.pane_state(pane.pane_id()).extend_later = None;
        // The origin may have moved since the last frame
        self.update_selection_for_changed_lines(pane);
        // Halfway through drawing, there may be the text of another row
        // where the origin was
        if self.is_drawing(pane) && !self.selection_is_there(pane) {
            self.pane_state(pane.pane_id()).extend_later = Some(mode);
            self.update_next_frame_time(Some(Instant::now() + Duration::from_millis(20)));
            return;
        }
        self.selection(pane.pane_id()).seqno = pane.get_current_seqno();
        let position = match self.pane_state(pane.pane_id()).mouse_terminal_coords {
            Some((position, _)) => position,
            None => return,
        };
        // The screen may have scrolled since the mouse was there
        let y = self
            .get_viewport(pane.pane_id())
            .unwrap_or_else(|| pane.get_dimensions().physical_top)
            + position.row as StableRowIndex;
        let x = position.column;
        match mode {
            SelectionMode::Cell | SelectionMode::Block => {
                // Origin is the cell in which the selection action started. E.g. the cell
                // that had the mouse over it when the left mouse button was pressed
                let origin = self
                    .selection(pane.pane_id())
                    .origin
                    .unwrap_or(SelectionCoordinate::x_y(x, y));
                self.selection(pane.pane_id()).origin = Some(origin);
                self.selection(pane.pane_id()).rectangular = mode == SelectionMode::Block;

                // Compute the start and end horizontall cell of the selection.
                // The selection extent depends on the mouse cursor position in relation
                // to the origin.
                let (start_x, end_x) = if mode == SelectionMode::Block {
                    if x >= origin.x {
                        // If the selection is extending forwards from the origin,
                        // it includes the origin
                        (origin.x, SelectionX::Cell(x).saturating_sub(1))
                    } else {
                        // If the selection is extending backwards from the origin,
                        // it doesn't include the origin
                        (origin.x.saturating_sub(1), SelectionX::Cell(x))
                    }
                } else {
                    if (x >= origin.x && y == origin.y) || y > origin.y {
                        // If the selection is extending forwards from the origin, it includes the
                        // origin and doesn't include the cell under the cursor. Note that the
                        // reported cell here is offset by -50% from the real cell you see on the
                        // screen, so this causes a visual cell on the screen to be selected when
                        // the mouse moves over 50% of its width, which effectively means the next
                        // cell is being reported here, hence it's excluded
                        (origin.x, SelectionX::Cell(x).saturating_sub(1))
                    } else {
                        // If the selection is extending backwards from the origin, it doesn't
                        // include the origin and includes the cell under the cursor, which has
                        // the same effect as described above when going backwards
                        (origin.x.saturating_sub(1), SelectionX::Cell(x))
                    }
                };

                self.selection(pane.pane_id()).range =
                    if mode == SelectionMode::Block && origin.x == x {
                        // Ignore rectangle selections with a width of zero
                        None
                    } else if origin.x != x || origin.y != y {
                        // Only considers a selection if the cursor moved from the origin point
                        Some(
                            SelectionRange::start(SelectionCoordinate {
                                x: start_x,
                                y: origin.y,
                            })
                            .extend(SelectionCoordinate { x: end_x, y }),
                        )
                    } else {
                        None
                    };
            }
            SelectionMode::Word => {
                let end_word = SelectionRange::word_around(SelectionCoordinate::x_y(x, y), &**pane);

                let start_coord = self
                    .selection(pane.pane_id())
                    .origin
                    .clone()
                    .unwrap_or(end_word.start);
                let start_word = SelectionRange::word_around(start_coord, &**pane);

                let selection_range = start_word.extend_with(end_word);
                self.selection(pane.pane_id()).range = Some(selection_range);
                self.selection(pane.pane_id()).rectangular = false;
            }
            SelectionMode::Line => {
                let end_line = SelectionRange::line_around(SelectionCoordinate::x_y(x, y), &**pane);

                let start_coord = self
                    .selection(pane.pane_id())
                    .origin
                    .clone()
                    .unwrap_or(end_line.start);
                let start_line = SelectionRange::line_around(start_coord, &**pane);

                let selection_range = start_line.extend_with(end_line);
                self.selection(pane.pane_id()).range = Some(selection_range);
                self.selection(pane.pane_id()).rectangular = false;
            }
            SelectionMode::SemanticZone => {
                let end_word = SelectionRange::zone_around(SelectionCoordinate::x_y(x, y), &**pane);

                let start_coord = self
                    .selection(pane.pane_id())
                    .origin
                    .clone()
                    .unwrap_or(end_word.start);
                let start_word = SelectionRange::zone_around(start_coord, &**pane);

                let selection_range = start_word.extend_with(end_word);
                self.selection(pane.pane_id()).range = Some(selection_range);
                self.selection(pane.pane_id()).rectangular = false;
            }
        }

        self.remember_selection(pane);
    }

    pub fn select_text_at_mouse_cursor(&mut self, mode: SelectionMode, pane: &Arc<dyn Pane>) {
        let (x, y) = match self.pane_state(pane.pane_id()).mouse_terminal_coords {
            Some(coords) => (coords.0.column, coords.1),
            None => return,
        };
        match mode {
            SelectionMode::Line => {
                let start = SelectionCoordinate::x_y(x, y);
                let selection_range = SelectionRange::line_around(start, &**pane);

                self.selection(pane.pane_id()).origin = Some(start);
                self.selection(pane.pane_id()).range = Some(selection_range);
                self.selection(pane.pane_id()).rectangular = false;
            }
            SelectionMode::Word => {
                let selection_range =
                    SelectionRange::word_around(SelectionCoordinate::x_y(x, y), &**pane);

                self.selection(pane.pane_id()).origin = Some(selection_range.start);
                self.selection(pane.pane_id()).range = Some(selection_range);
                self.selection(pane.pane_id()).rectangular = false;
            }
            SelectionMode::SemanticZone => {
                let selection_range =
                    SelectionRange::zone_around(SelectionCoordinate::x_y(x, y), &**pane);

                self.selection(pane.pane_id()).origin = Some(selection_range.start);
                self.selection(pane.pane_id()).range = Some(selection_range);
                self.selection(pane.pane_id()).rectangular = false;
            }
            SelectionMode::Cell | SelectionMode::Block => {
                self.selection(pane.pane_id())
                    .begin(SelectionCoordinate::x_y(x, y));
                self.selection(pane.pane_id()).rectangular = mode == SelectionMode::Block;
            }
        }

        self.selection(pane.pane_id()).seqno = pane.get_current_seqno();
        self.remember_selection(pane);
        self.window.as_ref().unwrap().invalidate();
    }
}
