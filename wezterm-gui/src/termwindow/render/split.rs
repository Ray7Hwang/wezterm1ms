use crate::termwindow::render::TripleLayerQuadAllocator;
use crate::termwindow::{UIItem, UIItemType};
use mux::pane::Pane;
use mux::tab::{PositionedSplit, SplitDirection};
use std::sync::Arc;

impl crate::TermWindow {
    pub fn paint_split(
        &mut self,
        layers: &mut TripleLayerQuadAllocator,
        split: &PositionedSplit,
        pane: &Arc<dyn Pane>,
    ) -> anyhow::Result<()> {
        let palette = pane.palette();
        let foreground = palette.split.to_linear();
        let cell_width = self.render_metrics.cell_size.width as f32;
        let cell_height = self.render_metrics.cell_size.height as f32;

        let border = self.get_os_border();
        let first_row_offset = if self.show_tab_bar && !self.config.tab_bar_at_bottom {
            self.tab_bar_pixel_height()?
        } else {
            0.
        } + border.top.get() as f32;

        let (padding_left, padding_top) = self.padding_left_top();

        let pos_y = split.top as f32 * cell_height + first_row_offset + padding_top;
        let pos_x = split.left as f32 * cell_width + padding_left + border.left.get() as f32;

        // On a card, a line that ends at its edge rather than at another
        // line goes all the way to it
        let card = (super::card::card_gap(&self.config, self.dimensions.dpi) > 0)
            .then(|| self.content_area());
        let thickness = if card.is_some() {
            1.
        } else {
            self.render_metrics.underline_height as f32
        };

        if split.direction == SplitDirection::Horizontal {
            let x = (pos_x + (cell_width / 2.0)).round();
            let mut top = pos_y - (cell_height / 2.0);
            let mut bottom = top + (1. + split.size as f32) * cell_height;
            if let Some(card) = &card {
                if split.top == 0 {
                    top = card.min_y();
                }
                if split.top + split.size >= self.terminal_size.rows {
                    bottom = card.max_y();
                }
            }
            self.filled_rectangle(
                layers,
                2,
                euclid::rect(x, top, thickness, bottom - top),
                foreground,
            )?;
            self.ui_items.push(UIItem {
                x: border.left.get() as usize
                    + padding_left as usize
                    + (split.left * cell_width as usize),
                width: cell_width as usize,
                y: padding_top as usize
                    + first_row_offset as usize
                    + split.top * cell_height as usize,
                height: split.size * cell_height as usize,
                item_type: UIItemType::Split(split.clone()),
            });
        } else {
            let y = (pos_y + (cell_height / 2.0)).round();
            let mut left = pos_x - (cell_width / 2.0);
            let mut right = left + (1.0 + split.size as f32) * cell_width;
            if let Some(card) = &card {
                if split.left == 0 {
                    left = card.min_x();
                }
                if split.left + split.size >= self.terminal_size.cols {
                    right = card.max_x();
                }
            }
            self.filled_rectangle(
                layers,
                2,
                euclid::rect(left, y, right - left, thickness),
                foreground,
            )?;
            self.ui_items.push(UIItem {
                x: border.left.get() as usize
                    + padding_left as usize
                    + (split.left * cell_width as usize),
                width: split.size * cell_width as usize,
                y: padding_top as usize
                    + first_row_offset as usize
                    + split.top * cell_height as usize,
                height: cell_height as usize,
                item_type: UIItemType::Split(split.clone()),
            });
        }

        Ok(())
    }
}
