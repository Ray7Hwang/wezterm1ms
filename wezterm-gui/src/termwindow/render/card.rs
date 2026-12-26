//! The terminal as a card: with content_card_gap, it and the panel of the
//! sidebar stand apart from the edges of the window and from each other, on
//! the color of the tab bar, with rounded corners and a thin outline.
//!
//! The terminal's own drawing knows nothing of it but the room it takes:
//! content_card_insets() is added to the padding where the rows and columns
//! are worked out (resize.rs, mod.rs) and where they are drawn and clicked
//! (padding_left_top). The panes' backgrounds end at content_area(). The
//! rest, with the corners, is painted over them by paint_content_card():
//! a color, or glass with a light on it, see glass.rs.

use crate::customglyph::*;
use crate::quad::{QuadTrait, TripleLayerQuadAllocator};
use config::ConfigHandle;
use window::color::LinearRgba;
use window::RectF;

/// Pixels that the card leaves free on each side, inside the tab bar, the
/// borders of the window and the sidebar
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CardInsets {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

// What is outside of a rounded corner is the square less a quarter of a
// circle, in two curves of 45 degrees: they meet 1 - cos 45 degrees from
// either side, with their control points 1 - tan 22.5 degrees along it
const MID: BlockCoord = BlockCoord::Frac(29, 99);
const CTRL: BlockCoord = BlockCoord::Frac(58, 99);
const MID_FAR: BlockCoord = BlockCoord::Frac(70, 99);
const CTRL_FAR: BlockCoord = BlockCoord::Frac(41, 99);
const ZERO: BlockCoord = BlockCoord::Zero;
const ONE: BlockCoord = BlockCoord::One;

const OUTSIDE_TOP_LEFT: &[Poly] = &[Poly {
    path: &[
        PolyCommand::MoveTo(ZERO, ZERO),
        PolyCommand::LineTo(ONE, ZERO),
        PolyCommand::QuadTo { control: (CTRL, ZERO), to: (MID, MID) },
        PolyCommand::QuadTo { control: (ZERO, CTRL), to: (ZERO, ONE) },
        PolyCommand::Close,
    ],
    intensity: BlockAlpha::Full,
    style: PolyStyle::Fill,
}];

const OUTSIDE_TOP_RIGHT: &[Poly] = &[Poly {
    path: &[
        PolyCommand::MoveTo(ONE, ZERO),
        PolyCommand::LineTo(ZERO, ZERO),
        PolyCommand::QuadTo { control: (CTRL_FAR, ZERO), to: (MID_FAR, MID) },
        PolyCommand::QuadTo { control: (ONE, CTRL), to: (ONE, ONE) },
        PolyCommand::Close,
    ],
    intensity: BlockAlpha::Full,
    style: PolyStyle::Fill,
}];

const OUTSIDE_BOTTOM_LEFT: &[Poly] = &[Poly {
    path: &[
        PolyCommand::MoveTo(ZERO, ONE),
        PolyCommand::LineTo(ONE, ONE),
        PolyCommand::QuadTo { control: (CTRL, ONE), to: (MID, MID_FAR) },
        PolyCommand::QuadTo { control: (ZERO, CTRL_FAR), to: (ZERO, ZERO) },
        PolyCommand::Close,
    ],
    intensity: BlockAlpha::Full,
    style: PolyStyle::Fill,
}];

const OUTSIDE_BOTTOM_RIGHT: &[Poly] = &[Poly {
    path: &[
        PolyCommand::MoveTo(ONE, ONE),
        PolyCommand::LineTo(ZERO, ONE),
        PolyCommand::QuadTo { control: (CTRL_FAR, ONE), to: (MID_FAR, MID_FAR) },
        PolyCommand::QuadTo { control: (ONE, CTRL_FAR), to: (ONE, ZERO) },
        PolyCommand::Close,
    ],
    intensity: BlockAlpha::Full,
    style: PolyStyle::Fill,
}];

/// The gap between the cards, in pixels; 0 when there are none
pub fn card_gap(config: &ConfigHandle, dpi: usize) -> usize {
    (config.content_card_gap.max(0.) * dpi as f32 / 96.).round() as usize
}

/// `beside_strip`: the strip of the sidebar is right next to the terminal,
/// and its buttons stand apart from it already
pub fn card_insets(
    config: &ConfigHandle,
    dpi: usize,
    show_tab_bar: bool,
    beside_strip: bool,
) -> CardInsets {
    let gap = card_gap(config, dpi);
    let at_bottom = config.tab_bar_at_bottom;
    CardInsets {
        left: gap,
        top: if show_tab_bar && !at_bottom { 0 } else { gap },
        right: if beside_strip { 0 } else { gap },
        bottom: if show_tab_bar && at_bottom { 0 } else { gap },
    }
}

impl crate::TermWindow {
    pub fn content_card_insets(&self, dpi: usize) -> CardInsets {
        card_insets(
            &self.config,
            dpi,
            self.show_tab_bar,
            self.file_sidebar_is_strip_only(),
        )
    }

    pub fn content_card_radius(&self) -> f32 {
        (self.config.content_card_radius.max(0.) * self.dimensions.dpi as f32 / 96.).round()
    }

    /// Where the panes' backgrounds go: the card, or without one all that
    /// is below the tab bar, the sidebar being drawn over it
    pub fn content_area(&self) -> RectF {
        let border = self.get_os_border();
        let tab_bar = if self.show_tab_bar {
            self.tab_bar_pixel_height().unwrap_or(0.)
        } else {
            0.
        };
        let (top_bar, bottom_bar) = if self.config.tab_bar_at_bottom {
            (0., tab_bar)
        } else {
            (tab_bar, 0.)
        };
        let width = self.dimensions.pixel_width as f32;
        let height = self.dimensions.pixel_height as f32;
        let top = border.top.get() as f32 + top_bar;
        if card_gap(&self.config, self.dimensions.dpi) == 0 {
            return euclid::rect(0., top, width, (height - top).max(0.));
        }
        let insets = self.content_card_insets(self.dimensions.dpi);
        let sidebar =
            self.file_sidebar_reserved_width(self.dimensions.dpi, self.dimensions.pixel_width);
        let left = border.left.get() as f32 + insets.left as f32;
        let top = top + insets.top as f32;
        let right = width - (border.right.get() + sidebar + insets.right) as f32;
        let bottom = height - border.bottom.get() as f32 - bottom_bar - insets.bottom as f32;
        euclid::rect(left, top, (right - left).max(0.), (bottom - top).max(0.))
    }

    /// The color around the cards: that of the tab bar
    pub fn chrome_color(&self) -> LinearRgba {
        if self.focused.is_some() {
            self.config.window_frame.active_titlebar_bg
        } else {
            self.config.window_frame.inactive_titlebar_bg
        }
        .to_linear()
    }

    /// Paints what is around the cards over the panes, with the panel of
    /// the sidebar as the second one, their outlines and their corners
    pub fn paint_content_card(
        &mut self,
        layers: &mut TripleLayerQuadAllocator,
    ) -> anyhow::Result<()> {
        if card_gap(&self.config, self.dimensions.dpi) == 0 {
            return Ok(());
        }
        const LAYER: usize = 2;
        let line = self
            .config
            .ui_colors
            .as_ref()
            .and_then(|c| c.line)
            .map(|c| c.to_linear())
            .unwrap_or_else(|| self.palette().split.to_linear());
        let width = self.dimensions.pixel_width as f32;
        let height = self.dimensions.pixel_height as f32;

        // From left to right, as tall as each other
        let mut cards = vec![self.content_area()];
        let slid = self.file_sidebar_panel_slid();
        if let Some(panel) = self.file_sidebar_geometry().and_then(|g| g.panel) {
            let panel = panel.translate(euclid::vec2(slid, 0.));
            self.paint_under_card(layers, 0, panel)?;
            // As see-through as the terminal, so that they match
            let surface = self
                .file_sidebar_surface_color()
                .mul_alpha(self.config.window_background_opacity);
            self.filled_rectangle(layers, 0, panel, surface)?;
            cards.push(panel);
        }
        let (top, bottom) = (cards[0].min_y(), cards[0].max_y());

        let mut around = vec![
            euclid::rect(0., 0., width, top),
            euclid::rect(0., bottom, width, height - bottom),
        ];
        let mut x = 0.;
        for card in &cards {
            around.push(euclid::rect(x, top, card.min_x() - x, bottom - top));
            x = card.max_x();
        }
        around.push(euclid::rect(x, top, width - x, bottom - top));
        for rect in around {
            self.paint_chrome(layers, LAYER, rect)?;
        }
        if !self
            .window_state
            .intersects(window::WindowState::MAXIMIZED | window::WindowState::FULL_SCREEN)
        {
            let top = self.get_os_border().top.get() as f32;
            self.paint_glass_rim(layers, LAYER, euclid::rect(0., top, width, 1.), 1.)?;
        }

        let radius = self.content_card_radius();
        for card in &cards {
            for rect in [
                euclid::rect(card.min_x(), card.min_y(), card.width(), 1.),
                euclid::rect(card.min_x(), card.max_y() - 1., card.width(), 1.),
                euclid::rect(card.min_x(), card.min_y(), 1., card.height()),
                euclid::rect(card.max_x() - 1., card.min_y(), 1., card.height()),
            ] {
                self.filled_rectangle(layers, LAYER, rect, line)?;
                self.paint_edge_light(layers, LAYER, rect)?;
            }

            // Each corner twice: the outline fills what is outside of the
            // inner circle, then the chrome what is outside of the outer
            // one, which leaves a ring a pixel wide
            for (inset, ring) in [(1., true), (0., false)] {
                let r = radius - inset;
                if r < 2. {
                    continue;
                }
                let (x0, y0) = (card.min_x() + inset, card.min_y() + inset);
                let (x1, y1) = (card.max_x() - inset - r, card.max_y() - inset - r);
                for (x, y, poly) in [
                    (x0, y0, OUTSIDE_TOP_LEFT),
                    (x1, y0, OUTSIDE_TOP_RIGHT),
                    (x0, y1, OUTSIDE_BOTTOM_LEFT),
                    (x1, y1, OUTSIDE_BOTTOM_RIGHT),
                ] {
                    // It is small enough for one color, whatever is around
                    let middle = (x + r / 2., y + r / 2.);
                    let color = if ring {
                        self.edge_at(line, middle.0, middle.1)
                    } else {
                        self.chrome_at(middle.0, middle.1)
                    };
                    self.poly_quad(
                        layers,
                        LAYER,
                        euclid::point2(x, y),
                        poly,
                        1,
                        euclid::size2(r, r),
                        color,
                    )?
                    .set_grayscale();
                }
            }
        }
        Ok(())
    }
}
