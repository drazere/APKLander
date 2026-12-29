// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws title bars and window shadows, for desktops that leave that to the apps. Looks like GNOME's own.
//!
//! Positions are in the compositor's units, from the top left corner of the app. The title bar is above that.

use std::thread::JoinHandle;

use cosmic_text::{
    Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight, Wrap,
    fontdb::FaceInfo,
};

/// The height of a title bar.
pub const BAR: i32 = 38;
/// How far the shadow reaches.
pub const SHADOW: i32 = 20;

const CORNER_RADIUS: f32 = 12.0;
const BUTTON_WIDTH: f32 = 34.0;
const BUTTON_RADIUS: f32 = 12.0;
/// Between the buttons and the title.
const TITLE_MARGIN: f32 = 8.0;
/// A title that is too long fades out over this distance.
const FADE: f32 = 20.0;
/// In points, if the desktop doesn't say.
const FONT_SIZE: f32 = 11.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Maximize,
    Close,
}

/// Which buttons are on the left and on the right, from left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buttons {
    left: Vec<Button>,
    right: Vec<Button>,
}

impl Default for Buttons {
    fn default() -> Self {
        Self { left: Vec::new(), right: vec![Button::Minimize, Button::Maximize, Button::Close] }
    }
}

impl Buttons {
    /// Reads GNOME's setting, for example "appmenu:minimize,close".
    pub fn parse(layout: &str) -> Self {
        let side = |names: &str| {
            let button = |name: &str| match name.trim() {
                "minimize" => Some(Button::Minimize),
                "maximize" => Some(Button::Maximize),
                "close" => Some(Button::Close),
                _ => None,
            };
            names.split(',').filter_map(button).collect()
        };
        let (left, right) = layout.split_once(':').unwrap_or((layout, ""));
        Self { left: side(left), right: side(right) }
    }

    /// Every button with the middle of it, in a title bar of this width.
    fn places(&self, width: f32) -> impl Iterator<Item = (Button, f32)> {
        let middle = |index: usize| BAR as f32 / 2.0 + index as f32 * BUTTON_WIDTH;
        let left = self.left.iter().enumerate().map(move |(index, button)| (*button, middle(index)));
        let right = self.right.iter().rev().enumerate();
        left.chain(right.map(move |(index, button)| (*button, width - middle(index))))
    }

    /// The button at this place in the title bar.
    pub fn at(&self, x: f64, width: i32) -> Option<Button> {
        let near = |(_, middle): &(Button, f32)| (x as f32 - middle).abs() <= BUTTON_WIDTH / 2.0;
        self.places(width as f32).find(near).map(|(button, _)| button)
    }

    /// Where the title can be.
    fn title_space(&self, width: f32) -> (f32, f32) {
        let used = |buttons: &[Button]| match buttons.len() {
            0 => TITLE_MARGIN,
            count => BAR as f32 / 2.0 + (count as f32 - 0.5) * BUTTON_WIDTH + TITLE_MARGIN,
        };
        (used(&self.left), width - used(&self.right))
    }
}

/// What a window and its shadow look like from outside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Of the app, without the title bar.
    pub size: (i32, i32),
    pub scale: f64,
    pub rounded: bool,
    pub active: bool,
}

/// The rest of what is needed for a title bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub title: String,
    pub dark: bool,
    pub maximized: bool,
    pub buttons: Buttons,
    pub hovered: Option<Button>,
    pub pressed: Option<Button>,
}

/// A part of the picture around the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Pixels in the format ARGB8888, multiplied with their alpha.
pub struct Picture {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// Red, green, blue and alpha, from 0 to 1. Not multiplied with alpha.
type Rgba = [f32; 4];

impl Picture {
    fn new(area: Area, scale: f64) -> Self {
        let physical = |size: i32| (f64::from(size) * scale).round().max(1.0) as i32;
        let (width, height) = (physical(area.width), physical(area.height));
        Self { width, height, pixels: vec![0; width as usize * height as usize * 4] }
    }

    fn blend(&mut self, x: i32, y: i32, [red, green, blue, alpha]: Rgba) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || alpha <= 0.0 {
            return;
        }
        let start = (y as usize * self.width as usize + x as usize) * 4;
        let pixel = &mut self.pixels[start..start + 4];
        for (below, above) in pixel.iter_mut().zip([blue, green, red, 1.0]) {
            *below = (above * alpha * 255.0 + f32::from(*below) * (1.0 - alpha)).round() as u8;
        }
    }
}

fn gray(value: u8, alpha: f32) -> Rgba {
    let value = f32::from(value) / 255.0;
    [value, value, value, alpha]
}

/// How far a point is outside the window with its title bar. Negative inside.
fn distance(shape: &Shape, x: f32, y: f32) -> f32 {
    let (width, height) = (shape.size.0 as f32, shape.size.1 as f32);
    let top = -BAR as f32;
    // Only the upper corners are round, because the app fills the lower ones.
    let radius = if shape.rounded && y < top + CORNER_RADIUS { CORNER_RADIUS } else { 0.0 };
    let across = (radius - x).max(x - (width - radius));
    let down = (top + radius - y).max(y - height);
    across.max(0.0).hypot(down.max(0.0)) + across.max(down).min(0.0) - radius
}

/// Draws the shadow in one part of the picture around the app.
pub fn shadow(shape: &Shape, area: Area) -> Picture {
    let mut picture = Picture::new(area, shape.scale);
    let scale = shape.scale as f32;
    let strength = if shape.active { 0.32 } else { 0.18 };
    for row in 0..picture.height {
        let y = area.y as f32 + (row as f32 + 0.5) / scale;
        for column in 0..picture.width {
            let x = area.x as f32 + (column as f32 + 0.5) / scale;
            // It lies a bit lower than the window.
            let far = distance(shape, x, y - 2.0).max(0.0) / (SHADOW as f32 - 2.0);
            // A thin line keeps windows apart that have the same color.
            let line = if distance(shape, x, y) < 1.0 { 0.08 } else { 0.0 };
            picture.blend(column, row, gray(0, strength * (1.0 - far).max(0.0).powi(3) + line));
        }
    }
    picture
}

/// The lines of a symbol, from the middle of its button.
fn symbol(button: Button, maximized: bool) -> &'static [[f32; 4]] {
    match button {
        Button::Minimize => &[[-4.0, 4.0, 4.0, 4.0]],
        Button::Maximize if maximized => &[
            [-4.0, -1.5, 1.5, -1.5],
            [1.5, -1.5, 1.5, 4.0],
            [1.5, 4.0, -4.0, 4.0],
            [-4.0, 4.0, -4.0, -1.5],
            [-1.5, -4.0, 4.0, -4.0],
            [4.0, -4.0, 4.0, 1.5],
        ],
        Button::Maximize => {
            &[[-4.0, -4.0, 4.0, -4.0], [4.0, -4.0, 4.0, 4.0], [4.0, 4.0, -4.0, 4.0], [-4.0, 4.0, -4.0, -4.0]]
        }
        Button::Close => &[[-3.8, -3.8, 3.8, 3.8], [3.8, -3.8, -3.8, 3.8]],
    }
}

fn distance_to_line([x1, y1, x2, y2]: [f32; 4], x: f32, y: f32) -> f32 {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let along = (((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - x1 - along * dx).hypot(y - y1 - along * dy)
}

/// Finds and draws letters.
pub struct Painter {
    fonts: Fonts,
    cache: SwashCache,
    family: String,
    /// In the compositor's units.
    size: f32,
}

enum Fonts {
    /// Looking through every font can take a moment, so that happens in another thread.
    Loading(JoinHandle<FontSystem>),
    Ready(Box<FontSystem>),
    Missing,
}

impl Painter {
    pub fn new() -> Self {
        let fonts = Fonts::Loading(std::thread::spawn(FontSystem::new));
        let mut painter = Self { fonts, cache: SwashCache::new(), family: String::new(), size: 0.0 };
        painter.set_font("");
        painter
    }

    /// Takes GNOME's setting, for example "Adwaita Sans 11".
    pub fn set_font(&mut self, font: &str) {
        let (family, points) = split_font(font);
        self.family = family.to_string();
        // A point is 1/72 inch, and an inch is 96 units.
        self.size = points.clamp(6.0, 18.0) * 96.0 / 72.0;
    }

    /// Draws the title bar and the shadow above it.
    pub fn bar(&mut self, shape: &Shape, bar: &Bar, area: Area) -> Picture {
        let mut picture = shadow(shape, area);
        let scale = shape.scale as f32;
        let foreground = if bar.dark { 255 } else { 0 };
        let background = match (bar.dark, shape.active) {
            (true, true) => 0x2E,
            (true, false) => 0x24,
            (false, true) => 0xFF,
            (false, false) => 0xF6,
        };
        let strength = if shape.active { 0.85 } else { 0.45 };
        let places: Vec<_> = bar.buttons.places(shape.size.0 as f32).collect();
        for row in 0..picture.height {
            let y = area.y as f32 + (row as f32 + 0.5) / scale;
            for column in 0..picture.width {
                let x = area.x as f32 + (column as f32 + 0.5) / scale;
                let coverage = |distance: f32| (0.5 - distance * scale).clamp(0.0, 1.0);
                picture.blend(column, row, gray(background, coverage(distance(shape, x, y))));

                let y = y + BAR as f32 / 2.0;
                let near = |(_, middle): &&(Button, f32)| (x - middle).abs() < BUTTON_WIDTH / 2.0;
                let Some(&(button, middle)) = places.iter().find(near) else {
                    continue;
                };
                let x = x - middle;
                let highlight = match () {
                    _ if bar.pressed == Some(button) => 0.3,
                    _ if bar.hovered == Some(button) => 0.15,
                    _ if shape.active => 0.1,
                    _ => 0.05,
                };
                let circle = coverage(x.hypot(y) - BUTTON_RADIUS);
                picture.blend(column, row, gray(foreground, highlight * circle));
                let lines = symbol(button, bar.maximized).iter();
                let nearest = lines.map(|line| distance_to_line(*line, x, y)).fold(f32::MAX, f32::min);
                picture.blend(column, row, gray(foreground, strength * coverage(nearest - 0.8)));
            }
        }
        self.title(&mut picture, shape, bar, area, gray(foreground, strength));
        picture
    }

    fn title(&mut self, picture: &mut Picture, shape: &Shape, bar: &Bar, area: Area, color: Rgba) {
        if let Fonts::Loading(_) = self.fonts
            && let Fonts::Loading(thread) = std::mem::replace(&mut self.fonts, Fonts::Missing)
            && let Ok(fonts) = thread.join()
        {
            self.fonts = Fonts::Ready(Box::new(fonts));
        }
        let Fonts::Ready(fonts) = &mut self.fonts else { return };
        // Without any font there is nothing to draw with.
        if fonts.db().is_empty() {
            return;
        }
        add_bold(fonts, &self.family);
        let scale = shape.scale as f32;
        let family = if self.family.is_empty() { Family::SansSerif } else { Family::Name(&self.family) };
        let attributes = Attrs::new().family(family).weight(Weight::BOLD);
        let mut text = Buffer::new(fonts, Metrics::new(self.size * scale, BAR as f32 * scale));
        text.set_wrap(fonts, Wrap::None);
        // The name comes from the app.
        let title: String = bar.title.chars().filter(|c| !c.is_control()).take(200).collect();
        text.set_text(fonts, &title, &attributes, Shaping::Advanced, Some(Align::Left));
        text.shape_until_scroll(fonts, false);
        let width = text.layout_runs().map(|run| run.line_w).fold(0.0, f32::max);

        let (start, end) = bar.buttons.title_space(shape.size.0 as f32);
        let left = title_start(shape.size.0 as f32, width / scale, start, end);
        let physical = |position: f32, start: i32| ((position - start as f32) * scale).round() as i32;
        let (left, end) = (physical(left, area.x), physical(end, area.x) as f32);
        let top = physical(-BAR as f32, area.y);
        let is_cut = left as f32 + width > end;
        let [red, green, blue, strength] = color;
        text.draw(fonts, &mut self.cache, Color::rgb(0, 0, 0), |x, y, width, height, glyph| {
            for (x, y) in (y..y + height as i32).flat_map(|y| (x..x + width as i32).map(move |x| (x, y))) {
                let room =
                    if is_cut { ((end - (left + x) as f32) / (FADE * scale)).clamp(0.0, 1.0) } else { 1.0 };
                let alpha = f32::from(glyph.a()) / 255.0 * strength * room;
                // Emoji have their own colors.
                let own = [glyph.r(), glyph.g(), glyph.b()];
                let [red, green, blue] = match own {
                    [0, 0, 0] => [red, green, blue],
                    own => own.map(|part| f32::from(part) / 255.0),
                };
                picture.blend(left + x, top + y, [red, green, blue, alpha]);
            }
        });
    }
}

/// Fonts that can have any weight, such as GNOME's own, only say that they are regular. Without a bold one, another
/// family would be used.
fn add_bold(fonts: &mut FontSystem, family: &str) {
    let is_upright = |face: &&FaceInfo| {
        face.style == Style::Normal && face.families.iter().any(|(name, _)| name.eq_ignore_ascii_case(family))
    };
    let faces = || fonts.db().faces().filter(is_upright);
    if faces().any(|face| face.weight == Weight::BOLD) {
        return;
    }
    let heaviest = faces().filter(|face| face.weight < Weight::BOLD).max_by_key(|face| face.weight).cloned();
    if let Some(face) = heaviest {
        fonts.db_mut().push_face_info(FaceInfo { weight: Weight::BOLD, ..face });
    }
}

/// In the middle of the window, unless buttons are in the way.
fn title_start(window: f32, title: f32, start: f32, end: f32) -> f32 {
    ((window - title) / 2.0).min(end - title).max(start)
}

fn split_font(font: &str) -> (&str, f32) {
    let split = font.trim().rsplit_once(' ');
    match split.and_then(|(family, size)| Some((family, size.parse::<f32>().ok()?))) {
        Some((family, size)) => (family.trim_end_matches(','), size),
        None => (font.trim(), FONT_SIZE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: Shape = Shape { size: (400, 300), scale: 1.0, rounded: true, active: true };
    const TOP: Area = Area { x: -SHADOW, y: -BAR - SHADOW, width: 400 + 2 * SHADOW, height: BAR + SHADOW };

    fn alpha(picture: &Picture, x: i32, y: i32) -> u8 {
        picture.pixels[(y * picture.width + x) as usize * 4 + 3]
    }

    #[test]
    fn reads_the_button_layout() {
        use Button::*;
        let gnome = Buttons::parse("appmenu:close");
        assert_eq!(gnome, Buttons { left: vec![], right: vec![Close] });
        let left = Buttons::parse("close,minimize,maximize:");
        assert_eq!(left, Buttons { left: vec![Close, Minimize, Maximize], right: vec![] });
        assert_eq!(Buttons::parse(""), Buttons { left: vec![], right: vec![] });
    }

    #[test]
    fn finds_buttons() {
        let buttons = Buttons::parse("minimize:maximize,close");
        assert_eq!(buttons.at(19.0, 400), Some(Button::Minimize));
        assert_eq!(buttons.at(381.0, 400), Some(Button::Close));
        assert_eq!(buttons.at(347.0, 400), Some(Button::Maximize));
        assert_eq!(buttons.at(200.0, 400), None);
    }

    #[test]
    fn keeps_the_title_between_the_buttons() {
        assert_eq!(title_start(400.0, 100.0, 8.0, 300.0), 150.0);
        assert_eq!(title_start(400.0, 250.0, 8.0, 300.0), 50.0);
        assert_eq!(title_start(400.0, 900.0, 8.0, 300.0), 8.0);
    }

    #[test]
    fn reads_the_font() {
        assert_eq!(split_font("Adwaita Sans 11"), ("Adwaita Sans", 11.0));
        assert_eq!(split_font("Noto Sans, 10.5"), ("Noto Sans", 10.5));
        assert_eq!(split_font("Cantarell"), ("Cantarell", FONT_SIZE));
        assert_eq!(split_font(""), ("", FONT_SIZE));
    }

    #[test]
    fn draws_a_round_bar_with_a_shadow() {
        let bar = Bar {
            title: "Calculator \u{8a08}\u{7b97}\u{6a5f}".into(),
            dark: true,
            maximized: false,
            buttons: Buttons::default(),
            hovered: Some(Button::Close),
            pressed: None,
        };
        let mut painter = Painter::new();
        let picture = painter.bar(&SHAPE, &bar, TOP);
        assert_eq!((picture.width, picture.height), (440, 58));
        // The outer corner of the shadow, the cut off corner of the bar, and the bar.
        assert_eq!(alpha(&picture, 0, 0), 0);
        assert!((1..128).contains(&alpha(&picture, SHADOW, SHADOW)));
        assert_eq!(alpha(&picture, SHADOW + 200, SHADOW + 1), 255);
        // Without round corners, the bar reaches into them.
        let picture = painter.bar(&Shape { rounded: false, ..SHAPE }, &bar, TOP);
        assert_eq!(alpha(&picture, SHADOW, SHADOW), 255);
        // Larger screens get more pixels.
        let picture = painter.bar(&Shape { scale: 1.5, ..SHAPE }, &bar, TOP);
        assert_eq!((picture.width, picture.height), (660, 87));
    }

    #[test]
    fn shadow_ends_at_its_border() {
        let area = Area { x: 400, y: 0, width: SHADOW, height: 300 };
        let picture = shadow(&SHAPE, area);
        assert!(alpha(&picture, 0, 150) > alpha(&picture, 8, 150));
        assert_eq!(alpha(&picture, SHADOW - 1, 150), 0);
    }
}
