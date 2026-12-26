use crate::tabbar::{TabBarItem, TabEntry};
use crate::termwindow::box_model::*;
use crate::termwindow::motion::highlight_id;
use crate::termwindow::render::corners::*;

use crate::termwindow::render::window_buttons::window_button_element;
use crate::termwindow::{MouseCapture, UIItem, UIItemType};
use crate::utilsprites::RenderMetrics;
use config::{Dimension, DimensionContext, TabBarColors};
use finl_unicode::grapheme_clusters::Graphemes;
use std::borrow::Cow;
use std::rc::Rc;
use wezterm_font::LoadedFont;
use wezterm_term::color::{ColorAttribute, ColorPalette, SrgbaTuple};
use std::time::Instant;
use window::color::LinearRgba;
use window::{
    IntegratedTitleButton, IntegratedTitleButtonAlignment, IntegratedTitleButtonStyle, RectF,
};

// The buttons' icons are Fluent UI System Icons, as in the sidebar
use crate::termwindow::sidebar::icons::{
    TAB_CLOSE as X_BUTTON, TAB_NEW as PLUS_BUTTON, TAB_SETTINGS as GEAR_BUTTON, TAB_SIDEBAR,
    TAB_SIDEBAR_OPEN, TAB_SIDEBAR_UPDATE,
};

impl crate::TermWindow {
    pub fn invalidate_fancy_tab_bar(&mut self) {
        self.fancy_tab_bar.take();
        // The sidebar keeps laid out elements too, which point into the
        // same glyph atlas and go stale with it
        self.invalidate_file_sidebar();
    }

    /// `hovered_tab` is the inactive tab under the mouse, which shows its
    /// close button: see set_tab_width.
    pub fn build_fancy_tab_bar(
        &self,
        palette: &ColorPalette,
        hovered_tab: Option<usize>,
    ) -> anyhow::Result<ComputedElement> {
        let tab_bar_height = self.tab_bar_pixel_height()?;
        let font = self.fonts.title_font()?;
        let key_font = self.fonts.title_small_font()?;
        let metrics = RenderMetrics::with_font_metrics(&font.metrics());
        let card_height = tab_card_height(&metrics, self.config.fancy_tab_height, tab_bar_height);
        let items = self.tab_bar.items();
        let colors = self
            .config
            .colors
            .as_ref()
            .and_then(|c| c.tab_bar.as_ref())
            .cloned()
            .unwrap_or_else(TabBarColors::default);

        let mut left_status = vec![];
        let mut left_eles = vec![];
        let mut right_eles = vec![];
        let bar_colors = ElementColors {
            border: BorderColor::default(),
            bg: if self.focused.is_some() {
                self.config.window_frame.active_titlebar_bg
            } else {
                self.config.window_frame.inactive_titlebar_bg
            }
            .to_linear()
            .into(),
            text: if self.focused.is_some() {
                self.config.window_frame.active_titlebar_fg
            } else {
                self.config.window_frame.inactive_titlebar_fg
            }
            .to_linear()
            .into(),
        };
        let tab_vertical_alignment = if self.config.tab_bar_at_bottom {
            VerticalAlign::Top
        } else {
            VerticalAlign::Bottom
        };

        let item_to_elem = |item: &TabEntry| -> Element {
            let element = Element::with_line(&font, &item.title, palette);

            let bg_color = item
                .title
                .get_cell(0)
                .and_then(|c| match c.attrs().background() {
                    ColorAttribute::Default => None,
                    col => Some(palette.resolve_bg(col)),
                });
            let fg_color = item
                .title
                .get_cell(0)
                .and_then(|c| match c.attrs().foreground() {
                    ColorAttribute::Default => None,
                    col => Some(palette.resolve_fg(col)),
                });

            let new_tab = colors.new_tab();
            let new_tab_hover = colors.new_tab_hover();
            // The sidebar's button is in the accent color of the sidebar
            // while the sidebar shows
            // Its icon tells whether the sidebar is open: the panel is filled
            let sidebar_open =
                item.item == TabBarItem::SidebarButton && self.file_sidebar_visible();
            let active_tab = colors.active_tab();
            let is_bottom = self.config.tab_bar_at_bottom;

            match item.item {
                TabBarItem::RightStatus | TabBarItem::LeftStatus | TabBarItem::None => element
                    .item_type(UIItemType::TabBar(TabBarItem::None))
                    .line_height(Some(self.config.fancy_tab_bar_height as f64))
                    .margin(BoxDimension {
                        left: Dimension::Cells(0.),
                        right: Dimension::Cells(0.),
                        top: Dimension::Cells(0.0),
                        bottom: Dimension::Cells(0.),
                    })
                    .padding(BoxDimension {
                        left: Dimension::Cells(0.5),
                        right: Dimension::Cells(0.),
                        top: Dimension::Cells(0.),
                        bottom: Dimension::Cells(0.),
                    })
                    .border(BoxDimension::new(Dimension::Pixels(0.)))
                    .colors(bar_colors.clone()),
                TabBarItem::NewTabButton => Element::new(
                    &font,
                    ElementContent::Poly {
                        line_width: metrics.underline_height.max(2),
                        poly: SizedPoly {
                            poly: PLUS_BUTTON,
                            width: Dimension::Pixels(metrics.cell_size.height as f32 / 2.),
                            height: Dimension::Pixels(metrics.cell_size.height as f32 / 2.),
                        },
                    },
                )
                .vertical_align(VerticalAlign::Middle)
                .item_type(UIItemType::TabBar(item.item.clone()))
                .margin(BoxDimension {
                    left: Dimension::Cells(0.5),
                    right: Dimension::Cells(0.),
                    top: Dimension::Cells(0.2),
                    bottom: Dimension::Cells(0.),
                })
                .padding(BoxDimension {
                    left: Dimension::Cells(0.5),
                    right: Dimension::Cells(0.5),
                    top: Dimension::Cells(0.2),
                    bottom: Dimension::Cells(0.25),
                })
                .border(BoxDimension::new(Dimension::Pixels(1.)))
                .colors(ElementColors {
                    border: BorderColor::default(),
                    bg: new_tab.bg_color.to_linear().into(),
                    text: new_tab.fg_color.to_linear().into(),
                })
                .hover_colors(Some(ElementColors {
                    border: BorderColor::default(),
                    bg: new_tab_hover.bg_color.to_linear().into(),
                    text: new_tab_hover.fg_color.to_linear().into(),
                })),
                // Sized and padded by card_settings_button, in the colors of
                // the new tab button. The underline is too thick a stroke for
                // the teeth and the hole: about 2px at a 33px high cell.
                TabBarItem::SettingsButton | TabBarItem::SidebarButton => Element::new(
                    &font,
                    ElementContent::Poly {
                        line_width: (metrics.cell_size.height as f32 / 16.).round().max(1.)
                            as isize,
                        poly: SizedPoly {
                            poly: match item.item {
                                TabBarItem::SidebarButton if sidebar_open => TAB_SIDEBAR_OPEN,
                                TabBarItem::SidebarButton if crate::update::available() => {
                                    TAB_SIDEBAR_UPDATE
                                }
                                TabBarItem::SidebarButton => TAB_SIDEBAR,
                                _ => GEAR_BUTTON,
                            },
                            width: Dimension::Pixels(metrics.cell_size.height as f32 / 2.),
                            height: Dimension::Pixels(metrics.cell_size.height as f32 / 2.),
                        },
                    },
                )
                .vertical_align(VerticalAlign::Middle)
                .item_type(UIItemType::TabBar(item.item.clone()))
                .border(BoxDimension::new(Dimension::Pixels(1.)))
                .colors(ElementColors {
                    border: BorderColor::default(),
                    bg: new_tab.bg_color.to_linear().into(),
                    text: new_tab.fg_color.to_linear().into(),
                })
                .hover_colors(Some(ElementColors {
                    border: BorderColor::default(),
                    bg: new_tab_hover.bg_color.to_linear().into(),
                    text: new_tab_hover.fg_color.to_linear().into(),
                })),
                TabBarItem::Tab { active, .. } if active => element
                    .vertical_align(tab_vertical_alignment)
                    .item_type(UIItemType::TabBar(item.item.clone()))
                    .margin(if is_bottom {
                        BoxDimension {
                            left: Dimension::Cells(0.),
                            right: Dimension::Cells(0.),
                            top: Dimension::Cells(0.),
                            bottom: Dimension::Cells(0.2),
                        }
                    } else {
                        BoxDimension {
                            left: Dimension::Cells(0.),
                            right: Dimension::Cells(0.),
                            top: Dimension::Cells(0.2),
                            bottom: Dimension::Cells(0.),
                        }
                    })
                    .padding(BoxDimension {
                        left: Dimension::Cells(0.5),
                        right: Dimension::Cells(0.5),
                        top: Dimension::Cells(0.25),
                        bottom: Dimension::Cells(0.25),
                    })
                    .border(BoxDimension::new(Dimension::Pixels(1.)))
                    .border_corners(Some(if is_bottom {
                        Corners {
                            top_left: SizedPoly::none(),
                            top_right: SizedPoly::none(),
                            bottom_left: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: BOTTOM_LEFT_ROUNDED_CORNER,
                            },
                            bottom_right: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: BOTTOM_RIGHT_ROUNDED_CORNER,
                            },
                        }
                    } else {
                        Corners {
                            top_left: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: TOP_LEFT_ROUNDED_CORNER,
                            },
                            top_right: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: TOP_RIGHT_ROUNDED_CORNER,
                            },
                            bottom_left: SizedPoly::none(),
                            bottom_right: SizedPoly::none(),
                        }
                    }))
                    .colors(ElementColors {
                        border: BorderColor::new(
                            bg_color
                                .unwrap_or_else(|| active_tab.bg_color.into())
                                .to_linear(),
                        ),
                        bg: bg_color
                            .unwrap_or_else(|| active_tab.bg_color.into())
                            .to_linear()
                            .into(),
                        text: fg_color
                            .unwrap_or_else(|| active_tab.fg_color.into())
                            .to_linear()
                            .into(),
                    }),
                TabBarItem::Tab { .. } => element
                    .vertical_align(tab_vertical_alignment)
                    .item_type(UIItemType::TabBar(item.item.clone()))
                    .margin(if is_bottom {
                        BoxDimension {
                            left: Dimension::Cells(0.),
                            right: Dimension::Cells(0.),
                            top: Dimension::Cells(0.),
                            bottom: Dimension::Cells(0.2),
                        }
                    } else {
                        BoxDimension {
                            left: Dimension::Cells(0.),
                            right: Dimension::Cells(0.),
                            top: Dimension::Cells(0.2),
                            bottom: Dimension::Cells(0.),
                        }
                    })
                    .padding(BoxDimension {
                        left: Dimension::Cells(0.5),
                        right: Dimension::Cells(0.5),
                        top: Dimension::Cells(0.25),
                        bottom: Dimension::Cells(0.25),
                    })
                    .border(BoxDimension::new(Dimension::Pixels(1.)))
                    .border_corners(Some(if is_bottom {
                        Corners {
                            top_left: SizedPoly {
                                width: Dimension::Cells(0.),
                                height: Dimension::Cells(0.33),
                                poly: &[],
                            },
                            top_right: SizedPoly {
                                width: Dimension::Cells(0.),
                                height: Dimension::Cells(0.33),
                                poly: &[],
                            },
                            bottom_left: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: BOTTOM_LEFT_ROUNDED_CORNER,
                            },
                            bottom_right: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: BOTTOM_RIGHT_ROUNDED_CORNER,
                            },
                        }
                    } else {
                        Corners {
                            top_left: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: TOP_LEFT_ROUNDED_CORNER,
                            },
                            top_right: SizedPoly {
                                width: Dimension::Cells(0.5),
                                height: Dimension::Cells(0.5),
                                poly: TOP_RIGHT_ROUNDED_CORNER,
                            },
                            bottom_left: SizedPoly {
                                width: Dimension::Cells(0.),
                                height: Dimension::Cells(0.33),
                                poly: &[],
                            },
                            bottom_right: SizedPoly {
                                width: Dimension::Cells(0.),
                                height: Dimension::Cells(0.33),
                                poly: &[],
                            },
                        }
                    }))
                    .colors({
                        let inactive_tab = colors.inactive_tab();
                        let bg = bg_color
                            .unwrap_or_else(|| inactive_tab.bg_color.into())
                            .to_linear();
                        let edge = colors.inactive_tab_edge().to_linear();
                        ElementColors {
                            border: BorderColor {
                                left: bg,
                                right: edge,
                                top: bg,
                                bottom: bg,
                            },
                            bg: bg.into(),
                            text: fg_color
                                .unwrap_or_else(|| inactive_tab.fg_color.into())
                                .to_linear()
                                .into(),
                        }
                    })
                    .hover_colors({
                        let inactive_tab_hover = colors.inactive_tab_hover();
                        Some(ElementColors {
                            border: BorderColor::new(
                                bg_color
                                    .unwrap_or_else(|| inactive_tab_hover.bg_color.into())
                                    .to_linear(),
                            ),
                            bg: bg_color
                                .unwrap_or_else(|| inactive_tab_hover.bg_color.into())
                                .to_linear()
                                .into(),
                            text: fg_color
                                .unwrap_or_else(|| inactive_tab_hover.fg_color.into())
                                .to_linear()
                                .into(),
                        })
                    }),
                TabBarItem::WindowButton(button) => window_button_element(
                    button,
                    self.window_state.contains(window::WindowState::MAXIMIZED),
                    &font,
                    &metrics,
                    &self.config,
                ),
            }
        };

        // Where the tabs are in left_eles, to fit them into the bar later
        let mut tab_slots = vec![];

        // Reserve space for the native titlebar buttons
        if self
            .config
            .window_decorations
            .contains(::window::WindowDecorations::INTEGRATED_BUTTONS)
            && self.config.integrated_title_button_style == IntegratedTitleButtonStyle::MacOsNative
            && !self.window_state.contains(window::WindowState::FULL_SCREEN)
        {
            left_status.push(
                Element::new(&font, ElementContent::Text("".to_string())).margin(BoxDimension {
                    left: Dimension::Cells(4.0), // FIXME: determine exact width of macos ... buttons
                    right: Dimension::Cells(0.),
                    top: Dimension::Cells(0.),
                    bottom: Dimension::Cells(0.),
                }),
            );
        }

        for item in items {
            match item.item {
                TabBarItem::LeftStatus => left_status.push(item_to_elem(item)),
                TabBarItem::None | TabBarItem::RightStatus => right_eles.push(item_to_elem(item)),
                TabBarItem::WindowButton(_) => {
                    if self.config.integrated_title_button_alignment
                        == IntegratedTitleButtonAlignment::Left
                    {
                        left_eles.push(item_to_elem(item))
                    } else {
                        right_eles.push(item_to_elem(item))
                    }
                }
                TabBarItem::Tab { tab_idx, active } => {
                    let mut elem = card_tab(item_to_elem(item), &metrics, card_height);
                    if let ElementContent::Children(kids) = &mut elem.content {
                        for kid in kids.iter_mut() {
                            kid.ellipsis = true;
                        }
                        if self.config.show_close_tab_button_in_tabs {
                            kids.push(make_x_button(&font, &metrics, &colors, tab_idx, active));
                        }
                    }
                    tab_slots.push(left_eles.len());
                    left_eles.push(elem);
                }
                TabBarItem::NewTabButton => {
                    left_eles.push(card_new_tab_button(
                        item_to_elem(item),
                        &metrics,
                        card_height,
                    ))
                }
                // Comes after the right status and before the window
                // buttons, so it sits right next to the latter
                TabBarItem::SettingsButton => {
                    right_eles.push(card_settings_button(
                        item_to_elem(item),
                        &metrics,
                        self.dimensions.dpi as f32,
                        tab_bar_height,
                    ))
                }
                // Lit while the sidebar shows, see sidebar_on
                TabBarItem::SidebarButton => right_eles.push(card_settings_button(
                    item_to_elem(item),
                    &metrics,
                    self.dimensions.dpi as f32,
                    tab_bar_height,
                )),
            }
        }

        let window_buttons_at_left = self
            .config
            .window_decorations
            .contains(window::WindowDecorations::INTEGRATED_BUTTONS)
            && (self.config.integrated_title_button_alignment
                == IntegratedTitleButtonAlignment::Left
                || self.config.integrated_title_button_style
                    == IntegratedTitleButtonStyle::MacOsNative);

        let left_padding = if window_buttons_at_left {
            if self.config.integrated_title_button_style == IntegratedTitleButtonStyle::MacOsNative
            {
                if !self.window_state.contains(window::WindowState::FULL_SCREEN) {
                    // The buttons are bigger since macOS 26: the green one
                    // ends at 69pt, and with 70 the first tab touched it.
                    // 79 leaves the same 9pt as left of the red one (261204)
                    Dimension::Pixels(79.0)
                } else {
                    Dimension::Cells(0.5)
                }
            } else {
                Dimension::Pixels(0.0)
            }
        } else {
            Dimension::Cells(0.5)
        };

        let border = self.get_os_border();
        let bar_width =
            self.dimensions.pixel_width as f32 - (border.left + border.right).get() as f32;
        let context = LayoutContext {
            height: DimensionContext {
                dpi: self.dimensions.dpi as f32,
                pixel_max: self.dimensions.pixel_height as f32,
                pixel_cell: metrics.cell_size.height as f32,
            },
            width: DimensionContext {
                dpi: self.dimensions.dpi as f32,
                pixel_max: self.dimensions.pixel_width as f32,
                pixel_cell: metrics.cell_size.width as f32,
            },
            bounds: euclid::rect(border.left.get() as f32, 0., bar_width, tab_bar_height),
            metrics: &metrics,
            gl_state: self.render_state.as_ref().unwrap(),
            zindex: 10,
        };

        // The Windows style buttons are as tall as the bar, as native ones
        // are: their icons sit in the middle of it, level with the tabs, and
        // their hover background reaches the top edge, so that the close
        // button of a maximized window is still hit in the very corner.
        if self.config.integrated_title_button_style == IntegratedTitleButtonStyle::Windows {
            for elem in left_eles.iter_mut().chain(right_eles.iter_mut()) {
                if matches!(
                    elem.item_type,
                    Some(UIItemType::TabBar(TabBarItem::WindowButton(_)))
                ) {
                    self.fill_bar_height(&context, elem, tab_bar_height)?;
                }
                // A square as wide as the strip of the sidebar below it,
                // which puts its cross right above the icons there
                if matches!(
                    elem.item_type,
                    Some(UIItemType::TabBar(TabBarItem::WindowButton(
                        IntegratedTitleButton::Close
                    )))
                ) && self.config.integrated_title_button_alignment
                    == IntegratedTitleButtonAlignment::Right
                    && self.strip_matches_tab_bar()
                {
                    let icon = self.compute_element(&context, elem)?.content_rect.width();
                    let side = ((tab_bar_height - icon) / 2.).floor().max(0.);
                    elem.padding.left = Dimension::Pixels(side);
                    elem.padding.right = Dimension::Pixels((tab_bar_height - icon - side).max(0.));
                }
            }
        }

        let icon_width = self.config.tab_icon_width * metrics.cell_size.width as f32;
        for &slot in &tab_slots {
            let icon_at = self.make_key_cap(&context, &mut left_eles[slot], &key_font, &metrics)?;
            if icon_width > 0. {
                self.fix_icon_width(&context, &mut left_eles[slot], icon_at, icon_width)?;
            }
        }

        // Tabs are as wide as their titles, or tab_min_width if that is
        // wider, while they all fit in the bar. When they don't, the widest
        // tabs give up width first, so that a short title is never cut while
        // there is room to spare elsewhere; upstream gave every tab the same
        // share of the whole window instead, which cut titles even with half
        // of the bar empty.
        if !tab_slots.is_empty() {
            let width_of = |elems: Vec<Element>, left_padding: Dimension| {
                let group =
                    Element::new(&font, ElementContent::Children(elems)).padding(BoxDimension {
                        left: left_padding,
                        ..BoxDimension::default()
                    });
                self.compute_element(&context, &group)
                    .map(|computed| computed.bounds.width())
            };
            let others = left_eles
                .iter()
                .enumerate()
                .filter(|(idx, _)| !tab_slots.contains(idx))
                .map(|(_, elem)| elem.clone())
                .collect();
            // However many tabs there are, some of the bar is left empty in
            // front of the buttons on the right, to drag the window by
            let drag_gap = DRAG_GAP_PT * self.dimensions.dpi as f32 / 72.;
            let fixed = width_of(others, left_padding)?
                + width_of(left_status.clone(), Dimension::Pixels(0.))?
                + width_of(right_eles.clone(), Dimension::Pixels(0.))?
                + drag_gap;

            // The minimum is for the card, its border box, like the cap
            let min_width = self.config.tab_min_width as f32 * metrics.cell_size.width as f32;
            let mut natural = vec![];
            let mut widths = vec![];
            let mut margins = vec![];
            for &slot in &tab_slots {
                let computed = self.compute_element(&context, &left_eles[slot])?;
                let width = computed.bounds.width();
                let margin = width - computed.border_rect.width();
                natural.push(width);
                widths.push(width.max(min_width + margin));
                margins.push(margin);
            }
            // A few pixels for rounding, so that the last tab is not cut
            let available = bar_width - fixed - 4.;
            let cap = tab_width_cap(&widths, available).unwrap_or(f32::INFINITY);
            for (((&slot, natural), width), margin) in
                tab_slots.iter().zip(natural).zip(widths).zip(margins)
            {
                let width = width.min(cap);
                if width != natural {
                    let hovered = matches!(
                        left_eles[slot].item_type,
                        Some(UIItemType::TabBar(TabBarItem::Tab { tab_idx, .. }))
                            if Some(tab_idx) == hovered_tab
                    );
                    set_tab_width(&mut left_eles[slot], width - margin, hovered, &metrics);
                }
            }
        }

        let mut children = vec![];

        if !left_status.is_empty() {
            children.push(
                Element::new(&font, ElementContent::Children(left_status))
                    .colors(bar_colors.clone()),
            );
        }

        children.push(
            Element::new(&font, ElementContent::Children(left_eles))
                .vertical_align(tab_vertical_alignment)
                // As tall as the bar, so that the tab cards can center in it
                .min_height(Some(Dimension::Pixels(tab_bar_height)))
                .colors(bar_colors.clone())
                .padding(BoxDimension {
                    left: left_padding,
                    right: Dimension::Cells(0.),
                    top: Dimension::Cells(0.),
                    bottom: Dimension::Cells(0.),
                })
                .zindex(1),
        );
        children.push(
            Element::new(&font, ElementContent::Children(right_eles))
                // As tall as the bar, like the tabs, so that the buttons
                // center in it and line up with the tabs and the new tab
                // button. Otherwise the group was only as tall as the window
                // buttons, and sat at the top of the bar.
                .min_height(Some(Dimension::Pixels(tab_bar_height)))
                .colors(bar_colors.clone())
                .float(Float::Right),
        );

        let content = ElementContent::Children(children);

        let tabs = Element::new(&font, content)
            .display(DisplayType::Block)
            .item_type(UIItemType::TabBar(TabBarItem::None))
            .min_width(Some(Dimension::Pixels(self.dimensions.pixel_width as f32)))
            .min_height(Some(Dimension::Pixels(tab_bar_height)))
            .vertical_align(tab_vertical_alignment)
            .colors(bar_colors);

        let mut computed = self.compute_element(&context, &tabs)?;

        computed.translate(euclid::vec2(
            0.,
            if self.config.tab_bar_at_bottom {
                self.dimensions.pixel_height as f32
                    - (computed.bounds.height() + border.bottom.get() as f32)
            } else {
                border.top.get() as f32
            },
        ));

        if self.has_cards() {
            // It is painted already, by paint_content_card: glass, or with a
            // light on it
            let hover = self
                .has_glass()
                .then(|| self.highlight_color(LinearRgba::TRANSPARENT, true));
            see_through(&mut computed, self.chrome_color(), hover);
        }
        Ok(computed)
    }

    /// Draws the key of a tab, `F1 ` to `F12 ` at the start of its title
    /// in front of the icon (tab_keys in the default config), as a small
    /// key cap: a rounded chip in the tab bar's font a size smaller, all of
    /// them as wide as F12, so that a tab doesn't change width when its key
    /// goes from F9 to F10. Returns which child of `tab` the rest of the
    /// title, its icon, starts at.
    fn make_key_cap(
        &self,
        context: &LayoutContext,
        tab: &mut Element,
        key_font: &Rc<LoadedFont>,
        metrics: &RenderMetrics,
    ) -> anyhow::Result<usize> {
        let ElementContent::Children(kids) = &mut tab.content else {
            return Ok(0);
        };
        let Some(first) = kids.first() else {
            return Ok(0);
        };
        let ElementContent::Text(text) = &first.content else {
            return Ok(0);
        };
        let Some((key, rest)) = split_tab_key(text) else {
            return Ok(0);
        };
        let (key, rest) = (key.to_string(), rest.to_string());

        // The chip is the key's color, faint, over whatever the tab is
        let color = match (&first.colors.text, &tab.colors.text) {
            (InheritableColor::Color(c), _) | (_, InheritableColor::Color(c)) => Some(*c),
            _ => None,
        };

        let mut cap = first.clone();
        cap.font = Rc::clone(key_font);
        cap.ellipsis = false;
        cap.margin = BoxDimension::default();
        cap.padding = BoxDimension::default();
        cap.border = BoxDimension::default();
        cap.min_width = None;
        cap.max_width = None;
        // A line as tall as the smaller font's, rather than the title's
        let title_cell = metrics.cell_size.height as f64;
        let key_cell = key_font.metrics().cell_height.get();
        cap.line_height = Some((key_cell / title_cell).min(1.));

        let mut probe = cap.clone();
        probe.content = ElementContent::Text("F12".to_string());
        let widest = self.compute_element(context, &probe)?.content_rect.width();
        probe.content = ElementContent::Text(key.clone());
        let computed = self.compute_element(context, &probe)?;
        let natural = computed.content_rect.width();
        let line = computed.content_rect.height();

        // The digits sit on the baseline of the line, not in the middle of
        // it: padding on one side puts their ink in the middle of the chip
        let (ink_top, ink_bottom) = ink_extent(&computed).unwrap_or((0., line));
        let off_center = line - (ink_top + ink_bottom);
        let pad_x = (KEY_CAP_PADDING_X * key_cell as f32).round();
        let pad_y = (KEY_CAP_PADDING_Y * key_cell as f32).round();
        let left = ((widest - natural).max(0.) / 2.).floor();
        cap.content = ElementContent::Text(key);
        cap.vertical_align = VerticalAlign::Middle;
        cap.padding = BoxDimension {
            left: Dimension::Pixels(pad_x + left),
            right: Dimension::Pixels(pad_x),
            top: Dimension::Pixels(pad_y + off_center.max(0.).round()),
            bottom: Dimension::Pixels(pad_y + (-off_center).max(0.).round()),
        };
        cap.min_width = Some(Dimension::Pixels(widest - left));
        cap.margin = BoxDimension {
            left: Dimension::Pixels(0.),
            right: Dimension::Points(KEY_CAP_GAP_PT),
            top: Dimension::Pixels(0.),
            bottom: Dimension::Pixels(0.),
        };
        if let Some(color) = color {
            let bg = color.mul_alpha(KEY_CAP_ALPHA);
            cap.colors.bg = bg.into();
            cap.colors.border = BorderColor::new(bg);
            cap.border_corners = Some(rounded_corners(Dimension::Points(KEY_CAP_RADIUS_PT)));
        }

        if rest.is_empty() {
            kids[0] = cap;
        } else {
            kids[0].content = ElementContent::Text(rest);
            kids.insert(0, cap);
        }
        Ok(1)
    }

    /// Puts the first grapheme of the title of `tab` from its child `at`
    /// on, its icon, in a slot `width` pixels wide, centered
    /// (tab_icon_width). Icons come from whichever font has them and aren't
    /// equally wide, so a tab would change width with its icon, and with
    /// every frame of a spinner. A wider icon takes its own width. A title
    /// that starts with an ASCII character has no icon. `at` is past the
    /// key cap, if the tab has one.
    fn fix_icon_width(
        &self,
        context: &LayoutContext,
        tab: &mut Element,
        at: usize,
        width: f32,
    ) -> anyhow::Result<()> {
        let ElementContent::Children(kids) = &mut tab.content else {
            return Ok(());
        };
        let Some(first) = kids.get_mut(at) else {
            return Ok(());
        };
        let ElementContent::Text(text) = &first.content else {
            return Ok(());
        };
        let Some(icon) = Graphemes::new(text).next() else {
            return Ok(());
        };
        if icon.is_ascii() {
            return Ok(());
        }
        let rest = text[icon.len()..].to_string();

        let mut slot = first.clone();
        slot.content = ElementContent::Text(icon.to_string());
        let natural = self.compute_element(context, &slot)?.content_rect.width();
        // Whole pixels on the left, and the rest of the slot as the minimum
        // width of the text: the slot then adds up to `width` exactly. With
        // the glyph's own fractional advance in the sum, the tab's edges,
        // rounded to pixels when drawn, still moved by one with some glyphs.
        let left = ((width - natural).max(0.) / 2.).floor();
        slot.padding.left = Dimension::Pixels(left);
        slot.min_width = Some(Dimension::Pixels(width - left));

        if rest.is_empty() {
            *first = slot;
        } else {
            first.content = ElementContent::Text(rest);
            kids.insert(at, slot);
        }
        Ok(())
    }

    /// Grows the vertical padding of a window button so that it is
    /// `height` tall, with its icon in the middle on a whole pixel
    fn fill_bar_height(
        &self,
        context: &LayoutContext,
        button: &mut Element,
        height: f32,
    ) -> anyhow::Result<()> {
        // They have no border or margin: the icon and its padding
        let icon = self
            .compute_element(context, button)?
            .content_rect
            .height();
        let top = ((height - icon) / 2.).floor().max(0.);
        button.padding.top = Dimension::Pixels(top);
        button.padding.bottom = Dimension::Pixels((height - icon - top).max(0.));
        Ok(())
    }

    pub fn paint_fancy_tab_bar(&self) -> anyhow::Result<Vec<UIItem>> {
        let computed = self.fancy_tab_bar.as_ref().ok_or_else(|| {
            anyhow::anyhow!("paint_fancy_tab_bar called but fancy_tab_bar is None")
        })?;
        // Hit testing keeps using the real positions, computed
        // before the floating tab is shifted away from its slot
        let ui_items = computed.ui_items();

        let gl_state = self.render_state.as_ref().unwrap();
        let mut tab_bar = match self.floating_tab_bar(computed) {
            Some(floating) => Cow::Owned(floating),
            None => Cow::Borrowed(computed),
        };
        if self.config.show_close_tab_button_in_tabs {
            // A pixel, or two on a screen at 200%
            let outline = (self.dimensions.dpi as f32 / 96.).floor().max(1.);
            show_close_buttons(
                tab_bar.to_mut(),
                self.hover_position(),
                self.pressed_close_button(),
                outline,
            );
        }
        let mut active = find_active_tab(&tab_bar).map(|tab| tab.border_rect);
        if self.has_cards() {
            active = self.paint_tab_highlights(tab_bar.to_mut())?;
        }
        self.render_element(&tab_bar, gl_state, None)?;
        if let (Some(rect), Some(tab)) = (active, find_active_tab(&tab_bar)) {
            self.paint_active_tab_line(&rect, tab.zindex)?;
        }

        Ok(ui_items)
    }

    /// Paints the cards of the active tab and of the one under the mouse,
    /// which slide from tab to tab (ui_motion), instead of those that the
    /// tabs would paint; before the tabs, so that it is under all of their
    /// titles. Returns where the active one is.
    fn paint_tab_highlights(&self, tab_bar: &mut ComputedElement) -> anyhow::Result<Option<RectF>> {
        let now = Instant::now();
        let dragged = self
            .tab_drag
            .as_ref()
            .map_or(false, |drag| drag.floating_tab_x().is_some());
        let moves = self.ui_moves() && !dragged;
        let hovered = self.hovered_inactive_tab();
        let mut active_card = None;
        let mut hovered_card = None;
        take_tab_cards(tab_bar, &mut |tab_idx, active, card| {
            if active {
                active_card = Some(card);
            } else if Some(tab_idx) == hovered {
                hovered_card = Some((tab_idx, card));
            }
        });
        let active_id = mux::Mux::get()
            .get_active_tab_for_window(self.mux_window_id)
            .map_or(0, |tab| highlight_id(tab.tab_id()));

        let (active_at, hovered_at, moving) = {
            let motion = &mut *self.motion.borrow_mut();
            let place = |rect: &RectF| (rect.min_x(), rect.width());
            motion.active_tab.put_on(
                active_card.as_ref().map(|card| {
                    let (x, width) = place(&card.rect);
                    (active_id, x, width)
                }),
                now,
                moves,
            );
            motion.hovered_tab.put_on(
                hovered_card.as_ref().map(|(idx, card)| {
                    let (x, width) = place(&card.rect);
                    (*idx, x, width)
                }),
                now,
                moves,
            );
            let stretch = STRETCH * self.dimensions.dpi as f32 / 96.;
            (
                motion.active_tab.at(now, stretch),
                motion.hovered_tab.at(now, stretch),
                motion.active_tab.is_moving(now) || motion.hovered_tab.is_moving(now),
            )
        };
        if moving {
            self.keep_moving();
        }

        let gl_state = self.render_state.as_ref().unwrap();
        // All cards are as tall as each other
        let Some(TabCard { rect, radius, color, zindex }) = active_card else {
            return Ok(None);
        };
        let span = |from: f32, to: f32| {
            euclid::rect(from, rect.min_y(), to - from, rect.height())
        };
        if let Some((from, to, seen)) = hovered_at {
            let color = match &hovered_card {
                Some((_, card)) => card.color,
                // On its way out
                None => self
                    .config
                    .colors
                    .as_ref()
                    .and_then(|c| c.tab_bar.as_ref())
                    .map(|c| c.inactive_tab_hover().bg_color.to_linear())
                    .unwrap_or(LinearRgba::TRANSPARENT),
            };
            let color = self.highlight_color(color, false).mul_alpha(seen);
            // Below the active one, also while that is dragged over it
            let layer = gl_state.layer_for_zindex(zindex.min(TAB_ZINDEX))?;
            let mut layers = layer.quad_allocator();
            self.paint_highlight(&mut layers, span(from, to), radius, color, 0.)?;
        }
        let Some((from, to, seen)) = active_at else {
            return Ok(None);
        };
        // Over its neighbors their titles would show through
        let color = if dragged { color } else { self.highlight_color(color, true) };
        let layer = gl_state.layer_for_zindex(zindex)?;
        let mut layers = layer.quad_allocator();
        self.paint_highlight(&mut layers, span(from, to), radius, color.mul_alpha(seen), 1.)?;
        Ok(Some(span(from, to)))
    }

    /// A thin line under the active tab, as wide as the tab, so that it shows
    /// which tab the terminal below belongs to, while the tab keeps its own
    /// shape. It is in the middle of what is free between the tab and the
    /// terminal's card (261226; before that it was on the edge of the card).
    /// Without a card it is on the first row below the tab bar (above it,
    /// with the tab bar at the bottom), a pixel thick. It follows
    /// the tab while it is dragged. Its color is active_tab_line_color, or
    /// the accent color of the theme (261219).
    fn paint_active_tab_line(&self, tab: &RectF, zindex: i8) -> anyhow::Result<()> {
        let gl_state = self.render_state.as_ref().unwrap();
        let layer = gl_state.layer_for_zindex(zindex)?;
        let mut layers = layer.quad_allocator();
        let at_bottom = self.config.tab_bar_at_bottom;
        let (min_x, max_x, top, thick) =
            if super::card::card_gap(&self.config, self.dimensions.dpi) == 0 {
                // No card: content_area() is then all of the window below
                // the tab bar, even with the tab bar at the bottom, and the
                // sidebar is drawn over it. Work out the row and the
                // terminal's width here
                let border = self.get_os_border();
                let tab_bar = self.tab_bar_pixel_height().unwrap_or(0.);
                let width = self.dimensions.pixel_width as f32;
                let height = self.dimensions.pixel_height as f32;
                let sidebar = self
                    .file_sidebar_reserved_width(self.dimensions.dpi, self.dimensions.pixel_width)
                    as f32;
                let top = if at_bottom {
                    height - border.bottom.get() as f32 - tab_bar - 1.
                } else {
                    border.top.get() as f32 + tab_bar
                };
                (0., width - border.right.get() as f32 - sidebar, top, 1.)
            } else {
                let card = self.content_area();
                let (from, to) = if at_bottom {
                    (card.max_y(), tab.min_y())
                } else {
                    (tab.max_y(), card.min_y())
                };
                let (top, thick) = line_between(from, to, self.dimensions.dpi);
                (card.min_x(), card.max_x(), top, thick)
            };
        let left = tab.min_x().max(min_x).round();
        let right = tab.max_x().min(max_x).round();
        if right <= left {
            return Ok(());
        }
        let color = self.tab_line_color();
        self.filled_rectangle(
            &mut layers,
            2,
            euclid::rect(left, top, right - left, thick),
            color,
        )?;
        Ok(())
    }

    /// The color of the line under the active tab, and of the scroll bar
    pub fn tab_line_color(&self) -> LinearRgba {
        match self.config.active_tab_line_color {
            Some(color) => color.to_linear(),
            None => self.tab_accent_color(),
        }
    }

    /// The accent color of the theme, as the sidebar picks it: without one,
    /// the bright blue of the color scheme, which the tab bar was laid out
    /// with, or else the active tab's text
    fn tab_accent_color(&self) -> LinearRgba {
        if let Some(accent) = self
            .config
            .ui_colors
            .as_ref()
            .and_then(|ui| ui.accent)
            .or(self.config.file_sidebar_accent_color)
        {
            return accent.to_linear();
        }
        match &self.palette {
            Some(palette) => palette
                .resolve_fg(ColorAttribute::PaletteIndex(12))
                .to_linear(),
            None => self
                .config
                .colors
                .as_ref()
                .and_then(|c| c.tab_bar.as_ref())
                .cloned()
                .unwrap_or_else(TabBarColors::default)
                .active_tab()
                .fg_color
                .to_linear(),
        }
    }

    /// The tab under the mouse, unless it is the active one, by where the
    /// tabs were the last time that the tab bar was laid out
    pub fn hovered_inactive_tab(&self) -> Option<usize> {
        let (x, y) = self.hover_position()?;
        self.fancy_tab_bar_tabs
            .iter()
            .find(|tab| !tab.active && tab.bounds.contains(euclid::point2(x, y)))
            .map(|tab| tab.tab_idx)
    }

    /// Where the mouse is, while it is free to hover over things; the same
    /// test that render_element applies to hover_colors.
    fn hover_position(&self) -> Option<(f32, f32)> {
        if !matches!(self.current_mouse_capture, None | Some(MouseCapture::UI)) {
            return None;
        }
        let event = self.current_mouse_event.as_ref()?;
        Some((event.coords.x as f32, event.coords.y as f32))
    }

    /// While a tab is being dragged along the tab bar, returns a copy of the
    /// tab bar in which that tab follows the mouse, drawn above its neighbors.
    fn floating_tab_bar(&self, computed: &ComputedElement) -> Option<ComputedElement> {
        let target_x = self.tab_drag.as_ref()?.floating_tab_x()?;
        let mut floating = computed.clone();
        float_active_tab(&mut floating, target_x).then_some(floating)
    }
}

/// `F1 ` to `F12 ` at the start of a title, followed by an icon: the key
/// and the rest of the title. A title of its own that starts with F1 and a
/// word is left alone.
fn split_tab_key(text: &str) -> Option<(&str, &str)> {
    let end = text.find(' ')?;
    let key = &text[..end];
    let digits = key.strip_prefix('F')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if !(1..=12).contains(&digits.parse::<u32>().ok()?) {
        return None;
    }
    let rest = &text[end + 1..];
    // The icon may be in a color run of its own, after this one
    if rest.chars().next().map_or(false, |c| c.is_ascii()) {
        return None;
    }
    Some((key, rest))
}

/// Where the ink of laid out text is, from the top of its line
fn ink_extent(computed: &ComputedElement) -> Option<(f32, f32)> {
    let ComputedElementContent::Text(cells) = &computed.content else {
        return None;
    };
    let mut extent: Option<(f32, f32)> = None;
    for cell in cells {
        let ElementCell::Glyph(glyph) = cell else {
            continue;
        };
        let Some(texture) = glyph.texture.as_ref() else {
            continue;
        };
        let top = computed.baseline - (glyph.y_offset + glyph.bearing_y).get() as f32;
        let bottom = top + texture.coords.size.height as f32 * glyph.scale as f32;
        extent = Some(match extent {
            Some((t, b)) => (t.min(top), b.max(bottom)),
            None => (top, bottom),
        });
    }
    extent
}

fn float_active_tab(computed: &mut ComputedElement, target_x: f32) -> bool {
    if matches!(
        computed.item_type,
        Some(UIItemType::TabBar(TabBarItem::Tab { active: true, .. }))
    ) {
        let delta_x = target_x - computed.bounds.min_x();
        computed.translate(euclid::Vector2D::new(delta_x, 0.0));
        raise_to_top(computed);
        return true;
    }

    if let ComputedElementContent::Children(kids) = &mut computed.content {
        return kids.iter_mut().any(|kid| float_active_tab(kid, target_x));
    }
    false
}

/// How much longer a highlight gets while it slides, in pixels at 96 dpi
const STRETCH: f32 = 26.;
/// The tabs' own: see build_fancy_tab_bar
const TAB_ZINDEX: i8 = 11;

/// The top of the line under the active tab and how thick it is, in the
/// middle of `from` to `to`: about a pixel at 96 dpi, and one more where that
/// takes to have as much free above it as below
fn line_between(from: f32, to: f32, dpi: usize) -> (f32, f32) {
    let (from, to) = (from.round(), to.round());
    let free = (to - from).max(1.);
    let mut thick = (dpi as f32 / 96.).round().max(1.);
    if (free - thick) % 2. != 0. {
        thick += 1.;
    }
    let thick = thick.min(free);
    (from + (free - thick) / 2., thick)
}

/// Leaves out the backgrounds that are of this color
///
/// On glass the buttons light up under the mouse as the tabs do, in `hover`;
/// that to close the window stays red.
fn see_through(computed: &mut ComputedElement, color: LinearRgba, hover: Option<LinearRgba>) {
    let lights_up = matches!(
        &computed.item_type,
        Some(UIItemType::TabBar(
            TabBarItem::NewTabButton | TabBarItem::SettingsButton | TabBarItem::SidebarButton
        ))
    ) || matches!(
        &computed.item_type,
        Some(UIItemType::TabBar(TabBarItem::WindowButton(button)))
            if *button != IntegratedTitleButton::Close
    );
    if let (true, Some(hover), Some(colors)) = (lights_up, hover, &mut computed.hover_colors) {
        colors.bg = hover.into();
        border_follows_bg(colors);
    }
    if matches!(computed.colors.bg, InheritableColor::Color(bg) if bg == color) {
        computed.colors.bg = LinearRgba::TRANSPARENT.into();
        border_follows_bg(&mut computed.colors);
    }
    if let ComputedElementContent::Children(kids) = &mut computed.content {
        kids.iter_mut().for_each(|kid| see_through(kid, color, hover));
    }
}

/// The card behind a tab, taken from it to be painted on its own
struct TabCard {
    rect: RectF,
    radius: f32,
    color: LinearRgba,
    zindex: i8,
}

/// Takes the cards of all tabs, those that they show under the mouse from
/// the inactive ones. `found` gets the number of the tab and whether it is
/// the active one.
fn take_tab_cards(computed: &mut ComputedElement, found: &mut impl FnMut(usize, bool, TabCard)) {
    if let Some(UIItemType::TabBar(TabBarItem::Tab { tab_idx, active })) = &computed.item_type {
        let (tab_idx, active) = (*tab_idx, *active);
        let colors = if active {
            Some(&mut computed.colors)
        } else {
            computed.hover_colors.as_mut()
        };
        let Some(colors) = colors else { return };
        if let InheritableColor::Color(color) = colors.bg {
            colors.bg = LinearRgba::TRANSPARENT.into();
            border_follows_bg(colors);
            let radius = computed
                .border_corners
                .as_ref()
                .map_or(0., |corners| corners.top_left.width);
            let card = TabCard {
                rect: computed.border_rect,
                radius,
                color,
                zindex: computed.zindex,
            };
            found(tab_idx, active, card);
        }
        return;
    }
    if let ComputedElementContent::Children(kids) = &mut computed.content {
        kids.iter_mut().for_each(|kid| take_tab_cards(kid, found));
    }
}

fn find_active_tab(computed: &ComputedElement) -> Option<&ComputedElement> {
    if matches!(
        computed.item_type,
        Some(UIItemType::TabBar(TabBarItem::Tab { active: true, .. }))
    ) {
        return Some(computed);
    }
    match &computed.content {
        ComputedElementContent::Children(kids) => kids.iter().find_map(find_active_tab),
        _ => None,
    }
}

/// The zindex of an element applies to that element alone, so its content has
/// to follow, or else it ends up hidden behind the element's own background.
fn raise_to_top(computed: &mut ComputedElement) {
    computed.zindex = i8::MAX;
    if let ComputedElementContent::Children(kids) = &mut computed.content {
        kids.iter_mut().for_each(raise_to_top);
    }
}

pub(crate) fn rounded_corners(radius: Dimension) -> Corners {
    let corner = |poly| SizedPoly {
        width: radius,
        height: radius,
        poly,
    };
    Corners {
        top_left: corner(TOP_LEFT_ROUNDED_CORNER),
        top_right: corner(TOP_RIGHT_ROUNDED_CORNER),
        bottom_left: corner(BOTTOM_LEFT_ROUNDED_CORNER),
        bottom_right: corner(BOTTOM_RIGHT_ROUNDED_CORNER),
    }
}

/// Corners are filled with the border color, so a border that differs from
/// the background shows up as blobs at the corners; the cards have none.
pub(crate) fn border_follows_bg(colors: &mut ElementColors) {
    if let InheritableColor::Color(bg) = colors.bg {
        colors.border = BorderColor::new(bg);
    }
}

fn round_card(elem: &mut Element) {
    elem.border_corners = Some(rounded_corners(Dimension::Points(5.)));
    border_follows_bg(&mut elem.colors);
    if let Some(hover) = elem.hover_colors.as_mut() {
        border_follows_bg(hover);
    }
}

// The key cap of a tab: its padding in fractions of the height of its font,
// the gap to the icon after it, its corners, and how strong its color is
const KEY_CAP_PADDING_X: f32 = 0.22;
const KEY_CAP_PADDING_Y: f32 = 0.04;
const KEY_CAP_GAP_PT: f32 = 2.;
const KEY_CAP_RADIUS_PT: f32 = 2.5;
const KEY_CAP_ALPHA: f32 = 0.16;

const CARD_PADDING_LEFT: f32 = 0.75;
const CARD_PADDING_RIGHT: f32 = 0.5;

// The buttons are squares sized in fractions of the cell height, with their
// glyph in the middle: the close button sits inside the card, and the new
// tab button is as tall as a card, so that it reads as an empty one.
const X_GLYPH: f32 = 0.4;
const X_PADDING: f32 = 0.22;
const PLUS_GLYPH: f32 = 0.46;
// The gear has more detail than the plus, so it is drawn a little larger
const GEAR_GLYPH: f32 = 0.6;
// The icon of the sidebar's button, a little larger than the window buttons'
const SIDEBAR_GLYPH_PT: f32 = 9.;
// 7.5pt of icon between 7.5pt of padding, for the Windows style buttons
const WINDOW_BUTTON_HEIGHT_PT: f32 = 22.5;
// The empty bar kept in front of the buttons on the right when the tabs fill
// it, to drag the window by: as wide as a native caption button, 46 DIPs
const DRAG_GAP_PT: f32 = 34.5;

/// The close button of a tab is red under the mouse (261222): a tint of it
/// over the card, outlined, and filled with it while the button is held
/// down. The same red in every theme: the reds of some dark ones are too
/// pale for the white cross.
const CLOSE_BUTTON_RED: SrgbaTuple =
    SrgbaTuple(0xd9 as f32 / 255., 0x36 as f32 / 255., 0x3e as f32 / 255., 1.);
const CLOSE_BUTTON_TINT: f64 = 0.3;

/// How tall the card of a tab is, its 1px borders included: `tab_height`
/// lines, or a pixel less if need be for the same parity as the bar. In the
/// middle of the bar it would land on half a pixel otherwise, and the first
/// or the last row of the glyphs could be lost to rounding (261226).
fn tab_card_height(metrics: &RenderMetrics, tab_height: f32, bar_height: f32) -> f32 {
    let line = metrics.cell_size.height as f32;
    let height = (tab_height * line).round().max(line) + 2.;
    if (bar_height - height) % 2. != 0. && height > line + 2. {
        height - 1.
    } else {
        height
    }
}

/// Browser style tabs: rounded cards floating in the middle of the tab bar,
/// separated by a gap instead of edge lines, rather than tabs that grow out
/// of the bottom edge of the bar.
fn card_tab(mut elem: Element, metrics: &RenderMetrics, height: f32) -> Element {
    let padding_y = height - 2. - metrics.cell_size.height as f32;
    let padding_top = (padding_y / 2.).floor();
    elem.vertical_align = VerticalAlign::Middle;
    elem.margin = BoxDimension {
        left: Dimension::Points(2.),
        right: Dimension::Points(2.),
        top: Dimension::Pixels(0.),
        bottom: Dimension::Pixels(0.),
    };
    elem.padding = BoxDimension {
        left: Dimension::Cells(CARD_PADDING_LEFT),
        right: Dimension::Cells(CARD_PADDING_RIGHT),
        top: Dimension::Pixels(padding_top),
        bottom: Dimension::Pixels(padding_y - padding_top),
    };
    round_card(&mut elem);
    elem
}

/// How wide the tabs may be so that all of them fit in `available`, if
/// they don't as they are: the narrow tabs keep their width and the wide
/// ones share what is left equally. `widths` include the margins.
fn tab_width_cap(widths: &[f32], available: f32) -> Option<f32> {
    if widths.iter().sum::<f32>() <= available {
        return None;
    }
    let mut widths = widths.to_vec();
    widths.sort_by(f32::total_cmp);
    let mut left = available;
    for (idx, &width) in widths.iter().enumerate() {
        let share = left / (widths.len() - idx) as f32;
        if width > share {
            return Some(share);
        }
        left -= width;
    }
    None
}

fn is_x_button(elem: &Element) -> bool {
    matches!(elem.item_type, Some(UIItemType::CloseTab(_)))
}

/// Makes a tab exactly `max_width` wide, its border box: wider than its
/// title for tab_min_width, or narrower to fit in the bar. The cut down
/// tabs then fill the bar; a title cut at a glyph would otherwise leave
/// the tab a little short of it. The close button floats at the end of the
/// tab. The active tab always shows it, and so does the `hovered` one, the
/// tab under the mouse: their title ends, with an ellipsis, short of the
/// button. Other tabs don't show it, so their title takes the whole tab.
fn set_tab_width(tab: &mut Element, max_width: f32, hovered: bool, metrics: &RenderMetrics) {
    let cell_width = metrics.cell_size.width as f32;
    let cell_height = metrics.cell_size.height as f32;
    let active = matches!(
        tab.item_type,
        Some(UIItemType::TabBar(TabBarItem::Tab { active: true, .. }))
    );
    let ElementContent::Children(kids) = &mut tab.content else {
        return;
    };
    // The card's padding and 1px borders, then the button (see make_x_button)
    // and its 0.5 cell of margin, plus a couple of pixels for rounding.
    let card = (CARD_PADDING_LEFT + CARD_PADDING_RIGHT) * cell_width + 2.;
    let button = if (active || hovered) && kids.iter().any(is_x_button) {
        (X_GLYPH + 2. * X_PADDING) * cell_height + 0.5 * cell_width + 2.
    } else {
        0.
    };
    // Room for an icon and an ellipsis at least; with more tabs than that
    // leaves room for, the tab bar overflows as it does upstream
    let max_width = max_width.max(card + button + 3. * cell_width);
    let max_title = max_width - card - button;
    for kid in kids.iter_mut().filter(|kid| !is_x_button(kid)) {
        kid.max_width = Some(Dimension::Pixels(max_title));
    }
    tab.max_width = Some(Dimension::Pixels(max_width));
    tab.min_width = Some(Dimension::Pixels(max_width - card));
}

/// Where a tab is in the laid out tab bar, see hovered_inactive_tab
pub struct TabBounds {
    tab_idx: usize,
    active: bool,
    bounds: window::RectF,
}

pub fn tab_bounds(computed: &ComputedElement) -> Vec<TabBounds> {
    fn walk(computed: &ComputedElement, found: &mut Vec<TabBounds>) {
        if let Some(UIItemType::TabBar(TabBarItem::Tab { tab_idx, active })) = computed.item_type {
            found.push(TabBounds {
                tab_idx,
                active,
                bounds: computed.bounds,
            });
        } else if let ComputedElementContent::Children(kids) = &computed.content {
            kids.iter().for_each(|kid| walk(kid, found));
        }
    }
    let mut found = vec![];
    walk(computed, &mut found);
    found
}

fn is_close_button(computed: &ComputedElement) -> bool {
    matches!(computed.item_type, Some(UIItemType::CloseTab(_)))
}

/// Like Chrome, only the active tab and the tab under the mouse show their
/// close button, which clicks still reach: the mouse is over its tab then.
/// An inactive tab keeps the room for the button, so that nothing moves
/// when it shows up, unless the tab was cut down: then its title has that
/// room. Under the mouse, the tab bar is laid out again for its title to
/// end with an ellipsis short of the button (see set_tab_width); until
/// then, for a frame, the title is clipped there, at a glyph.
/// `pressed` is the tab whose close button the mouse holds down.
fn show_close_buttons(
    computed: &mut ComputedElement,
    mouse: Option<(f32, f32)>,
    pressed: Option<usize>,
    outline: f32,
) {
    let Some(UIItemType::TabBar(TabBarItem::Tab { active, .. })) = computed.item_type else {
        if let ComputedElementContent::Children(kids) = &mut computed.content {
            kids.iter_mut()
                .for_each(|kid| show_close_buttons(kid, mouse, pressed, outline));
        }
        return;
    };
    let bounds = computed.bounds;
    let hovered = mouse.map_or(false, |(x, y)| {
        x >= bounds.min_x() && x <= bounds.max_x() && y >= bounds.min_y() && y <= bounds.max_y()
    });
    let ComputedElementContent::Children(kids) = &mut computed.content else {
        return;
    };
    if active || hovered {
        if let Some(button) = kids.iter().find(|kid| is_close_button(kid)) {
            let max_x = button.bounds.min_x();
            kids.iter_mut()
                .filter(|kid| !is_close_button(kid))
                .for_each(|kid| clip_text(kid, max_x));
        }
        let hovered = kids.iter().position(|kid| {
            is_close_button(kid)
                && mouse.map_or(false, |(x, y)| {
                    let b = kid.bounds;
                    x >= b.min_x() && x <= b.max_x() && y >= b.min_y() && y <= b.max_y()
                })
        });
        if let Some(idx) = hovered {
            let button = kids.remove(idx);
            let held = match button.item_type {
                Some(UIItemType::CloseTab(tab_idx)) => pressed == Some(tab_idx),
                _ => false,
            };
            let (back, front) = hovered_close_button(button, held, outline);
            kids.insert(idx, front);
            kids.insert(idx, back);
        }
    } else {
        kids.retain(|kid| !is_close_button(kid));
    }
}

/// The close button under the mouse, as a red rounded square and the button
/// itself `outline` pixels inside of it. The corners of an element are
/// filled with its border color, so its own border can't be the outline.
fn hovered_close_button(
    mut button: ComputedElement,
    held: bool,
    outline: f32,
) -> (ComputedElement, ComputedElement) {
    let red = CLOSE_BUTTON_RED.to_linear();
    let mut back = button.clone();
    back.item_type = None;
    back.hover_colors = None;
    back.content = ComputedElementContent::Children(vec![]);
    back.colors = ElementColors {
        border: BorderColor::new(red),
        bg: red.into(),
        text: red.into(),
    };

    if let Some(hover) = button.hover_colors.take() {
        button.colors = hover;
    }
    if held {
        button.colors = ElementColors {
            text: LinearRgba(1., 1., 1., 1.).into(),
            ..back.colors.clone()
        };
    }
    button.border_rect = button.border_rect.inflate(-outline, -outline);
    button.padding = button.padding.inflate(-outline, -outline);
    if let Some(corners) = button.border_corners.as_mut() {
        for corner in [
            &mut corners.top_left,
            &mut corners.top_right,
            &mut corners.bottom_left,
            &mut corners.bottom_right,
        ] {
            corner.width = (corner.width - outline).max(0.);
            corner.height = (corner.height - outline).max(0.);
        }
    }
    (back, button)
}

/// Text is drawn glyph by glyph up to the end of its content rect
fn clip_text(computed: &mut ComputedElement, max_x: f32) {
    let rect = &mut computed.content_rect;
    if rect.max_x() > max_x {
        rect.size.width = (max_x - rect.min_x()).max(0.);
    }
    if let ComputedElementContent::Children(kids) = &mut computed.content {
        kids.iter_mut().for_each(|kid| clip_text(kid, max_x));
    }
}

fn card_new_tab_button(mut elem: Element, metrics: &RenderMetrics, height: f32) -> Element {
    let glyph = (PLUS_GLYPH * metrics.cell_size.height as f32).floor();
    if let ElementContent::Poly { poly, .. } = &mut elem.content {
        poly.width = Dimension::Pixels(glyph);
        poly.height = Dimension::Pixels(glyph);
    }
    // As tall as the tabs, with the plus on a whole pixel
    let inner = height - 2.; // 1px border on either side
    let before = ((inner - glyph) / 2.).floor().max(0.);
    let after = (inner - glyph - before).max(0.);
    elem.margin = BoxDimension {
        left: Dimension::Points(3.),
        right: Dimension::Pixels(0.),
        top: Dimension::Pixels(0.),
        bottom: Dimension::Pixels(0.),
    };
    elem.padding = BoxDimension {
        left: Dimension::Pixels(before),
        right: Dimension::Pixels(after),
        top: Dimension::Pixels(before),
        bottom: Dimension::Pixels(after),
    };
    round_card(&mut elem);
    elem
}

/// The settings button is a rounded square 22.5pt high, as the window
/// buttons were before they took the height of the bar (window_buttons.rs),
/// centered in the bar like them. It is a pixel shorter if need be, for the
/// same parity as the bar, or it would land on half a pixel and blur. The
/// gear gets the parity that leaves whole pixels of padding around it,
/// border included.
fn card_settings_button(
    mut elem: Element,
    metrics: &RenderMetrics,
    dpi: f32,
    bar_height: f32,
) -> Element {
    let cell_height = metrics.cell_size.height as f32;
    let mut height = (WINDOW_BUTTON_HEIGHT_PT * dpi / 72.).round();
    if (bar_height - height) % 2. != 0. {
        height -= 1.;
    }
    let inner = height - 2.; // 1px border on either side
    let lines = matches!(elem.item_type, Some(UIItemType::TabBar(TabBarItem::SidebarButton)));
    let glyph = if lines {
        // Drawn in lines on a grid: any other size would blur them
        (SIDEBAR_GLYPH_PT * dpi / 72.).round()
    } else {
        let glyph = (GEAR_GLYPH * cell_height).round();
        glyph + (inner - glyph).abs() % 2.
    };
    if let ElementContent::Poly { poly, .. } = &mut elem.content {
        poly.width = Dimension::Pixels(glyph);
        poly.height = Dimension::Pixels(glyph);
    }
    let before = ((inner - glyph) / 2.).floor().max(0.);
    let after = (inner - glyph - before).max(0.);
    elem.margin = BoxDimension {
        left: Dimension::Points(3.),
        right: Dimension::Points(6.),
        top: Dimension::Pixels(0.),
        bottom: Dimension::Pixels(0.),
    };
    elem.padding = BoxDimension {
        left: Dimension::Pixels(before),
        right: Dimension::Pixels(after),
        top: Dimension::Pixels(before),
        bottom: Dimension::Pixels(after),
    };
    round_card(&mut elem);
    elem
}

fn make_x_button(
    font: &Rc<LoadedFont>,
    metrics: &RenderMetrics,
    colors: &TabBarColors,
    tab_idx: usize,
    active: bool,
) -> Element {
    let cell_height = metrics.cell_size.height as f32;
    // Hovering the button of an inactive tab hovers its card as well.
    let card = if active {
        colors.active_tab()
    } else {
        colors.inactive_tab_hover()
    };
    let text = colors.active_tab().fg_color;
    // Opaque: the outline is a red square behind it (hovered_close_button)
    let mut bg = (*card.bg_color).interpolate(CLOSE_BUTTON_RED, CLOSE_BUTTON_TINT);
    bg.3 = 1.;
    let bg = bg.to_linear();
    Element::new(
        &font,
        ElementContent::Poly {
            line_width: metrics.underline_height.max(2),
            poly: SizedPoly {
                poly: X_BUTTON,
                width: Dimension::Pixels(X_GLYPH * cell_height),
                height: Dimension::Pixels(X_GLYPH * cell_height),
            },
        },
    )
    // Ensure that we draw our background over the
    // top of the rest of the tab contents
    .zindex(1)
    .border_corners(Some(rounded_corners(Dimension::Points(3.))))
    .vertical_align(VerticalAlign::Middle)
    .float(Float::Right)
    .item_type(UIItemType::CloseTab(tab_idx))
    // The card takes its text color from the first cell of the title, so a
    // colored status icon at the start of it would color the button too
    .colors(ElementColors {
        text: card.fg_color.to_linear().into(),
        ..Default::default()
    })
    .hover_colors(Some(ElementColors {
        border: BorderColor::new(bg),
        bg: bg.into(),
        text: text.to_linear().into(),
    }))
    .padding(BoxDimension::new(Dimension::Pixels(
        X_PADDING * cell_height,
    )))
    .margin(BoxDimension {
        left: Dimension::Cells(0.5),
        right: Dimension::Cells(0.),
        top: Dimension::Cells(0.),
        bottom: Dimension::Cells(0.),
    })
}
