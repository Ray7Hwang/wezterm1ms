//! The sidebar, on the right of the window below the tab bar: a strip of
//! view buttons along the edge, like the activity bar of an editor, and
//! next to it a panel with the chosen view: the files, a small chat with
//! an AI, the commands kept to fill into the terminal, the hosts to log
//! in to with ssh; more go into SidebarView. The settings are a view too,
//! with their button at the bottom of the strip.
//!
//! Only clicks show and hide things, nothing goes away by itself: the
//! button in the tab bar shows and hides the whole sidebar, with the panel
//! out; a view's button shows that view, or puts the panel in when it is
//! the one shown, leaving the strip. The panel takes its room from the
//! terminal.
//!
//! README.md in this directory tells how it is put together: drawing,
//! layout, events, threads, icons, and how to add a view.

use crate::termwindow::box_model::*;
use crate::termwindow::render::fancy_tab_bar::{border_follows_bg, rounded_corners};
use crate::termwindow::{UIItem, UIItemType};
use crate::utilsprites::RenderMetrics;
use config::keyassignment::ClipboardCopyDestination;
use config::{ConfigHandle, Dimension, RgbaColor, TabBarColors};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Instant;
use wezterm_font::LoadedFont;
use wezterm_term::color::ColorAttribute;
use window::color::LinearRgba;
use window::{CursorIcon, MouseEvent, MouseEventKind as WMEK, MousePress, RectF, WindowOps};

mod ai;
mod context;
mod field;
mod files;
mod form;
mod git;
mod hosts;
pub(crate) mod icons;
mod list;
mod settings;
mod snippets;
mod store;
pub(crate) mod tabmenu;

pub use ai::AiItem;
pub use files::FilesItem;
pub use list::ListItem;
pub use settings::SettingsItem;
use field::{FieldKey, TextField};
use icons::*;

/// Sizes in pixels at 96 dpi
const STRIP_WIDTH: f32 = 40.;
/// Beside cards (content_card_gap), where the buttons stand on the color
/// around them
const CARD_STRIP_WIDTH: f32 = 46.;
const VIEW_BUTTON: f32 = 30.;
const MIN_PANEL_WIDTH: f32 = 160.;
const MAX_PANEL_WIDTH: f32 = 900.;
const RESIZER_WIDTH: f32 = 6.;
/// At most this share of the window goes to the sidebar
const MAX_SHARE: f32 = 0.6;
const SIDEBAR_ZINDEX: i8 = 2;
/// How much longer the highlight of a button gets while it slides
const STRETCH: f32 = 14.;

/// The views of the panel, in the order of their buttons in the strip
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidebarView {
    Files,
    Ai,
    Snippets,
    Hosts,
    /// Its button is at the bottom of the strip
    Settings,
}

impl SidebarView {
    const ALL: &'static [SidebarView] = &[
        SidebarView::Files,
        SidebarView::Ai,
        SidebarView::Snippets,
        SidebarView::Hosts,
    ];

    fn icon(self) -> &'static [crate::customglyph::Poly] {
        match self {
            Self::Files => FILES_VIEW,
            Self::Ai => AI_VIEW,
            Self::Snippets => SNIPPETS_VIEW,
            Self::Hosts => HOSTS_VIEW,
            Self::Settings => SETTINGS,
        }
    }

    /// For the show_sidebar method of the Lua window object
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "files" => Some(Self::Files),
            "ai" => Some(Self::Ai),
            "snippets" | "commands" => Some(Self::Snippets),
            "hosts" => Some(Self::Hosts),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

/// Which text field of the shown view has the keyboard, but for the AI
/// view's input box, which keeps its own
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Focus {
    Search,
    /// A field of the form, by its number
    Form(usize),
    /// An input row of the settings, by its number
    Setting(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidebarItem {
    Strip,
    View(SidebarView),
    Panel,
    Resizer,
    Files(FilesItem),
    Ai(AiItem),
    Snippets(ListItem),
    Hosts(ListItem),
    Settings(SettingsItem),
}

/// Where things go, in pixels
pub struct SidebarGeometry {
    pub strip: RectF,
    pub panel: Option<RectF>,
    pub scale: f32,
}

pub struct Sidebar {
    visible: bool,
    /// Whether the panel is out beside the strip
    expanded: bool,
    view: SidebarView,
    /// The width of the panel at 96 dpi
    width: f32,
    /// Dragging the left edge of the panel: where it started, and the
    /// width then
    resizing: Option<(isize, f32)>,
    files: files::FilesView,
    ai: ai::AiView,
    snippets: snippets::SnippetsView,
    hosts: hosts::HostsView,
    settings: settings::SettingsView,
    focus: Option<Focus>,
    /// Where the caret of the field with the keyboard is, for the input
    /// method's windows
    caret: Option<RectF>,
    /// The Escape that gave the keyboard back: its key up is eaten too
    eat_key_up: bool,
    /// The pane the commands and hosts views work on
    context: context::PaneContext,
    /// What the sidebar was laid out for, and the result
    cache: Option<(u64, Vec<ComputedElement>)>,
    /// How many of those elements are the strip; the others are the panel
    strip_elements: usize,
    /// Where the button of the view shown is, whose highlight slides there
    active_button: Option<RectF>,
    /// Where the panel was in the last paint
    painted_panel: Option<RectF>,
}

/// While the panel slides it goes under the strip: what covers it there, and
/// the strip on top of that
const COVER_ZINDEX: i8 = 7;
const STRIP_ZINDEX: i8 = 8;
/// The card of the panel on its way in, over the terminal
const LEAVING_ZINDEX: i8 = 1;

fn put_on_layer(element: &mut ComputedElement, zindex: i8) {
    element.zindex = zindex;
    if let ComputedElementContent::Children(kids) = &mut element.content {
        kids.iter_mut().for_each(|kid| put_on_layer(kid, zindex));
    }
}

impl Sidebar {
    /// Has the settings ask the Lua config again what to show
    pub fn reload_settings(&mut self) {
        self.settings.reload();
    }

    pub fn new(config: &ConfigHandle) -> Self {
        Self {
            visible: config.file_sidebar_visible,
            expanded: true,
            view: SidebarView::Files,
            width: clamp_width(config.file_sidebar_width),
            resizing: None,
            files: files::FilesView::new(),
            ai: ai::AiView::new(),
            snippets: Default::default(),
            hosts: Default::default(),
            settings: Default::default(),
            focus: None,
            caret: None,
            eat_key_up: false,
            context: Default::default(),
            cache: None,
            strip_elements: 0,
            active_button: None,
            painted_panel: None,
        }
    }
}

fn clamp_width(width: f32) -> f32 {
    width.clamp(MIN_PANEL_WIDTH, MAX_PANEL_WIDTH)
}

/// The font size the sidebar's measures were made for: the others scale
/// them up or down, more slowly than the text, so that the icons, rows and
/// strip keep in step with it
const DESIGN_FONT_SIZE: f64 = 9.5;

/// Pixels per pixel at 96 dpi for the sidebar: the dpi's, and the font
/// size's, a size smaller than the tab bar's unless file_sidebar_font_size
/// is set
fn ui_scale(config: &ConfigHandle, dpi: usize) -> f32 {
    let size = config.sidebar_font_size().unwrap_or(DESIGN_FONT_SIZE);
    let text = ((size / DESIGN_FONT_SIZE) as f32).sqrt().clamp(0.8, 1.6);
    dpi as f32 / 96. * text
}

fn strip_width(config: &ConfigHandle, scale: f32) -> f32 {
    if config.content_card_gap > 0. {
        (CARD_STRIP_WIDTH * scale).round()
    } else {
        (STRIP_WIDTH * scale).round()
    }
}

/// The width the sidebar takes from the terminal, in pixels
fn reserved_width(
    config: &ConfigHandle,
    sidebar: &Sidebar,
    scale: f32,
    strip: f32,
    window_width: usize,
) -> usize {
    if !config.file_sidebar || !sidebar.visible {
        return 0;
    }
    let panel = if sidebar.expanded {
        (sidebar.width * scale).round()
    } else {
        0.
    };
    let max = (window_width as f32 * MAX_SHARE).max(strip);
    (strip + panel).min(max) as usize
}

fn mix(a: LinearRgba, b: LinearRgba, t: f32) -> LinearRgba {
    LinearRgba(
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
        a.3 + (b.3 - a.3) * t,
    )
}

/// A light sidebar, with a light theme
fn is_light(c: LinearRgba) -> bool {
    0.2126 * c.0 + 0.7152 * c.1 + 0.0722 * c.2 > 0.3
}

/// The colors of the sidebar, from those of the tab bar and the palette,
/// so that it follows the theme
#[derive(Clone)]
pub(super) struct Colors {
    pub bg: LinearRgba,
    /// Lines, and the outlines of menus and swatches
    pub edge: LinearRgba,
    pub edge_strong: LinearRgba,
    pub text: LinearRgba,
    pub bright: LinearRgba,
    /// Icons and labels, which come second to the text
    pub icon: LinearRgba,
    /// Small print
    pub dim: LinearRgba,
    /// Under the mouse; boxes to type into, the AI's commands
    pub hover: LinearRgba,
    pub selected: LinearRgba,
    /// Menus
    pub popup: LinearRgba,
    /// Under selected text, unlike `selected`, which is also the background
    /// of the user's messages
    pub selection: LinearRgba,
    pub accent: LinearRgba,
    /// Text on the accent
    pub accent_text: LinearRgba,
    /// Errors, and what deletes or can do harm
    pub danger: LinearRgba,
    /// ANSI colors 0-15, for the icons of files
    pub ansi: Vec<LinearRgba>,
}

/// What the views build their part of the sidebar with
#[derive(Clone)]
pub(super) struct Kit {
    pub font: Rc<LoadedFont>,
    pub metrics: RenderMetrics,
    /// The font of small print and that of commands, see small() and code()
    pub small_font: Rc<LoadedFont>,
    pub code_font: Rc<LoadedFont>,
    pub colors: Colors,
    pub scale: f32,
    pub zindex: i8,
    pub line_width: isize,
}

/// The radius of what is inside a card: rows, buttons, boxes
pub(super) const RADIUS: f32 = 6.;

impl Kit {
    pub fn new(
        term: &crate::TermWindow,
        colors: Colors,
        scale: f32,
        zindex: i8,
    ) -> anyhow::Result<Self> {
        let font = term.fonts.sidebar_font()?;
        Ok(Self {
            metrics: RenderMetrics::with_font_metrics(&font.metrics()),
            font,
            small_font: term.fonts.sidebar_small_font()?,
            code_font: term.fonts.sidebar_code_font()?,
            colors,
            scale,
            zindex,
            line_width: (1.3 * scale).round().max(1.) as isize,
        })
    }

    fn with_font(&self, font: &Rc<LoadedFont>) -> Self {
        Self {
            font: Rc::clone(font),
            metrics: RenderMetrics::with_font_metrics(&font.metrics()),
            ..self.clone()
        }
    }

    /// For small print
    pub fn small(&self) -> Self {
        self.with_font(&self.small_font)
    }

    /// For commands, in the terminal's font
    pub fn code(&self) -> Self {
        self.with_font(&self.code_font)
    }

    /// For what is drawn on a hovered row: its buttons stand out from it
    pub fn on_hover(&self) -> Self {
        let mut kit = self.clone();
        kit.colors.hover = kit.colors.selected;
        kit
    }

    /// A line of text that ends with an ellipsis where `width` does,
    /// centered in a row from `y`, `height` tall
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &self,
        term: &crate::TermWindow,
        text: &str,
        color: LinearRgba,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> anyhow::Result<ComputedElement> {
        let mut element = Element::new(&self.font, ElementContent::Text(text.to_string()))
            // A pixel more: what was measured can come out a fraction short,
            // and the text would lose its end to the dots
            .max_width(Some(Dimension::Pixels(width.max(0.).ceil() + 1.)))
            .colors(ElementColors {
                border: BorderColor::default(),
                bg: LinearRgba::TRANSPARENT.into(),
                text: color.into(),
            });
        element.ellipsis = true;
        let cell = self.cell_height();
        self.layout(
            term,
            &element,
            euclid::rect(
                x,
                y + ((height - cell) / 2.).round(),
                width.max(0.) + self.px(4.),
                cell,
            ),
        )
    }

    pub fn layout(
        &self,
        term: &crate::TermWindow,
        element: &Element,
        rect: RectF,
    ) -> anyhow::Result<ComputedElement> {
        let context = LayoutContext {
            height: config::DimensionContext {
                dpi: term.dimensions.dpi as f32,
                pixel_max: term.dimensions.pixel_height as f32,
                pixel_cell: self.metrics.cell_size.height as f32,
            },
            width: config::DimensionContext {
                dpi: term.dimensions.dpi as f32,
                pixel_max: term.dimensions.pixel_width as f32,
                pixel_cell: self.metrics.cell_size.width as f32,
            },
            bounds: rect,
            metrics: &self.metrics,
            gl_state: term.render_state.as_ref().unwrap(),
            zindex: self.zindex,
        };
        term.compute_element(&context, element)
    }

    pub fn px(&self, px: f32) -> f32 {
        (px * self.scale).round()
    }

    /// Where to lay out a chip or button `w` wide (its label as measured,
    /// its padding and border). The box is drawn as wide as what it
    /// holds, but box_model drops the last glyph whose ink reaches the
    /// right edge, as 認 in PingFang does, which made 恢復預設 show as
    /// 恢復默; so the label gets a few pixels more room than that, which
    /// changes neither how wide the box is drawn nor where it is clicked.
    pub fn pill_rect(&self, x: f32, y: f32, w: f32, h: f32) -> RectF {
        euclid::rect(x, y, w + self.px(4.), h)
    }

    pub fn cell_height(&self) -> f32 {
        self.metrics.cell_size.height as f32
    }

    /// A plain colored box
    pub fn block(&self, rect: &RectF, bg: LinearRgba, edge: Option<LinearRgba>) -> Element {
        // The border is outside the width
        let border = if edge.is_some() { 1. } else { 0. };
        let mut element = Element::new(&self.font, ElementContent::Text(String::new()))
            .display(DisplayType::Block)
            .min_width(Some(Dimension::Pixels(rect.width() - border)))
            .min_height(Some(Dimension::Pixels(rect.height())))
            .colors(ElementColors {
                border: BorderColor {
                    left: edge.unwrap_or(LinearRgba::TRANSPARENT),
                    ..BorderColor::default()
                },
                bg: bg.into(),
                text: self.colors.text.into(),
            });
        if edge.is_some() {
            element = element.border(BoxDimension {
                left: Dimension::Pixels(1.),
                ..BoxDimension::default()
            });
        }
        element
    }

    /// An icon, `size` pixels square
    pub fn icon(
        &self,
        poly: &'static [crate::customglyph::Poly],
        size: f32,
        color: LinearRgba,
    ) -> Element {
        Element::new(
            &self.font,
            ElementContent::Poly {
                line_width: self.line_width,
                poly: SizedPoly {
                    poly,
                    width: Dimension::Pixels(size),
                    height: Dimension::Pixels(size),
                },
            },
        )
        .vertical_align(VerticalAlign::Middle)
        .colors(ElementColors {
            border: BorderColor::default(),
            bg: LinearRgba::TRANSPARENT.into(),
            text: color.into(),
        })
    }

    /// A square button, `size` pixels, with an icon in the middle and a
    /// rounded background under the mouse, or all the time when `active`
    pub fn button(
        &self,
        poly: &'static [crate::customglyph::Poly],
        size: f32,
        glyph: f32,
        color: LinearRgba,
        active: bool,
        item: SidebarItem,
    ) -> Element {
        let inner = size - 2.; // a border of 1 for the rounded corners
        let padding = ((inner - glyph) / 2.).floor().max(0.);
        let bg = if active {
            self.colors.hover
        } else {
            LinearRgba::TRANSPARENT
        };
        let mut colors = ElementColors {
            border: BorderColor::default(),
            bg: bg.into(),
            text: color.into(),
        };
        let mut hover = ElementColors {
            border: BorderColor::default(),
            bg: self.colors.hover.into(),
            text: if active { color } else { self.colors.bright }.into(),
        };
        border_follows_bg(&mut colors);
        border_follows_bg(&mut hover);
        let mut element = self
            .icon(poly, glyph, color)
            .padding(BoxDimension {
                left: Dimension::Pixels(padding),
                right: Dimension::Pixels(inner - glyph - padding),
                top: Dimension::Pixels(padding),
                bottom: Dimension::Pixels(inner - glyph - padding),
            })
            .border(BoxDimension::new(Dimension::Pixels(1.)))
            .colors(colors)
            .hover_colors(Some(hover))
            .item_type(UIItemType::Sidebar(item));
        element.border_corners = Some(rounded_corners(Dimension::Pixels(self.px(RADIUS))));
        element
    }
}

impl crate::TermWindow {
    pub fn file_sidebar_visible(&self) -> bool {
        self.config.file_sidebar && self.file_sidebar.visible
    }

    /// Whether the sidebar shows with its panel put in
    pub fn file_sidebar_is_strip_only(&self) -> bool {
        self.file_sidebar_visible() && !self.file_sidebar.expanded
    }

    /// The background of the panel
    pub fn file_sidebar_surface_color(&self) -> LinearRgba {
        self.config
            .ui_colors
            .as_ref()
            .and_then(|c| c.surface)
            .unwrap_or(self.config.resolved_palette.background.unwrap_or_else(|| {
                wezterm_term::color::ColorPalette::default().background.into()
            }))
            .to_linear()
    }

    pub fn file_sidebar_reserved_width(&self, dpi: usize, window_width: usize) -> usize {
        let scale = ui_scale(&self.config, dpi);
        let strip = self.file_sidebar_strip_width(scale);
        reserved_width(&self.config, &self.file_sidebar, scale, strip, window_width)
    }

    /// How wide the strip is: as the tab bar is high, if that was asked for,
    /// but not narrower than its buttons
    fn file_sidebar_strip_width(&self, scale: f32) -> f32 {
        let width = strip_width(&self.config, scale);
        if !self.strip_matches_tab_bar() {
            return width;
        }
        match self.tab_bar_pixel_height() {
            Ok(height) => height.max((VIEW_BUTTON * scale).round()),
            Err(_) => width,
        }
    }

    pub fn strip_matches_tab_bar(&self) -> bool {
        self.config.file_sidebar_strip_matches_tab_bar
            && self.config.content_card_gap > 0.
            && self.config.use_fancy_tab_bar
            && self.show_tab_bar
    }

    pub fn file_sidebar_geometry(&self) -> Option<SidebarGeometry> {
        if !self.file_sidebar_visible() {
            return None;
        }
        let scale = ui_scale(&self.config, self.dimensions.dpi);
        let border = self.get_os_border();
        let tab_bar_height = if self.show_tab_bar {
            self.tab_bar_pixel_height().unwrap_or(0.)
        } else {
            0.
        };
        let (top_bar, bottom_bar) = if self.config.tab_bar_at_bottom {
            (0., tab_bar_height)
        } else {
            (tab_bar_height, 0.)
        };
        let top = border.top.get() as f32 + top_bar;
        let bottom =
            self.dimensions.pixel_height as f32 - border.bottom.get() as f32 - bottom_bar;
        let right = self.dimensions.pixel_width as f32 - border.right.get() as f32;
        let height = (bottom - top).max(0.);
        let strip_width = self.file_sidebar_strip_width(scale);
        let strip = euclid::rect(right - strip_width, top, strip_width, height);

        let sidebar = &self.file_sidebar;
        let panel = if sidebar.expanded {
            let reserved =
                self.file_sidebar_reserved_width(self.dimensions.dpi, self.dimensions.pixel_width)
                    as f32;
            Some(reserved - strip_width)
        } else {
            None
        }
        .filter(|w| *w > 0.)
        .map(|w| {
            let insets = self.content_card_insets(self.dimensions.dpi);
            let y = top + insets.top as f32;
            let height = (bottom - insets.bottom as f32 - y).max(0.);
            euclid::rect(strip.min_x() - w, y, w, height)
        });

        Some(SidebarGeometry {
            strip,
            panel,
            scale,
        })
    }

    fn file_sidebar_colors(&mut self) -> Colors {
        let tab_colors = self
            .config
            .colors
            .as_ref()
            .and_then(|c| c.tab_bar.as_ref())
            .cloned()
            .unwrap_or_else(TabBarColors::default);
        let frame = &self.config.window_frame;
        let bg = if self.focused.is_some() {
            frame.active_titlebar_bg
        } else {
            frame.inactive_titlebar_bg
        }
        .to_linear();
        let text = tab_colors.inactive_tab().fg_color.to_linear();
        let bright = tab_colors.active_tab().fg_color.to_linear();
        let palette = self.palette();
        let ansi: Vec<LinearRgba> = (0..16u8)
            .map(|i| palette.resolve_fg(ColorAttribute::PaletteIndex(i)).to_linear())
            .collect();
        let ui = self.config.ui_colors.clone().unwrap_or_default();
        let cards = self.config.content_card_gap > 0.;
        let pick = |c: Option<RgbaColor>, default: LinearRgba| {
            c.map(|c| c.to_linear()).unwrap_or(default)
        };
        let accent = pick(
            ui.accent.or(self.config.file_sidebar_accent_color),
            ansi[12],
        );
        let bg = if cards { self.file_sidebar_surface_color() } else { pick(ui.surface, bg) };
        let text = pick(ui.text, text);
        let dim = pick(ui.text_tertiary, mix(bg, text, 0.6));
        let edge = pick(ui.line, mix(bg, text, 0.16));
        Colors {
            bg,
            edge,
            edge_strong: pick(ui.line_strong, mix(bg, text, 0.22)),
            text,
            bright: pick(ui.text, bright),
            icon: pick(ui.text_secondary, mix(bg, text, 0.75)),
            dim,
            hover: pick(ui.raised, mix(bg, text, 0.09)),
            selected: pick(ui.selected, mix(bg, accent, 0.2)),
            popup: pick(ui.popup, mix(bg, text, if is_light(bg) { 0. } else { 0.06 })),
            // Mostly grey: the text keeps its color on it, whatever the
            // accent, the bubbles of the user's messages too
            selection: mix(mix(bg, text, 0.28), accent, 0.15),
            accent,
            danger: pick(ui.danger, ansi[9]),
            accent_text: pick(
                ui.accent_text,
                if is_light(accent) { LinearRgba(0., 0., 0., 1.) } else { LinearRgba(1., 1., 1., 1.) },
            ),
            ansi,
        }
    }

    /// How far the panel is still from its place, to the right
    pub fn file_sidebar_panel_slid(&self) -> f32 {
        let Some(panel) = self.file_sidebar_geometry().and_then(|g| g.panel) else {
            return 0.;
        };
        let out = self
            .motion
            .borrow_mut()
            .panel_out(true, Instant::now(), self.ui_moves());
        (panel.width() * (1. - out)).max(0.).round()
    }

    /// Paints the panel on its way in, with what was on it. The terminal has
    /// its room already.
    fn paint_leaving_panel(&self, right: f32) -> anyhow::Result<bool> {
        let (panel, slid) = {
            let motion = &mut *self.motion.borrow_mut();
            let now = Instant::now();
            let out = motion.panel_out(false, now, self.ui_moves());
            match &motion.leaving_panel {
                Some((panel, _)) if motion.panel_is_moving(now) => {
                    let way = right - panel.min_x();
                    (*panel, (way * (1. - out)).round())
                }
                _ => {
                    motion.leaving_panel = None;
                    return Ok(false);
                }
            }
        };
        let by = euclid::vec2(slid, 0.);
        let gl_state = self.render_state.as_ref().unwrap();
        {
            let layer = gl_state.layer_for_zindex(LEAVING_ZINDEX)?;
            let mut layers = layer.quad_allocator();
            self.paint_card_over(&mut layers, panel.translate(by), self.content_card_radius())?;
        }
        let motion = self.motion.borrow();
        if let Some((_, elements)) = &motion.leaving_panel {
            for element in elements {
                let mut element = element.clone();
                element.translate(by);
                self.render_element(&element, gl_state, None)?;
            }
        }
        drop(motion);
        self.keep_moving();
        Ok(true)
    }

    /// The highlight of the button of the view shown, which slides from one
    /// to the next (ui_motion)
    fn paint_view_button_highlight(&self, geometry: &SidebarGeometry, zindex: i8) -> anyhow::Result<()> {
        let now = Instant::now();
        let shown = geometry.panel.and(self.file_sidebar.active_button);
        let (at, moving) = {
            let highlight = &mut self.motion.borrow_mut().view_button;
            let target = shown.map(|rect| {
                (self.file_sidebar.view as usize, rect.min_y(), rect.height())
            });
            highlight.put_on(target, now, self.ui_moves());
            let stretch = STRETCH * geometry.scale;
            (highlight.at(now, stretch), highlight.is_moving(now))
        };
        if moving {
            self.keep_moving();
        }
        let (Some((from, to, seen)), Some(button)) = (at, self.file_sidebar.active_button) else {
            return Ok(());
        };
        let color = self.highlight_color(self.file_sidebar_surface_color(), true);
        let gl_state = self.render_state.as_ref().unwrap();
        let layer = gl_state.layer_for_zindex(zindex)?;
        let mut layers = layer.quad_allocator();
        self.paint_highlight(
            &mut layers,
            euclid::rect(button.min_x(), from, button.width(), to - from),
            (RADIUS * geometry.scale).round(),
            color.mul_alpha(seen),
            seen,
        )
    }

    pub fn paint_file_sidebar(&mut self) -> anyhow::Result<()> {
        let geometry = match self.file_sidebar_geometry() {
            Some(g) => g,
            None => {
                self.file_sidebar.painted_panel = None;
                if self.has_cards() {
                    self.paint_leaving_panel(self.dimensions.pixel_width as f32)?;
                }
                return Ok(());
            }
        };

        if geometry.panel.is_some() {
            match self.file_sidebar.view {
                SidebarView::Files => self.files_view_refresh(),
                SidebarView::Ai => self.file_sidebar.context = self.sidebar_pane_context(),
                SidebarView::Snippets => {
                    self.file_sidebar.context = self.sidebar_pane_context();
                    self.snippets_view_refresh();
                }
                SidebarView::Hosts => {
                    self.file_sidebar.context = self.sidebar_pane_context();
                    self.hosts_view_refresh();
                }
                SidebarView::Settings => self.settings_view_refresh(),
            }
        }

        let key = self.file_sidebar_cache_key(&geometry);
        let elements = match self.file_sidebar.cache.take() {
            Some((cached_key, elements)) if cached_key == key => elements,
            _ => self.build_sidebar(&geometry)?,
        };

        let gl_state = self.render_state.as_ref().unwrap();
        let mut ui_items: Vec<UIItem> = vec![];
        // Clicks go where the panel will be
        for element in &elements {
            ui_items.extend(element.ui_items());
        }
        self.file_sidebar.painted_panel = geometry.panel;
        if geometry.panel.is_some() {
            self.motion.borrow_mut().leaving_panel = None;
        }
        let slid = self.file_sidebar_panel_slid();
        let leaving = geometry.panel.is_none()
            && self.has_cards()
            && self.paint_leaving_panel(geometry.strip.min_x())?;
        let (strip, panel) = elements.split_at(self.file_sidebar.strip_elements.min(elements.len()));
        if slid > 0. || leaving {
            self.keep_moving();
            {
                let layer = gl_state.layer_for_zindex(COVER_ZINDEX)?;
                let mut layers = layer.quad_allocator();
                self.paint_chrome(&mut layers, 0, geometry.strip)?;
            }
            self.paint_view_button_highlight(&geometry, STRIP_ZINDEX)?;
            for element in strip {
                let mut element = element.clone();
                put_on_layer(&mut element, STRIP_ZINDEX);
                self.render_element(&element, gl_state, None)?;
            }
            for element in panel {
                let mut element = element.clone();
                element.translate(euclid::vec2(slid, 0.));
                self.render_element(&element, gl_state, None)?;
            }
        } else {
            if self.has_cards() {
                self.paint_view_button_highlight(&geometry, SIDEBAR_ZINDEX)?;
            }
            for element in &elements {
                self.render_element(element, gl_state, None)?;
            }
        }
        self.ui_items.extend(ui_items);
        self.file_sidebar.cache = Some((key, elements));

        // The input method's windows go next to the caret of the input
        // box, rather than to the terminal's cursor
        if self.file_sidebar_has_keyboard() {
            let caret = if self.file_sidebar_ai_focused() {
                self.file_sidebar.ai.caret_rect
            } else {
                self.file_sidebar.caret
            };
            if let (Some(rect), Some(window)) = (caret, self.window.as_ref()) {
                window.set_text_cursor_position(euclid::rect(
                    rect.min_x() as isize,
                    rect.min_y() as isize,
                    self.render_metrics.cell_size.width,
                    rect.height().round() as isize,
                ));
            }
        }
        Ok(())
    }

    fn file_sidebar_cache_key(&self, geometry: &SidebarGeometry) -> u64 {
        let s = &self.file_sidebar;
        let mut hasher = DefaultHasher::new();
        for rect in std::iter::once(&geometry.strip).chain(geometry.panel.iter()) {
            for v in [rect.min_x(), rect.min_y(), rect.width(), rect.height()] {
                v.to_bits().hash(&mut hasher);
            }
        }
        self.dimensions.dpi.hash(&mut hasher);
        self.config.generation().hash(&mut hasher);
        self.focused.is_some().hash(&mut hasher);
        s.expanded.hash(&mut hasher);
        s.view.hash(&mut hasher);
        s.files.hash_state(&mut hasher);
        s.ai.hash_state(&mut hasher);
        s.focus.hash(&mut hasher);
        crate::update::available().hash(&mut hasher);
        match s.view {
            SidebarView::Snippets => {
                s.context.hash(&mut hasher);
                s.snippets.hash_state(&mut hasher);
            }
            SidebarView::Hosts => {
                s.context.hash(&mut hasher);
                s.hosts.hash_state(&mut hasher);
            }
            SidebarView::Settings => s.settings.hash_state(&mut hasher),
            SidebarView::Ai => s.context.hash(&mut hasher),
            SidebarView::Files => {}
        }
        hasher.finish()
    }

    fn build_sidebar(&mut self, geometry: &SidebarGeometry) -> anyhow::Result<Vec<ComputedElement>> {
        let colors = self.file_sidebar_colors();
        let kit = Kit::new(self, colors, geometry.scale, SIDEBAR_ZINDEX)?;
        let cards = self.config.content_card_gap > 0.;
        let mut out = vec![];

        // ---- The strip: the view buttons from the top, the settings at the
        // bottom
        let strip = geometry.strip;
        out.push(kit.layout(
            self,
            &if cards {
                // On the color around the cards, see paint_content_card
                kit.block(&strip, LinearRgba::TRANSPARENT, None)
            } else {
                kit.block(&strip, kit.colors.bg, Some(kit.colors.edge))
            }
            .item_type(UIItemType::Sidebar(SidebarItem::Strip)),
            strip,
        )?);
        let size = kit.px(VIEW_BUTTON);
        let glyph = kit.px(20.);
        let inset = ((strip.width() - size) / 2.).round();
        let mut y = strip.min_y() + kit.px(6.);
        let panel_shown = geometry.panel.is_some();
        // The button of the view shown is as light as the cards: see
        // paint_view_button_highlight
        let mut active_kit = kit.clone();
        if cards {
            active_kit.colors.hover = LinearRgba::TRANSPARENT;
        }
        let mut active_button = None;
        for &view in SidebarView::ALL {
            let active = view == self.file_sidebar.view;
            let (button_kit, color) = if active && panel_shown {
                active_button = Some(euclid::rect(strip.min_x() + inset, y, size, size));
                (&active_kit, kit.colors.accent)
            } else {
                (&kit, kit.colors.icon)
            };
            out.push(kit.layout(
                self,
                &button_kit.button(
                    view.icon(),
                    size,
                    glyph,
                    color,
                    active && panel_shown,
                    SidebarItem::View(view),
                ),
                euclid::rect(strip.min_x() + inset, y, size, size),
            )?);
            y += size + kit.px(6.);
        }
        let settings_y = strip.max_y() - kit.px(8.) - size;
        let settings_on = panel_shown && self.file_sidebar.view == SidebarView::Settings;
        if settings_on {
            active_button = Some(euclid::rect(strip.min_x() + inset, settings_y, size, size));
        }
        // Without a view the highlight goes out where it was
        if active_button.is_some() {
            self.file_sidebar.active_button = active_button;
        }
        out.push(kit.layout(
            self,
            &if settings_on { &active_kit } else { &kit }.button(
                SETTINGS,
                size,
                glyph,
                if settings_on {
                    kit.colors.accent
                } else {
                    kit.colors.icon
                },
                settings_on,
                SidebarItem::View(SidebarView::Settings),
            ),
            euclid::rect(strip.min_x() + inset, settings_y, size, size),
        )?);
        // A newer version is out (update.rs): a dot on the gear
        if crate::update::available() {
            let dot = kit.px(7.);
            out.push(kit.layout(
                self,
                &kit.icon(DOT, dot, kit.colors.accent),
                euclid::rect(
                    strip.min_x() + inset + size - dot - kit.px(3.),
                    settings_y + kit.px(3.),
                    dot,
                    dot,
                ),
            )?);
        }

        // ---- The panel
        self.file_sidebar.strip_elements = out.len();
        let panel = match geometry.panel {
            Some(panel) => panel,
            None => return Ok(out),
        };
        out.push(kit.layout(
            self,
            &if cards {
                kit.block(&panel, LinearRgba::TRANSPARENT, None)
            } else {
                kit.block(&panel, kit.colors.bg, Some(kit.colors.edge))
            }
            .item_type(UIItemType::Sidebar(SidebarItem::Panel)),
            panel,
        )?);
        // Inside the edge
        let content = if cards {
            euclid::rect(
                panel.min_x() + 1.,
                panel.min_y() + kit.px(4.),
                panel.width() - 2.,
                (panel.height() - kit.px(4.) - 1.).max(0.),
            )
        } else {
            euclid::rect(
                panel.min_x() + 1.,
                panel.min_y(),
                panel.width() - 1.,
                panel.height(),
            )
        };
        match self.file_sidebar.view {
            SidebarView::Files => out.extend(self.build_files_view(&kit, content)?),
            SidebarView::Ai => out.extend(self.build_ai_view(&kit, &kit.code(), content)?),
            SidebarView::Snippets => out.extend(self.build_snippets_view(&kit, content)?),
            SidebarView::Hosts => out.extend(self.build_hosts_view(&kit, content)?),
            SidebarView::Settings => out.extend(self.build_settings_view(&kit, content)?),
        }

        // The left edge, to drag the panel wider or narrower; last, so that
        // it wins over what is under it
        let resizer_width = kit.px(RESIZER_WIDTH);
        let gap = crate::termwindow::render::card::card_gap(&self.config, self.dimensions.dpi) as f32;
        let resizer = if gap > 0. {
            // The gap between the cards, with a line in the middle of it
            // under the mouse
            euclid::rect(panel.min_x() - gap, panel.min_y(), gap, panel.height())
        } else {
            euclid::rect(
                panel.min_x() - resizer_width / 2.,
                panel.min_y(),
                resizer_width,
                panel.height(),
            )
        };
        out.push(kit.layout(
            self,
            &kit.block(&resizer, LinearRgba::TRANSPARENT, None)
                .hover_colors(Some(ElementColors {
                    border: BorderColor::default(),
                    bg: kit.colors.accent.mul_alpha(if gap > 0. { 0.35 } else { 0.6 }).into(),
                    text: kit.colors.text.into(),
                }))
                .item_type(UIItemType::Sidebar(SidebarItem::Resizer)),
            resizer,
        )?);

        Ok(out)
    }

    /// Applies a change of what the sidebar takes from the terminal
    fn relayout_for_file_sidebar(&mut self) {
        // The panel that goes in takes along what is on it
        let sidebar = &mut self.file_sidebar;
        let elements = sidebar.cache.take();
        if self.config.ui_motion && !(sidebar.visible && sidebar.expanded) {
            if let (Some(panel), Some((_, mut elements))) = (sidebar.painted_panel.take(), elements) {
                let panel_elements = elements.split_off(sidebar.strip_elements.min(elements.len()));
                self.motion.borrow_mut().leaving_panel = Some((panel, panel_elements));
            }
        }
        self.invalidate_fancy_tab_bar();
        if let Some(window) = self.window.clone() {
            let dimensions = self.dimensions;
            self.apply_dimensions(&dimensions, None, &window);
            window.invalidate();
        }
    }

    /// For a click on a view's button: shows the view, or puts the panel
    /// in when it is the one shown
    fn toggle_file_sidebar_view(&mut self, view: SidebarView) {
        let sidebar = &mut self.file_sidebar;
        if sidebar.expanded && sidebar.view == view {
            sidebar.expanded = false;
        } else {
            sidebar.view = view;
            sidebar.expanded = true;
        }
        self.file_sidebar_view_shown();
        self.relayout_for_file_sidebar();
    }

    /// Gives the keyboard to what is for typing into in the view shown:
    /// the chat; the others leave it to the terminal until clicked
    fn file_sidebar_view_shown(&mut self) {
        self.settings_leave_field();
        let sidebar = &mut self.file_sidebar;
        sidebar.ai.focused = sidebar.expanded && sidebar.view == SidebarView::Ai;
        if !sidebar.ai.focused {
            sidebar.ai.set_composing(None);
        }
        sidebar.focus = None;
        sidebar.caret = None;
        if sidebar.view == SidebarView::Settings {
            // What the Lua config shows may have changed meanwhile
            sidebar.settings.reload();
        }
    }

    /// Shows the sidebar with a view, for the Lua window object's
    /// show_sidebar and the settings button of the tab bar; with toggle,
    /// puts the panel in when it shows that view already
    pub fn show_file_sidebar_view(&mut self, view: SidebarView, toggle: bool) {
        if !self.config.file_sidebar {
            return;
        }
        let sidebar = &mut self.file_sidebar;
        if toggle && sidebar.visible && sidebar.expanded && sidebar.view == view {
            sidebar.expanded = false;
        } else {
            sidebar.visible = true;
            sidebar.expanded = true;
            sidebar.view = view;
        }
        self.file_sidebar_view_shown();
        self.relayout_for_file_sidebar();
    }

    /// Lays the sidebar out again on the next paint: its elements hold
    /// places in the glyph atlas, which are wrong once the atlas has been
    /// made again, and shapes from the shape cache
    pub fn invalidate_file_sidebar(&mut self) {
        self.file_sidebar.cache = None;
    }

    /// Shows or hides the whole sidebar, for the button in the tab bar;
    /// it shows with the panel out, at the view it had
    pub fn toggle_file_sidebar_visible(&mut self) {
        self.settings_leave_field();
        let sidebar = &mut self.file_sidebar;
        sidebar.visible = !sidebar.visible;
        sidebar.expanded = true;
        sidebar.ai.focused = false;
        sidebar.ai.set_composing(None);
        sidebar.focus = None;
        self.relayout_for_file_sidebar();
    }

    /// What the input method is composing shows in the sidebar's text
    /// field while it has the keyboard; true if it went there
    pub fn file_sidebar_composing(&mut self, status: &::window::DeadKeyStatus) -> bool {
        let composing = match status {
            ::window::DeadKeyStatus::Composing(s) => Some(s.clone()),
            ::window::DeadKeyStatus::None => None,
        };
        if self.file_sidebar_ai_focused() {
            self.file_sidebar.ai.set_composing(composing);
            return true;
        }
        match self.file_sidebar_focused_field() {
            Some(field) => {
                field.set_composing(composing);
                true
            }
            None => false,
        }
    }

    /// Whether a text field of a view other than the AI's has the keyboard
    fn file_sidebar_field_focused(&self) -> bool {
        let s = &self.file_sidebar;
        self.file_sidebar_visible()
            && s.expanded
            && s.focus.is_some()
            && matches!(
                s.view,
                SidebarView::Snippets | SidebarView::Hosts | SidebarView::Settings
            )
            && !self.overlay_is_up()
    }

    /// Whether keys go to the sidebar rather than to the terminal
    pub fn file_sidebar_has_keyboard(&self) -> bool {
        self.file_sidebar_ai_focused() || self.file_sidebar_field_focused()
    }

    fn file_sidebar_focused_field(&mut self) -> Option<&mut TextField> {
        if !self.file_sidebar_field_focused() {
            return None;
        }
        let s = &mut self.file_sidebar;
        match (s.view, s.focus?) {
            (SidebarView::Snippets, Focus::Search) => Some(&mut s.snippets.list.search),
            (SidebarView::Snippets, Focus::Form(i)) => s.snippets.form.as_mut()?.text_field(i),
            (SidebarView::Hosts, Focus::Search) => Some(&mut s.hosts.list.search),
            (SidebarView::Hosts, Focus::Form(i)) => s.hosts.form.as_mut()?.text_field(i),
            (SidebarView::Settings, Focus::Setting(i)) => s.settings.input_mut(i),
            _ => None,
        }
    }

    /// The search changed: the list from the top
    fn file_sidebar_search_changed(&mut self) {
        let s = &mut self.file_sidebar;
        let list = match s.view {
            SidebarView::Snippets => &mut s.snippets.list,
            SidebarView::Hosts => &mut s.hosts.list,
            _ => return,
        };
        list.scroll = 0;
        list.selected = None;
    }

    /// A key that is no key assignment, while the sidebar has the
    /// keyboard; true if it did something with it
    pub fn file_sidebar_key(
        &mut self,
        key: &termwiz::input::KeyCode,
        mods: ::window::Modifiers,
        context: &dyn WindowOps,
    ) -> bool {
        use termwiz::input::KeyCode;
        if self.file_sidebar_ai_focused() {
            return self.file_sidebar_ai_key(key, mods, context);
        }
        let focus = match self.file_sidebar.focus {
            Some(focus) if self.file_sidebar_field_focused() => focus,
            _ => return false,
        };
        let view = self.file_sidebar.view;
        let result = match self.file_sidebar_focused_field() {
            Some(field) => field.key(key, mods),
            None => {
                // The form or the row went away
                self.file_sidebar.focus = None;
                return false;
            }
        };
        match result {
            FieldKey::Edited => {
                if focus == Focus::Search {
                    self.file_sidebar_search_changed();
                }
                // An edit changes what delete would delete
                let s = &mut self.file_sidebar;
                for form in s.snippets.form.iter_mut().chain(s.hosts.form.iter_mut()) {
                    form.armed_delete = false;
                    form.error = None;
                }
            }
            FieldKey::Submit => match (view, focus) {
                (SidebarView::Snippets, Focus::Search) => self.snippets_submit_search(),
                (SidebarView::Hosts, Focus::Search) => self.hosts_submit_search(),
                (SidebarView::Snippets, Focus::Form(_)) => self.snippets_submit_form(),
                (SidebarView::Hosts, Focus::Form(_)) => self.hosts_submit_form(),
                (SidebarView::Settings, Focus::Setting(i)) => self.settings_submit(i),
                _ => {}
            },
            FieldKey::Escape => {
                self.file_sidebar.eat_key_up = true;
                self.file_sidebar_blur();
            }
            FieldKey::Next | FieldKey::Previous => {
                let back = result == FieldKey::Previous;
                if let Focus::Setting(i) = focus {
                    self.settings_next_field(i, back);
                }
                if let Focus::Form(i) = focus {
                    let s = &mut self.file_sidebar;
                    let form = match view {
                        SidebarView::Snippets => s.snippets.form.as_ref(),
                        SidebarView::Hosts => s.hosts.form.as_ref(),
                        _ => None,
                    };
                    if let Some(next) = form.and_then(|f| f.next_text_field(Some(i), back)) {
                        s.focus = Some(Focus::Form(next));
                    }
                }
            }
            FieldKey::Paste => self.file_sidebar_paste(),
            FieldKey::Copy | FieldKey::Cut => {
                // Nothing selected: on to the key assignments, as before
                // there was a selection (the terminal gets no keys while a
                // field has the keyboard)
                let (selected, text) = match self.file_sidebar_focused_field() {
                    Some(field) => (field.selection().is_some(), field.selected_text()),
                    None => (false, None),
                };
                if !selected {
                    return false;
                }
                // A secret is never copied
                if let Some(text) = text {
                    context.set_clipboard(::window::Clipboard::Clipboard, text);
                    if result == FieldKey::Cut {
                        if let Some(field) = self.file_sidebar_focused_field() {
                            field.delete_selection();
                        }
                        if focus == Focus::Search {
                            self.file_sidebar_search_changed();
                        }
                    }
                }
            }
            FieldKey::Ignored => {
                let down = match key {
                    KeyCode::DownArrow => true,
                    KeyCode::UpArrow => false,
                    _ => return false,
                };
                if focus != Focus::Search {
                    return false;
                }
                let s = &mut self.file_sidebar;
                match view {
                    SidebarView::Snippets => s.snippets.list.move_selection(down),
                    SidebarView::Hosts => s.hosts.list.move_selection(down),
                    _ => return false,
                }
            }
        }
        context.invalidate();
        true
    }

    /// Text from the input method
    pub fn file_sidebar_composed(&mut self, text: &str) {
        if self.file_sidebar_ai_focused() {
            self.file_sidebar_ai_composed(text);
            return;
        }
        let search = self.file_sidebar.focus == Some(Focus::Search);
        if let Some(field) = self.file_sidebar_focused_field() {
            field.composing = None;
            field.insert(text);
            if search {
                self.file_sidebar_search_changed();
            }
        }
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }

    /// Whether the sidebar wants a raw key that a key assignment would
    /// take otherwise: pasting goes into the field, not into the terminal
    pub fn file_sidebar_wants_raw(&self, key: &::window::RawKeyEvent) -> bool {
        use ::window::{Modifiers, PhysKeyCode as P};
        if !self.file_sidebar_has_keyboard() {
            return false;
        }
        let mods = key.modifiers.remove_positional_mods();
        let ctrl = mods.contains(Modifiers::CTRL);
        let alt = mods.contains(Modifiers::ALT) || mods.contains(Modifiers::SUPER);
        let shift = mods.contains(Modifiers::SHIFT);
        match key.phys_code {
            Some(P::V | P::A | P::E | P::U) => ctrl && !alt,
            // Copy and cut (261214); Ctrl+Shift+C stays the copy key
            // assignment, which copies the sidebar's selection while there
            // is one (`file_sidebar_copy()`)
            Some(P::C | P::X) => ctrl && !alt && !shift && !cfg!(target_os = "macos"),
            Some(P::Insert) => mods == Modifiers::SHIFT || mods == Modifiers::CTRL,
            Some(P::Backspace | P::Return | P::Escape | P::Delete) => !alt,
            // To the next field of a form
            Some(P::Tab) => !ctrl && !alt && self.file_sidebar_field_focused(),
            _ => false,
        }
    }

    /// Whether the sidebar has the keyboard and something selected: the
    /// copy key assignment (Ctrl+Shift+C, Cmd+C) copies that then
    pub fn file_sidebar_has_selection(&self) -> bool {
        if self.file_sidebar_ai_focused() {
            return self.file_sidebar.ai.selected_text().is_some();
        }
        if !self.file_sidebar_field_focused() {
            return false;
        }
        let s = &self.file_sidebar;
        let field = match (s.view, s.focus) {
            (SidebarView::Snippets, Some(Focus::Search)) => Some(&s.snippets.list.search),
            (SidebarView::Hosts, Some(Focus::Search)) => Some(&s.hosts.list.search),
            (SidebarView::Snippets, Some(Focus::Form(i))) => {
                s.snippets.form.as_ref().and_then(|f| f.text_field_ref(i))
            }
            (SidebarView::Hosts, Some(Focus::Form(i))) => {
                s.hosts.form.as_ref().and_then(|f| f.text_field_ref(i))
            }
            (SidebarView::Settings, Some(Focus::Setting(i))) => s.settings.input_ref(i),
            _ => None,
        };
        field.map_or(false, |f| f.selected_text().is_some())
    }

    /// Copies the sidebar's selection: the copy key assignment while
    /// `file_sidebar_has_selection()`
    pub fn file_sidebar_copy(&mut self, destination: ClipboardCopyDestination) {
        let text = if self.file_sidebar_ai_focused() {
            self.file_sidebar.ai.selected_text()
        } else {
            self.file_sidebar_focused_field()
                .and_then(|field| field.selected_text())
        };
        if let Some(text) = text {
            self.copy_to_clipboard(destination, text);
        }
    }

    /// The key up of the Escape that gave the keyboard back to the
    /// terminal; true once
    pub fn file_sidebar_eat_key_up(&mut self) -> bool {
        self.file_sidebar_ai_eat_key_up() | std::mem::take(&mut self.file_sidebar.eat_key_up)
    }

    /// Pastes the clipboard into the field with the keyboard
    pub fn file_sidebar_paste(&mut self) {
        if self.file_sidebar_ai_focused() {
            self.file_sidebar_ai_paste();
            return;
        }
        let window = match self.window.clone() {
            Some(window) => window,
            None => return,
        };
        let future = window.get_clipboard(::window::Clipboard::Clipboard);
        promise::spawn::spawn(async move {
            if let Ok(text) = future.await {
                window.notify(crate::termwindow::TermWindowNotif::Apply(Box::new(
                    move |term_window| {
                        let search = term_window.file_sidebar.focus == Some(Focus::Search);
                        if let Some(field) = term_window.file_sidebar_focused_field() {
                            field.insert(&text);
                            if search {
                                term_window.file_sidebar_search_changed();
                            }
                        }
                        if let Some(window) = term_window.window.as_ref() {
                            window.invalidate();
                        }
                    },
                )));
            }
        })
        .detach();
    }

    /// Takes the keyboard from the sidebar, back to the terminal
    pub fn file_sidebar_blur(&mut self) {
        self.file_sidebar_ai_blur();
        self.settings_leave_field();
        let s = &mut self.file_sidebar;
        if s.focus.is_none() {
            return;
        }
        if let Some(field) = self.file_sidebar_focused_field() {
            field.set_composing(None);
        }
        let s = &mut self.file_sidebar;
        s.focus = None;
        s.caret = None;
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }

    /// The width of a text in the sidebar's font
    pub(super) fn sidebar_measure(&self, kit: &Kit, text: &str) -> f32 {
        match self.window.as_ref() {
            Some(window) => ai::measure(&kit.font, window, text),
            None => 0.,
        }
    }

    /// Takes the keyboard from the AI view's input box, back to the
    /// terminal
    pub fn file_sidebar_ai_blur(&mut self) {
        let sidebar = &mut self.file_sidebar;
        if !sidebar.ai.focused {
            return;
        }
        sidebar.ai.focused = false;
        sidebar.ai.set_composing(None);
        if let Some(window) = self.window.as_ref() {
            window.invalidate();
        }
    }

    /// Called for every mouse event with whether it is over the sidebar
    pub fn file_sidebar_mouse_over(&mut self, inside: bool, context: &dyn WindowOps) {
        if inside {
            return;
        }
        let s = &mut self.file_sidebar;
        let lists = s.snippets.list.hover.take().is_some() | s.hosts.list.hover.take().is_some();
        if s.files.clear_hover() || lists {
            context.invalidate();
        }
    }

    pub fn mouse_event_file_sidebar(
        &mut self,
        ui_item: UIItem,
        item: SidebarItem,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        if let SidebarItem::Files(files_item) = item {
            self.mouse_event_files_view(ui_item, files_item, event, context);
            return;
        }
        if let SidebarItem::Ai(ai_item) = item {
            self.mouse_event_ai_view(ui_item, ai_item, event, context);
            return;
        }
        // A click elsewhere in the sidebar than on a field takes the
        // keyboard from it
        if matches!(event.kind, WMEK::Press(_)) {
            let on_field = matches!(
                item,
                SidebarItem::Snippets(ListItem::Search | ListItem::SearchClear)
                    | SidebarItem::Hosts(ListItem::Search | ListItem::SearchClear)
                    | SidebarItem::Snippets(ListItem::Form(list::FormItem::Field(_)))
                    | SidebarItem::Hosts(ListItem::Form(list::FormItem::Field(_)))
                    | SidebarItem::Settings(SettingsItem::Input(_))
            );
            if !on_field && self.file_sidebar.focus.is_some() {
                // A settings box left this way is saved (261215)
                self.settings_leave_field();
                let s = &mut self.file_sidebar;
                // A click on the form keeps it, and the field gets the
                // keyboard back with a click
                s.focus = None;
                s.caret = None;
            }
        }
        match item {
            SidebarItem::Snippets(list_item) => {
                self.mouse_event_snippets_view(list_item, event, context);
                return;
            }
            SidebarItem::Hosts(list_item) => {
                self.mouse_event_hosts_view(list_item, event, context);
                return;
            }
            SidebarItem::Settings(settings_item) => {
                self.mouse_event_settings_view(settings_item, event, context);
                return;
            }
            _ => {}
        }
        match event.kind {
            WMEK::Move => {
                let s = &mut self.file_sidebar;
                let lists =
                    s.snippets.list.hover.take().is_some() | s.hosts.list.hover.take().is_some();
                if s.files.clear_hover() || lists {
                    context.invalidate();
                }
                context.set_cursor(Some(if item == SidebarItem::Resizer {
                    CursorIcon::EwResize
                } else {
                    CursorIcon::Default
                }));
            }
            WMEK::Press(MousePress::Left) => {
                match item {
                    SidebarItem::View(view) => self.toggle_file_sidebar_view(view),
                    SidebarItem::Resizer => {
                        self.file_sidebar.resizing =
                            Some((event.coords.x, self.file_sidebar.width));
                        self.dragging = Some((ui_item, event.clone()));
                    }
                    SidebarItem::Strip
                    | SidebarItem::Panel
                    | SidebarItem::Files(_)
                    | SidebarItem::Ai(_)
                    | SidebarItem::Snippets(_)
                    | SidebarItem::Hosts(_)
                    | SidebarItem::Settings(_) => {}
                }
                context.invalidate();
            }
            WMEK::VertScrollLines(_) if item == SidebarItem::Panel => match self.file_sidebar.view {
                SidebarView::Files => {
                    self.mouse_event_files_view(ui_item, FilesItem::Background, event, context)
                }
                SidebarView::Ai => {
                    self.mouse_event_ai_view(ui_item, AiItem::Background, event, context)
                }
                SidebarView::Snippets => {
                    self.mouse_event_snippets_view(ListItem::Background, event, context)
                }
                SidebarView::Hosts => {
                    self.mouse_event_hosts_view(ListItem::Background, event, context)
                }
                SidebarView::Settings => {
                    self.mouse_event_settings_view(SettingsItem::Background, event, context)
                }
            },
            _ => {}
        }
    }

    /// The mouse moved with the left button down, after it went down on
    /// the sidebar
    pub fn drag_file_sidebar(
        &mut self,
        ui_item: UIItem,
        start_event: MouseEvent,
        event: MouseEvent,
        context: &dyn WindowOps,
    ) {
        if let Some((x, width)) = self.file_sidebar.resizing {
            let scale = ui_scale(&self.config, self.dimensions.dpi);
            let width = clamp_width(width + (x - event.coords.x) as f32 / scale);
            if width != self.file_sidebar.width {
                self.file_sidebar.width = width;
                context.invalidate();
            }
            self.dragging = Some((ui_item, start_event));
            return;
        }
        // Selecting text of the AI view
        if self.drag_ai_view(ui_item.clone(), start_event.clone(), &event, context) {
            return;
        }
        self.drag_files_view(ui_item, start_event, event, context);
    }

    /// The left button came up after it went down on the sidebar
    pub fn file_sidebar_released(&mut self, context: &dyn WindowOps) {
        if self.file_sidebar.resizing.take().is_some() {
            self.relayout_for_file_sidebar();
            return;
        }
        self.ai_view_released();
        self.files_view_released(context);
    }

    /// Something was dragged out of the panel: the system's drag and drop
    /// has the mouse until the drop
    fn file_sidebar_drag_started(&mut self, context: &dyn WindowOps) {
        self.current_mouse_capture = None;
        self.current_mouse_buttons.retain(|b| *b != MousePress::Left);
        context.invalidate();
    }

    pub fn paste_paths_into_active_pane(&self, paths: &[std::path::PathBuf]) {
        let pane = match self.get_active_pane_or_overlay() {
            Some(pane) => pane,
            None => return,
        };
        let text = paths
            .iter()
            .map(|path| {
                self.config
                    .quote_dropped_files
                    .escape(&path.to_string_lossy())
            })
            .collect::<Vec<_>>()
            .join(" ")
            + " ";
        if let Err(err) = pane.send_paste(&text) {
            log::error!("pasting {paths:?}: {err:#}");
        }
    }
}

/// Shows the file in the file manager, selected
fn reveal(path: std::path::PathBuf) {
    #[cfg(windows)]
    ::window::os::windows::shell::reveal_in_explorer(path);
    // Finder selects it
    #[cfg(target_os = "macos")]
    match std::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&path)
        .spawn()
    {
        // Waited for, so it doesn't stay a zombie until WezTerm quits
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => log::error!("showing {} in Finder: {err:#}", path.display()),
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let dir = if path.is_dir() {
            path
        } else {
            path.parent().map(|p| p.to_path_buf()).unwrap_or(path)
        };
        wezterm_open_url::open_url(&format!("file://{}", dir.display()));
    }
}
