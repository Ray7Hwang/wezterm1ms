//! What is around the cards as glass (window_glass): the wallpaper behind
//! the window, blurred, with the color of the tab bar over it; and the light
//! under the mouse (pointer_light), which falls on it.
//!
//! Windows blurs what is behind a window too, but only with "Transparency
//! effects" on in its settings; otherwise there is just a color. So the
//! wallpaper is read, made small and blurred here, once, on a thread, and
//! painted where the window is, like a picture. Other windows in between
//! aren't seen, only the wallpaper, as with Mica.
//!
//! The color is mixed into the picture beforehand. That way the corners
//! outside of the cards, which are painted in one color each, are of the
//! very color that is next to them.

use crate::frontend::try_front_end;
use crate::quad::{QuadTrait, TripleLayerQuadAllocator, TripleLayerQuadAllocatorTrait};
use crate::termwindow::render::corners::*;
use crate::termwindow::render::paint::AllowImage;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use termwiz::image::{ImageData, ImageDataType};
use wezterm_term::color::SrgbaTuple;
use window::bitmaps::TextureRect;
use window::color::LinearRgba;
use window::wallpaper::{Wallpaper, WallpaperFit};
use window::{RectF, ScreenRect, WindowOps};

type Rgb = [f32; 3];

/// So many pixels of the screen are one of the picture, which loses nothing
/// that the blur would have left
const SHRINK: usize = 16;
/// The first time the picture comes slowly
const COMES_IN: Duration = Duration::from_millis(250);
/// How often the wallpaper is looked at again when a window is used again,
/// for those that change by themselves
const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// In pixels at 96 dpi
const LIGHT_RADIUS: f32 = 240.;
const EDGE_LIGHT_RADIUS: f32 = 200.;
const LIGHT_SPRITE: usize = 128;

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn luma([r, g, b]: Rgb) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Not with LinearRgba::to_srgb(): that takes 0.04045, the limit for the
/// other direction, and makes dark colors too bright.
fn rgb(color: LinearRgba) -> Rgb {
    [color.0, color.1, color.2].map(|v| {
        if v <= 0.0031308 {
            v * 12.92
        } else {
            v.powf(1. / 2.4) * 1.055 - 0.055
        }
    })
}

fn linear([r, g, b]: Rgb) -> LinearRgba {
    SrgbaTuple(r, g, b, 1.).to_linear()
}

/// A bright picture would leave the light text of a dark theme hard to
/// read, and a dark one that of a light theme: they are toned down, the more
/// the brighter (or darker) they are.
fn toned(color: Rgb, dark: bool) -> Rgb {
    let far = if dark { luma(color) } else { 1. - luma(color) };
    let keep = 1. / (1. + 0.9 * far);
    if dark {
        color.map(|v| v * keep)
    } else {
        color.map(|v| 1. - (1. - v) * keep)
    }
}

/// How bright the light is this far from its middle, 1 being its end
fn falloff(distance: f32) -> f32 {
    (1. - distance).max(0.).powi(2)
}

/// The wallpaper of one screen, small and blurred
struct Screen {
    at: ScreenRect,
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl Screen {
    fn new(wallpaper: &Wallpaper, all: &ScreenRect, opened: &mut Opened) -> Option<Self> {
        let at = wallpaper.screen;
        let small = |v: isize| (v as usize).div_ceil(SHRINK).clamp(2, 512);
        let (width, height) = (small(at.size.width), small(at.size.height));
        let color = wallpaper.color.map(|v| v as f32 / 255.);
        let mut pixels = vec![color; width * height];
        if !wallpaper.pictures.is_empty() {
            let picture = wallpaper
                .pictures
                .iter()
                .find_map(|(path, _)| opened.open(path))?;
            paste(
                &picture,
                wallpaper.fit,
                &at,
                all,
                width,
                height,
                &mut pixels,
            );
        }
        blur(&mut pixels, width, height, (width.max(height) / 60).max(1));
        Some(Self {
            at,
            width,
            height,
            pixels,
        })
    }

    fn picture(&self, tint: &Tint) -> Picture {
        let pixels: Vec<Rgb> = self
            .pixels
            .iter()
            .map(|&color| mix(toned(color, tint.dark), tint.color, tint.alpha))
            .collect();
        let data = pixels
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 1.])
            .map(|v| (v * 255.).round() as u8)
            .collect();
        Picture {
            width: self.width,
            height: self.height,
            image: Arc::new(ImageData::with_data(ImageDataType::new_single_frame(
                self.width as u32,
                self.height as u32,
                data,
            ))),
            pixels,
        }
    }
}

/// The files read for the screens, which often show the same one
#[derive(Default)]
struct Opened(HashMap<std::path::PathBuf, Option<Rc<image::RgbImage>>>);

impl Opened {
    fn open(&mut self, path: &std::path::Path) -> Option<Rc<image::RgbImage>> {
        self.0
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let read = || -> anyhow::Result<image::RgbImage> {
                    Ok(image::ImageReader::open(path)?
                        .with_guessed_format()?
                        .decode()?
                        .into_rgb8())
                };
                match read() {
                    Ok(picture) => Some(Rc::new(picture)),
                    Err(err) => {
                        log::debug!("can't read the wallpaper {}: {err:#}", path.display());
                        None
                    }
                }
            })
            .clone()
    }
}

/// Puts the picture where Windows has it on the screen `at`, `width` by
/// `height` small pixels
fn paste(
    picture: &image::RgbImage,
    fit: WallpaperFit,
    at: &ScreenRect,
    all: &ScreenRect,
    width: usize,
    height: usize,
    pixels: &mut [Rgb],
) {
    // The part of the desktop that the picture is for
    let room = if fit == WallpaperFit::Span { all } else { at };
    let (room_w, room_h) = (room.size.width as f32, room.size.height as f32);
    let (pic_w, pic_h) = (picture.width() as f32, picture.height() as f32);
    let (scale_x, scale_y) = (room_w / pic_w, room_h / pic_h);
    let (scale_x, scale_y) = match fit {
        WallpaperFit::Fill | WallpaperFit::Span => {
            let scale = scale_x.max(scale_y);
            (scale, scale)
        }
        WallpaperFit::Fit => {
            let scale = scale_x.min(scale_y);
            (scale, scale)
        }
        WallpaperFit::Stretch => (scale_x, scale_y),
        WallpaperFit::Center | WallpaperFit::Tile => (1., 1.),
    };
    let tile = fit == WallpaperFit::Tile;
    let (left, top) = if tile {
        (0., 0.)
    } else {
        (
            (room_w - pic_w * scale_x) / 2. - (at.origin.x - room.origin.x) as f32,
            (room_h - pic_h * scale_y) / 2. - (at.origin.y - room.origin.y) as f32,
        )
    };
    let step_x = at.size.width as f32 / width as f32;
    let step_y = at.size.height as f32 / height as f32;

    // First made as small as that, each pixel the mean of those it is for
    let small_w = ((pic_w * scale_x / step_x).round() as u32).max(1);
    let small_h = ((pic_h * scale_y / step_y).round() as u32).max(1);
    let small = image::imageops::thumbnail(picture, small_w, small_h);
    let (dx, dy) = (
        (left / step_x).round() as i64,
        (top / step_y).round() as i64,
    );
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let (mut x, mut y) = ((i % width) as i64 - dx, (i / width) as i64 - dy);
        if tile {
            x = x.rem_euclid(small_w as i64);
            y = y.rem_euclid(small_h as i64);
        }
        if (0..small_w as i64).contains(&x) && (0..small_h as i64).contains(&y) {
            *pixel = small
                .get_pixel(x as u32, y as u32)
                .0
                .map(|v| v as f32 / 255.);
        }
    }
}

/// Three times the mean of what is around comes close to a true blur
fn blur(pixels: &mut Vec<Rgb>, width: usize, height: usize, radius: usize) {
    let mut other = pixels.clone();
    for _ in 0..3 {
        for y in 0..height {
            smear(pixels, &mut other, y * width, 1, width, radius);
        }
        for x in 0..width {
            smear(&other, pixels, x, width, height, radius);
        }
    }
}

/// Gives each of `len` pixels, `step` apart from `first` on, the mean of
/// those up to `radius` away in the line. Past an end that pixel goes on.
fn smear(from: &[Rgb], to: &mut [Rgb], first: usize, step: usize, len: usize, radius: usize) {
    let radius = radius as isize;
    let at = |i: isize| from[first + i.clamp(0, len as isize - 1) as usize * step];
    let span = (2 * radius + 1) as f32;
    let mut sum = (-radius..=radius).fold([0.; 3], |sum: Rgb, i| {
        let color = at(i);
        std::array::from_fn(|c| sum[c] + color[c])
    });
    for i in 0..len as isize {
        to[first + i as usize * step] = sum.map(|v| (v / span).clamp(0., 1.));
        let (next, last) = (at(i + radius + 1), at(i - radius));
        sum = std::array::from_fn(|c| sum[c] + next[c] - last[c]);
    }
}

/// A color over the picture
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tint {
    dark: bool,
    color: Rgb,
    alpha: f32,
}

/// The wallpaper of one screen as it is painted
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
    image: Arc<ImageData>,
}

impl Picture {
    /// The color there, 0 to 1 of the way across and down, as the GPU mixes
    /// it from the four pixels around
    fn at(&self, x: f32, y: f32) -> Rgb {
        let split = |v: f32, len: usize| {
            let v = v.clamp(0., 1.) * (len - 1) as f32;
            let first = (v as usize).min(len - 2);
            (first, v - first as f32)
        };
        let ((x, right), (y, down)) = (split(x, self.width), split(y, self.height));
        let row = |y: usize| {
            let first = y * self.width + x;
            mix(self.pixels[first], self.pixels[first + 1], right)
        };
        mix(row(y), row(y + 1), down)
    }
}

/// Which picture
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Behind {
    /// Under the cards, which have their own color
    Cards,
    /// With the color of the tab bar over it
    Chrome,
}

#[derive(Default)]
struct Store {
    /// wallpaper_changes() when it was last looked at
    changes: Option<usize>,
    looked: Option<Instant>,
    loading: bool,
    wallpapers: Vec<Wallpaper>,
    screens: Vec<Rc<Screen>>,
    /// Since when there is something to see
    since: Option<Instant>,
    /// Of `screens`, by their number
    pictures: Vec<(usize, Tint, Rc<Picture>)>,
}

thread_local! {
    /// For all windows; they are all on the main thread
    static STORE: RefCell<Store> = RefCell::new(Store::default());
    /// The light, by its color
    static LIGHTS: RefCell<Vec<(Glow, Arc<ImageData>)>> = RefCell::new(Vec::new());
}

impl Store {
    fn look(&mut self) {
        let changes = window::wallpaper::wallpaper_changes();
        if self.loading || self.changes == Some(changes) {
            return;
        }
        self.changes = Some(changes);
        self.looked = Some(Instant::now());
        self.loading = true;
        let before = self.wallpapers.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper".to_string())
            .spawn(move || {
                let start = Instant::now();
                let wallpapers = window::wallpaper::wallpapers();
                let screens = (wallpapers != before).then(|| {
                    let all = wallpapers
                        .iter()
                        .map(|w| w.screen)
                        .reduce(|a, b| a.union(&b))
                        .unwrap_or_default();
                    let mut opened = Opened::default();
                    wallpapers
                        .iter()
                        .filter_map(|w| Screen::new(w, &all, &mut opened))
                        .collect::<Vec<_>>()
                });
                log::debug!("looked at the wallpaper in {:?}", start.elapsed());
                promise::spawn::spawn_into_main_thread(async move {
                    STORE.with(|store| store.borrow_mut().loaded(wallpapers, screens));
                    if let Some(front_end) = try_front_end() {
                        for win in front_end.gui_windows() {
                            win.window.invalidate();
                        }
                    }
                })
                .detach();
            });
        if let Err(err) = spawned {
            log::error!("can't look at the wallpaper: {err:#}");
            self.loading = false;
        }
    }

    fn loaded(&mut self, wallpapers: Vec<Wallpaper>, screens: Option<Vec<Screen>>) {
        self.loading = false;
        self.wallpapers = wallpapers;
        if let Some(screens) = screens {
            self.screens = screens.into_iter().map(Rc::new).collect();
            self.pictures.clear();
            if self.screens.is_empty() {
                self.since = None;
            } else {
                self.since.get_or_insert_with(Instant::now);
            }
        }
    }

    fn picture(&mut self, screen: usize, tint: Tint) -> Rc<Picture> {
        if let Some((_, _, picture)) = self
            .pictures
            .iter()
            .find(|(s, t, _)| *s == screen && *t == tint)
        {
            return Rc::clone(picture);
        }
        // Those of the theme before, once there are many
        if self.pictures.len() >= 8 * self.screens.len() {
            self.pictures.clear();
        }
        let picture = Rc::new(self.screens[screen].picture(&tint));
        self.pictures.push((screen, tint, Rc::clone(&picture)));
        picture
    }
}

/// One screen that the window is on
struct Part {
    /// Where the screen is, from the top left of the window
    at: RectF,
    cards: (Rc<Picture>, TextureRect),
    chrome: (Rc<Picture>, TextureRect),
}

impl Part {
    fn of(&self, which: Behind) -> &(Rc<Picture>, TextureRect) {
        match which {
            Behind::Cards => &self.cards,
            Behind::Chrome => &self.chrome,
        }
    }
}

struct Lit {
    x: f32,
    y: f32,
    on: f32,
    sprite: TextureRect,
    glow: Glow,
    /// On the edges of the cards
    edge_sprite: TextureRect,
    edge: Glow,
}

/// What the light adds
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glow {
    color: Rgb,
    /// How much of it there is in the middle, 0 to 1, as it looks
    strength: f32,
    /// What it is on
    on: Rgb,
    /// WebGpu mixes linear light, where the same alpha is a lot brighter on
    /// something dark
    linear_light: bool,
}

impl Glow {
    /// The alpha that looks like `falloff` of it
    fn alpha(&self, falloff: f32) -> f32 {
        let alpha = falloff * self.strength;
        if !self.linear_light {
            return alpha;
        }
        let light = |color: Rgb| {
            let LinearRgba(r, g, b, _) = linear(color);
            luma([r, g, b])
        };
        let (from, to) = (light(self.on), light(self.color));
        if (to - from).abs() < 0.01 {
            return alpha;
        }
        ((light(mix(self.on, self.color, alpha)) - from) / (to - from)).clamp(0., 1.)
    }
}

/// What this paint has to do with the glass and the light
#[derive(Default)]
pub struct GlassFrame {
    parts: Vec<Part>,
    /// How much of the picture is there already
    seen: f32,
    chrome: LinearRgba,
    dark: bool,
    scale: f32,
    lit: Option<Lit>,
}

impl crate::TermWindow {
    pub fn has_glass(&self) -> bool {
        self.config.window_glass > 0. && self.has_cards()
    }

    /// The window is used again: a wallpaper that changes by itself may be
    /// another one now
    pub fn look_at_wallpaper_again(&self) {
        if self.has_glass() {
            STORE.with(|store| {
                let store = &mut *store.borrow_mut();
                if store.looked.map_or(false, |at| at.elapsed() > LOOK_AGAIN) {
                    store.changes = None;
                }
            });
        }
    }

    /// Before anything is painted
    pub fn begin_glass(&mut self) -> anyhow::Result<()> {
        let chrome = self.chrome_color();
        let dark = luma(rgb(chrome)) < 0.5;
        let mut frame = GlassFrame {
            chrome,
            dark,
            scale: self.dimensions.dpi as f32 / 96.,
            ..Default::default()
        };
        if self.has_glass() {
            self.find_glass(&mut frame)?;
        }
        if self.config.pointer_light && self.has_cards() {
            self.find_light(&mut frame)?;
        }
        self.glass = frame;
        Ok(())
    }

    fn find_glass(&self, frame: &mut GlassFrame) -> anyhow::Result<()> {
        let origin = self.window.as_ref().and_then(|w| w.content_position());
        let content: RectF = euclid::rect(
            0.,
            0.,
            self.dimensions.pixel_width as f32,
            self.dimensions.pixel_height as f32,
        );
        let glass = self.config.window_glass.clamp(0., 1.);
        STORE.with(|store| {
            let store = &mut *store.borrow_mut();
            store.look();
            let (Some(origin), Some(since)) = (origin, store.since) else {
                return Ok(());
            };
            frame.seen = if self.config.ui_motion {
                (since.elapsed().as_secs_f32() / COMES_IN.as_secs_f32()).min(1.)
            } else {
                1.
            };
            for idx in 0..store.screens.len() {
                let at = store.screens[idx].at;
                let at: RectF = euclid::rect(
                    (at.origin.x - origin.x) as f32,
                    (at.origin.y - origin.y) as f32,
                    at.size.width as f32,
                    at.size.height as f32,
                );
                if !at.intersects(&content) {
                    continue;
                }
                let mut load = |tint| -> anyhow::Result<(Rc<Picture>, TextureRect)> {
                    let picture = store.picture(idx, tint);
                    let sprite = self.linear_sprite(&picture.image)?;
                    Ok((picture, sprite))
                };
                let dark = frame.dark;
                frame.parts.push(Part {
                    at,
                    cards: load(Tint {
                        dark,
                        color: [0.; 3],
                        alpha: 0.,
                    })?,
                    chrome: load(Tint {
                        dark,
                        color: rgb(frame.chrome),
                        alpha: 1. - glass,
                    })?,
                });
            }
            Ok::<_, anyhow::Error>(())
        })?;
        if frame.seen < 1. && !frame.parts.is_empty() {
            self.keep_moving();
        }
        Ok(())
    }

    fn find_light(&self, frame: &mut GlassFrame) -> anyhow::Result<()> {
        let now = Instant::now();
        let (light, moving) = {
            let motion = self.motion.borrow();
            (motion.light_at(now), motion.light_is_moving(now))
        };
        if moving {
            self.keep_moving();
        }
        let Some((x, y, on)) = light else {
            return Ok(());
        };
        // On a light theme white wouldn't be seen on the edges: there it is
        // the accent color
        let edge = if frame.dark {
            [1.; 3]
        } else {
            rgb(self.tab_line_color())
        };
        let glow = Glow {
            color: [1.; 3],
            strength: frame.brightness(),
            on: rgb(frame.chrome),
            linear_light: self.webgpu.is_some(),
        };
        let edge = Glow {
            color: edge,
            strength: EDGE_BRIGHTNESS,
            ..glow
        };
        frame.lit = Some(Lit {
            x,
            y,
            on,
            sprite: self.linear_sprite(&light_sprite(glow))?,
            glow,
            edge_sprite: self.linear_sprite(&light_sprite(edge))?,
            edge,
        });
        Ok(())
    }

    /// Where a picture is in the atlas, from the middle of its first pixel
    /// to the middle of its last one: beyond that the GPU would mix in what
    /// is next to it.
    fn linear_sprite(&self, image: &Arc<ImageData>) -> anyhow::Result<TextureRect> {
        let gl_state = self.render_state.as_ref().unwrap();
        let (sprite, _, _) =
            gl_state
                .glyph_cache
                .borrow_mut()
                .cached_image(image, None, AllowImage::Yes)?;
        let coords = sprite.texture_coords();
        let half_x = coords.width() / sprite.coords.width() as f32 / 2.;
        let half_y = coords.height() / sprite.coords.height() as f32 / 2.;
        Ok(coords.inner_rect(euclid::SideOffsets2D::new(half_y, half_x, half_y, half_x)))
    }

    /// The part of `whole` that is in `rect`, of a sprite that is all over
    /// `whole`
    fn sprite_part(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: &RectF,
        whole: &RectF,
        sprite: &TextureRect,
        alpha: f32,
    ) -> anyhow::Result<()> {
        let Some(part) = rect.intersection(whole) else {
            return Ok(());
        };
        let left_offset = self.dimensions.pixel_width as f32 / 2.;
        let top_offset = self.dimensions.pixel_height as f32 / 2.;
        let u = |x: f32| sprite.min_x() + (x - whole.min_x()) / whole.width() * sprite.width();
        let v = |y: f32| sprite.min_y() + (y - whole.min_y()) / whole.height() * sprite.height();
        let mut quad = layers.allocate(layer_num)?;
        quad.set_position(
            part.min_x() - left_offset,
            part.min_y() - top_offset,
            part.max_x() - left_offset,
            part.max_y() - top_offset,
        );
        quad.set_texture_discrete(
            u(part.min_x()),
            u(part.max_x()),
            v(part.min_y()),
            v(part.max_y()),
        );
        quad.set_is_background_image();
        quad.set_hsv(None);
        quad.set_fg_color(LinearRgba(1., 1., 1., alpha));
        Ok(())
    }

    fn paint_wallpaper(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: &RectF,
        which: Behind,
    ) -> anyhow::Result<()> {
        for part in &self.glass.parts {
            let sprite = &part.of(which).1;
            self.sprite_part(layers, layer_num, rect, &part.at, sprite, self.glass.seen)?;
        }
        Ok(())
    }

    /// Under a card that is a little see-through itself
    pub fn paint_under_card(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: RectF,
    ) -> anyhow::Result<()> {
        if self.has_glass() && rect.width() > 0. && rect.height() > 0. {
            // While there is no picture the card is as without glass
            let surface = self.file_sidebar_surface_color();
            self.filled_rectangle(layers, layer_num, rect, surface)?;
            self.paint_wallpaper(layers, layer_num, &rect, Behind::Cards)?;
        }
        Ok(())
    }

    /// What is around the cards
    pub fn paint_chrome(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: RectF,
    ) -> anyhow::Result<()> {
        if rect.width() <= 0. || rect.height() <= 0. {
            return Ok(());
        }
        self.filled_rectangle(layers, layer_num, rect, self.glass.chrome)?;
        self.paint_wallpaper(layers, layer_num, &rect, Behind::Chrome)?;
        if let Some(lit) = &self.glass.lit {
            let whole = lit.square(LIGHT_RADIUS * self.glass.scale);
            let alpha = lit.on * lit.glow.alpha(1.);
            self.sprite_part(layers, layer_num, &rect, &whole, &lit.sprite, alpha)?;
        }
        Ok(())
    }

    /// The color that paint_chrome gives a pixel, for what is painted in one
    /// color next to it
    pub fn chrome_at(&self, x: f32, y: f32) -> LinearRgba {
        let glass = &self.glass;
        let mut color = self.wallpaper_over(rgb(glass.chrome), x, y, Behind::Chrome);
        if let Some(lit) = &glass.lit {
            let alpha = lit.at(x, y, LIGHT_RADIUS * glass.scale, &lit.glow);
            color = self.blended(color, [1.; 3], alpha);
        }
        linear(color)
    }

    fn wallpaper_over(&self, color: Rgb, x: f32, y: f32, which: Behind) -> Rgb {
        let glass = &self.glass;
        match glass
            .parts
            .iter()
            .find(|part| part.at.contains(euclid::point2(x, y)))
        {
            Some(part) => {
                let seen = part.of(which).0.at(
                    (x - part.at.min_x()) / part.at.width(),
                    (y - part.at.min_y()) / part.at.height(),
                );
                self.blended(color, seen, glass.seen)
            }
            None => color,
        }
    }

    /// `over` on top of `under` as the GPU does it: WebGpu with linear light
    fn blended(&self, under: Rgb, over: Rgb, alpha: f32) -> Rgb {
        if self.webgpu.is_none() {
            return mix(under, over, alpha);
        }
        let channels = |c: LinearRgba| [c.0, c.1, c.2];
        let [r, g, b] = mix(channels(linear(under)), channels(linear(over)), alpha);
        rgb(LinearRgba(r, g, b, 1.))
    }

    /// The outline of a card, `line`, as the light makes it look there
    pub fn edge_at(&self, line: LinearRgba, x: f32, y: f32) -> LinearRgba {
        let glass = &self.glass;
        match &glass.lit {
            Some(lit) => {
                let alpha = lit.at(x, y, EDGE_LIGHT_RADIUS * glass.scale, &lit.edge);
                linear(self.blended(rgb(line), lit.edge.color, alpha))
            }
            None => line,
        }
    }

    /// The light on an edge of a card
    pub fn paint_edge_light(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: RectF,
    ) -> anyhow::Result<()> {
        if let Some(lit) = &self.glass.lit {
            let whole = lit.square(EDGE_LIGHT_RADIUS * self.glass.scale);
            let alpha = lit.on * lit.edge.alpha(1.);
            self.sprite_part(layers, layer_num, &rect, &whole, &lit.edge_sprite, alpha)?;
        }
        Ok(())
    }

    /// The highlight of the active tab, or of one under the mouse, on glass:
    /// a brighter part of it. `plain` is its color without glass.
    pub fn highlight_color(&self, plain: LinearRgba, active: bool) -> LinearRgba {
        if !self.has_glass() {
            return plain;
        }
        let alpha = match (self.glass.dark, active) {
            (true, true) => 0.13,
            (true, false) => 0.06,
            (false, true) => 0.62,
            (false, false) => 0.32,
        };
        LinearRgba(1., 1., 1., alpha)
    }

    /// A line of light along the upper edge of glass
    pub fn paint_glass_rim(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: RectF,
        strength: f32,
    ) -> anyhow::Result<()> {
        if self.has_glass() && rect.width() > 0. {
            let alpha = if self.glass.dark { 0.14 } else { 0.7 } * strength;
            self.filled_rectangle(layers, layer_num, rect, LinearRgba(1., 1., 1., alpha))?;
        }
        Ok(())
    }

    /// `rect` with rounded corners, `fill` painting what is between them
    pub fn paint_rounded(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        layer_num: usize,
        rect: RectF,
        radius: f32,
        corner_color: impl Fn(f32, f32) -> LinearRgba,
        mut fill: impl FnMut(&Self, &mut TripleLayerQuadAllocator, RectF) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        // On whole pixels, or the corners would blur
        let (x0, y0) = (rect.min_x().round(), rect.min_y().round());
        let (x1, y1) = (rect.max_x().round(), rect.max_y().round());
        let r = radius
            .round()
            .min((x1 - x0) / 2.)
            .min((y1 - y0) / 2.)
            .floor();
        if x1 <= x0 || y1 <= y0 {
            return Ok(());
        }
        if r < 2. {
            return fill(self, layers, euclid::rect(x0, y0, x1 - x0, y1 - y0));
        }
        for (x, y, poly) in [
            (x0, y0, TOP_LEFT_ROUNDED_CORNER),
            (x1 - r, y0, TOP_RIGHT_ROUNDED_CORNER),
            (x0, y1 - r, BOTTOM_LEFT_ROUNDED_CORNER),
            (x1 - r, y1 - r, BOTTOM_RIGHT_ROUNDED_CORNER),
        ] {
            let color = corner_color(x + r / 2., y + r / 2.);
            let size = euclid::size2(r, r);
            self.poly_quad(
                layers,
                layer_num,
                euclid::point2(x, y),
                poly,
                1,
                size,
                color,
            )?
            .set_grayscale();
        }
        fill(self, layers, euclid::rect(x0 + r, y0, x1 - x0 - 2. * r, r))?;
        fill(
            self,
            layers,
            euclid::rect(x0, y0 + r, x1 - x0, y1 - y0 - 2. * r),
        )?;
        fill(
            self,
            layers,
            euclid::rect(x0 + r, y1 - r, x1 - x0 - 2. * r, r),
        )
    }

    /// A highlight: one color, with a line of light on glass
    pub fn paint_highlight(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        rect: RectF,
        radius: f32,
        color: LinearRgba,
        rim: f32,
    ) -> anyhow::Result<()> {
        self.paint_rounded(
            layers,
            0,
            rect,
            radius,
            |_, _| color,
            |this, layers, rect| {
                this.filled_rectangle(layers, 0, rect, color)?;
                Ok(())
            },
        )?;
        let (left, right) = (rect.min_x().round() + radius, rect.max_x().round() - radius);
        let line = euclid::rect(left, rect.min_y().round(), right - left, 1.);
        if rim > 0. {
            self.paint_glass_rim(layers, 0, line, rim)?;
        }
        Ok(())
    }

    /// A card on top of everything else, as it looks in its place: the panel
    /// of the sidebar on its way in, over the terminal
    pub fn paint_card_over(
        &self,
        layers: &mut TripleLayerQuadAllocator,
        rect: RectF,
        radius: f32,
    ) -> anyhow::Result<()> {
        let solid = self.file_sidebar_surface_color();
        let surface = solid.mul_alpha(self.config.window_background_opacity);
        let glass = self.has_glass();
        self.paint_rounded(
            layers,
            0,
            rect,
            radius,
            |x, y| {
                if !glass {
                    return solid;
                }
                let under = self.wallpaper_over(rgb(solid), x, y, Behind::Cards);
                linear(self.blended(under, rgb(solid), surface.3))
            },
            |this, layers, rect| {
                if !glass {
                    this.filled_rectangle(layers, 0, rect, solid)?;
                    return Ok(());
                }
                this.paint_under_card(layers, 0, rect)?;
                this.filled_rectangle(layers, 0, rect, surface)?;
                Ok(())
            },
        )
    }
}

const EDGE_BRIGHTNESS: f32 = 0.8;

impl GlassFrame {
    /// The light on what is around the cards
    fn brightness(&self) -> f32 {
        if self.dark {
            0.17
        } else {
            0.6
        }
    }
}

impl Lit {
    fn square(&self, radius: f32) -> RectF {
        euclid::rect(self.x - radius, self.y - radius, 2. * radius, 2. * radius)
    }

    fn at(&self, x: f32, y: f32, radius: f32, glow: &Glow) -> f32 {
        glow.alpha(falloff((x - self.x).hypot(y - self.y) / radius)) * self.on
    }
}

/// Of one color, in the middle as strong as it can be: how much there is of
/// it, `glow.alpha(1.)`, is up to who paints it. Eight bits would be too few
/// for a faint one.
fn light_sprite(glow: Glow) -> Arc<ImageData> {
    LIGHTS.with(|lights| {
        let lights = &mut *lights.borrow_mut();
        if let Some((_, image)) = lights.iter().find(|(is, _)| *is == glow) {
            return Arc::clone(image);
        }
        let middle = (LIGHT_SPRITE - 1) as f32 / 2.;
        let [r, g, b] = glow.color.map(|v| (v * 255.).round() as u8);
        let most = glow.alpha(1.).max(f32::EPSILON);
        let data = (0..LIGHT_SPRITE * LIGHT_SPRITE)
            .flat_map(|i| {
                let x = (i % LIGHT_SPRITE) as f32 - middle;
                let y = (i / LIGHT_SPRITE) as f32 - middle;
                let alpha = glow.alpha(falloff(x.hypot(y) / middle)) / most;
                [r, g, b, (alpha * 255.).round() as u8]
            })
            .collect();
        let image = Arc::new(ImageData::with_data(ImageDataType::new_single_frame(
            LIGHT_SPRITE as u32,
            LIGHT_SPRITE as u32,
            data,
        )));
        // The themes that were used, two each
        if lights.len() >= 8 {
            lights.remove(0);
        }
        lights.push((glow, Arc::clone(&image)));
        image
    })
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn the_light_looks_the_same_with_linear_light() {
        let glow = Glow {
            color: [1.; 3],
            strength: 0.17,
            on: [0.08; 3],
            linear_light: false,
        };
        let other = Glow {
            linear_light: true,
            ..glow
        };
        for f in [0.1, 0.5, 1.] {
            let looks = mix(glow.on, glow.color, glow.alpha(f));
            let alpha = other.alpha(f);
            let light = |v: Rgb| linear(v).0;
            let mixed = light(glow.on) + (1. - light(glow.on)) * alpha;
            assert!((light(looks) - mixed).abs() < 0.001, "{f}");
        }
    }

    #[test]
    fn dark_colors_stay_as_they_are() {
        let color = [20, 23, 41].map(|v| v as f32 / 255.);
        for (was, is) in color.iter().zip(rgb(linear(color))) {
            assert!((was - is).abs() < 0.001, "{was} {is}");
        }
    }

    fn screen(x: isize, y: isize, w: isize, h: isize) -> ScreenRect {
        euclid::rect(x, y, w, h)
    }

    /// Red on the left half, blue on the right one
    fn halves(width: u32, height: u32) -> image::RgbImage {
        image::RgbImage::from_fn(width, height, |x, _| {
            image::Rgb(if x < width / 2 {
                [255, 0, 0]
            } else {
                [0, 0, 255]
            })
        })
    }

    fn pasted(fit: WallpaperFit, at: ScreenRect, all: ScreenRect, w: usize, h: usize) -> Vec<Rgb> {
        let mut pixels = vec![[0., 1., 0.]; w * h];
        paste(&halves(200, 100), fit, &at, &all, w, h, &mut pixels);
        pixels
    }

    const RED: Rgb = [1., 0., 0.];
    const GREEN: Rgb = [0., 1., 0.];
    const BLUE: Rgb = [0., 0., 1.];

    #[test]
    fn the_wallpaper_is_where_windows_puts_it() {
        let at = screen(0, 0, 160, 160);
        // As tall as the screen, cut on both sides
        let fill = pasted(WallpaperFit::Fill, at, at, 10, 10);
        assert_eq!((fill[0], fill[9]), (RED, BLUE));
        // As wide, with the color above and below
        let fit = pasted(WallpaperFit::Fit, at, at, 10, 10);
        assert_eq!(
            (fit[0], fit[50], fit[59], fit[99]),
            (GREEN, RED, BLUE, GREEN)
        );
        // Over two screens each shows its half
        let all = screen(-160, 0, 320, 160);
        let right = pasted(WallpaperFit::Span, at, all, 10, 10);
        let left = pasted(WallpaperFit::Span, screen(-160, 0, 160, 160), all, 10, 10);
        assert!(right.iter().all(|&p| p == BLUE) && left.iter().all(|&p| p == RED));
    }

    #[test]
    fn blurred_it_goes_over_slowly() {
        let mut pixels = pasted(
            WallpaperFit::Stretch,
            screen(0, 0, 640, 320),
            screen(0, 0, 640, 320),
            40,
            20,
        );
        blur(&mut pixels, 40, 20, 2);
        let reds: Vec<f32> = pixels[..40].iter().map(|p| p[0]).collect();
        assert!(reds.windows(2).all(|w| w[1] <= w[0] + 0.001), "{reds:?}");
        assert!(reds[0] > 0.99 && reds[39] < 0.01 && (0.3..0.7).contains(&reds[20]));
    }

    #[test]
    fn it_never_gets_too_bright_or_too_dark() {
        assert!(luma(toned([1.; 3], true)) < 0.55);
        assert!(luma(toned([0.; 3], false)) > 0.45);
        // What suits the theme anyway stays about the same
        assert!((luma(toned([0.1; 3], true)) - 0.1).abs() < 0.02);
    }
}
