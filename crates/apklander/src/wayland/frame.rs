// SPDX-License-Identifier: GPL-3.0-or-later
//! The title bar and the edges of a window, for desktops that leave them to the apps, such as GNOME.
//!
//! They are four surfaces around the one of the app: one with the title bar and the shadow above it, and one for the
//! shadow on each other side. Dragging the shadow changes the size of the window.

use std::{os::fd::AsFd, time::Duration};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_compositor::WlCompositor,
        wl_region::WlRegion,
        wl_seat::WlSeat,
        wl_shm::{Format, WlShm},
        wl_subcompositor::WlSubcompositor,
        wl_subsurface::WlSubsurface,
        wl_surface::{self, WlSurface},
    },
};
use wayland_protocols::{
    wp::{
        cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as Cursor,
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    xdg::shell::client::xdg_toplevel::{self, ResizeEdge, XdgToplevel},
};

use crate::{
    files,
    wayland::{
        State,
        paint::{self, Area, BAR, Bar, Button, Buttons, Painter, Picture, SHADOW, Shape},
    },
    window::{Event, Style, WindowId},
};

/// How far from the window its edges can still be dragged. Further out, clicks go to what is behind it.
const GRIP: i32 = 10;
/// How close to a corner both edges are dragged.
const CORNER: f64 = 16.0;
/// The smallest app that still has room for the buttons.
const MIN_SIZE: (i32, i32) = (180, 100);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What is needed for title bars. Only there if the desktop doesn't draw them.
pub struct Frames {
    subcompositor: WlSubcompositor,
    painter: Painter,
    buttons: Buttons,
    dark: bool,
}

impl Frames {
    pub fn new(subcompositor: WlSubcompositor) -> Self {
        Self { subcompositor, painter: Painter::new(), buttons: Buttons::default(), dark: false }
    }

    pub fn set_style(&mut self, style: &Style) {
        self.dark = style.dark;
        self.buttons = style.buttons.as_deref().map(Buttons::parse).unwrap_or_default();
        self.painter.set_font(style.font.as_deref().unwrap_or_default());
    }
}

/// How the desktop shows a window right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowState {
    pub active: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Sides that touch the edge of the screen or another window: left, top, right, bottom.
    tiled: [bool; 4],
}

impl WindowState {
    pub fn parse(states: &[u8]) -> Self {
        let mut result = Self::default();
        for state in states.as_chunks::<4>().0 {
            match xdg_toplevel::State::try_from(u32::from_ne_bytes(*state)) {
                Ok(xdg_toplevel::State::Activated) => result.active = true,
                Ok(xdg_toplevel::State::Maximized) => result.maximized = true,
                Ok(xdg_toplevel::State::Fullscreen) => result.fullscreen = true,
                Ok(xdg_toplevel::State::TiledLeft) => result.tiled[0] = true,
                Ok(xdg_toplevel::State::TiledTop) => result.tiled[1] = true,
                Ok(xdg_toplevel::State::TiledRight) => result.tiled[2] = true,
                Ok(xdg_toplevel::State::TiledBottom) => result.tiled[3] = true,
                _ => {}
            }
        }
        result
    }

    /// Whether the desktop chose the size, so that it isn't the one to go back to.
    pub fn is_fitted(&self) -> bool {
        self.maximized || self.fullscreen || self.tiled.contains(&true)
    }

    pub fn bar(&self) -> i32 {
        if self.fullscreen { 0 } else { BAR }
    }

    /// The width of the shadow on the left, top, right and bottom.
    fn shadows(&self) -> [i32; 4] {
        let hidden = self.maximized || self.fullscreen;
        self.tiled.map(|tiled| if hidden || tiled { 0 } else { SHADOW })
    }
}

/// The surfaces around an app: above, left, right and below.
fn areas((width, height): (i32, i32), state: &WindowState) -> [Area; 4] {
    let [left, top, right, bottom] = state.shadows();
    let bar = state.bar();
    [
        Area { x: -left, y: -bar - top, width: left + width + right, height: top + bar },
        Area { x: -left, y: 0, width: left, height },
        Area { x: width, y: 0, width: right, height },
        Area { x: -left, y: height, width: left + width + right, height: bottom },
    ]
}

/// What the mouse or a finger is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Title,
    Button(Button),
    Edge(ResizeEdge),
}

impl Zone {
    fn find(x: f64, y: f64, (width, height): (i32, i32), buttons: &Buttons) -> Self {
        let (right, top, bottom) = (f64::from(width), -f64::from(BAR), f64::from(height));
        if (0.0..right).contains(&x) && (top..bottom).contains(&y) {
            return buttons.at(x, width).map_or(Self::Title, Self::Button);
        }
        let across = (x < CORNER, x >= right - CORNER);
        let down = (y < top + CORNER, y >= bottom - CORNER);
        Self::Edge(match (across, down) {
            ((true, _), (true, _)) => ResizeEdge::TopLeft,
            ((_, true), (true, _)) => ResizeEdge::TopRight,
            ((true, _), (_, true)) => ResizeEdge::BottomLeft,
            ((_, true), (_, true)) => ResizeEdge::BottomRight,
            ((true, _), _) => ResizeEdge::Left,
            ((_, true), _) => ResizeEdge::Right,
            (_, (true, _)) => ResizeEdge::Top,
            _ => ResizeEdge::Bottom,
        })
    }

    pub fn cursor(self) -> Cursor {
        match self {
            Self::Edge(ResizeEdge::Top) => Cursor::NResize,
            Self::Edge(ResizeEdge::Bottom) => Cursor::SResize,
            Self::Edge(ResizeEdge::Left) => Cursor::WResize,
            Self::Edge(ResizeEdge::Right) => Cursor::EResize,
            Self::Edge(ResizeEdge::TopLeft) => Cursor::NwResize,
            Self::Edge(ResizeEdge::TopRight) => Cursor::NeResize,
            Self::Edge(ResizeEdge::BottomLeft) => Cursor::SwResize,
            Self::Edge(ResizeEdge::BottomRight) => Cursor::SeResize,
            _ => Cursor::Default,
        }
    }
}

/// Belongs to each surface around an app.
#[derive(Debug, Clone, Copy)]
pub struct PieceOf {
    pub window: WindowId,
    index: usize,
}

struct Piece {
    surface: WlSurface,
    subsurface: WlSubsurface,
    viewport: WpViewport,
}

impl Piece {
    fn place(&self, area: Area, size: (i32, i32), compositor: &WlCompositor, qh: &QueueHandle<State>) {
        self.subsurface.set_position(area.x, area.y);
        // The outer part of the shadow only looks like it belongs to the window.
        let region = compositor.create_region(qh, ());
        let (width, height) = (size.0 + 2 * GRIP, size.1 + BAR + 2 * GRIP);
        region.add(-GRIP - area.x, -BAR - GRIP - area.y, width, height);
        self.surface.set_input_region(Some(&region));
        region.destroy();
    }

    fn show(&self, picture: Option<Picture>, area: Area, shm: &WlShm, qh: &QueueHandle<State>) {
        let buffer = picture.and_then(|picture| {
            let file = match files::in_memory(&picture.pixels) {
                Ok(file) => file,
                Err(error) => {
                    eprintln!("apklander: can't draw a title bar: {error}");
                    return None;
                }
            };
            let Picture { width, height, pixels } = picture;
            let pool = shm.create_pool(file.as_fd(), pixels.len() as i32, qh, ());
            let buffer = pool.create_buffer(0, width, height, width * 4, Format::Argb8888, qh, Drawn);
            pool.destroy();
            Some(buffer)
        });
        if buffer.is_some() {
            self.viewport.set_destination(area.width, area.height);
        }
        self.surface.attach(buffer.as_ref(), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
    }
}

/// A buffer that is only shown once.
struct Drawn;

/// What is around one app.
pub struct Frame {
    pieces: [Piece; 4],
    title: String,
    pub state: WindowState,
    pub hovered: Option<Button>,
    pub pressed: Option<Button>,
    /// What the surfaces show.
    shown: Option<(Shape, WindowState, Bar)>,
}

impl Frame {
    pub fn new(
        frames: &Frames,
        compositor: &WlCompositor,
        viewporter: &WpViewporter,
        (window, parent, toplevel): (WindowId, &WlSurface, &XdgToplevel),
        title: &str,
        qh: &QueueHandle<State>,
    ) -> Self {
        toplevel.set_min_size(MIN_SIZE.0, MIN_SIZE.1 + BAR);
        let pieces = std::array::from_fn(|index| {
            let surface = compositor.create_surface(qh, PieceOf { window, index });
            Piece {
                subsurface: frames.subcompositor.get_subsurface(&surface, parent, qh, ()),
                viewport: viewporter.get_viewport(&surface, qh, ()),
                surface,
            }
        });
        let state = WindowState::default();
        Self { pieces, title: title.into(), state, hovered: None, pressed: None, shown: None }
    }

    pub fn set_title(&mut self, title: &str) {
        self.title = title.into();
    }

    /// Draws what has changed. It appears together with the app's next commit. Returns whether there was anything.
    pub fn draw(
        &mut self,
        frames: &mut Frames,
        (compositor, shm): (&WlCompositor, &WlShm),
        size: (i32, i32),
        scale: f64,
        qh: &QueueHandle<State>,
    ) -> bool {
        let rounded = !self.state.is_fitted();
        let shape = Shape { size, scale, rounded, active: self.state.active };
        let bar = Bar {
            title: self.title.clone(),
            dark: frames.dark,
            maximized: self.state.maximized,
            buttons: frames.buttons.clone(),
            hovered: self.hovered,
            pressed: self.pressed,
        };
        let wanted = (shape, self.state, bar);
        if self.shown.as_ref() == Some(&wanted) {
            return false;
        }
        let only_bar = self.shown.as_ref().is_some_and(|shown| (shown.0, shown.1) == (wanted.0, wanted.1));
        for (index, area) in areas(size, &self.state).into_iter().enumerate() {
            if only_bar && index > 0 {
                break;
            }
            let picture = match index {
                _ if area.width <= 0 || area.height <= 0 => None,
                0 => Some(frames.painter.bar(&shape, &wanted.2, area)),
                _ => Some(paint::shadow(&shape, area)),
            };
            self.pieces[index].place(area, size, compositor, qh);
            self.pieces[index].show(picture, area, shm, qh);
        }
        self.shown = Some(wanted);
        true
    }

    /// Turns a position on one of the surfaces into one from the top left corner of the app.
    pub fn position(&self, piece: PieceOf, x: f64, y: f64, size: (i32, i32)) -> (f64, f64) {
        let area = areas(size, &self.state)[piece.index];
        (x + f64::from(area.x), y + f64::from(area.y))
    }

    pub fn zone(&self, frames: &Frames, (x, y): (f64, f64), size: (i32, i32)) -> Zone {
        Zone::find(x, y, size, &frames.buttons)
    }

    pub fn destroy(self) {
        for piece in self.pieces {
            piece.viewport.destroy();
            piece.subsurface.destroy();
            piece.surface.destroy();
        }
    }
}

/// The mouse on a title bar or an edge.
#[derive(Debug, Clone, Copy)]
pub struct FramePointer {
    piece: PieceOf,
    /// From the top left corner of the app.
    position: (f64, f64),
    zone: Zone,
    /// The cursor can only be changed with it.
    serial: u32,
}

/// The last click on a title, to notice a second one. The time is the compositor's.
pub type TitleClick = (WindowId, Duration);

impl State {
    /// The mouse is on a title bar or an edge now. Returns how it should look there, if that has changed.
    pub fn frame_entered(&mut self, piece: PieceOf, x: f64, y: f64, serial: u32) -> Option<Cursor> {
        let zone = Zone::Title;
        self.input.frame = Some(FramePointer { piece, position: (0.0, 0.0), zone, serial });
        self.frame_pointed(x, y);
        self.input.frame.map(|pointer| pointer.zone.cursor())
    }

    /// The mouse has moved there. Returns the new cursor and what is needed to set it, if it's another one.
    pub fn frame_pointed(&mut self, x: f64, y: f64) -> Option<(u32, Cursor)> {
        let pointer = self.input.frame.as_mut()?;
        let window = self.windows.get_mut(&pointer.piece.window)?;
        let (frame, frames) = (window.frame.as_mut()?, self.frames.as_ref()?);
        let before = pointer.zone.cursor();
        pointer.position = frame.position(pointer.piece, x, y, window.size);
        pointer.zone = frame.zone(frames, pointer.position, window.size);
        frame.hovered = if let Zone::Button(button) = pointer.zone { Some(button) } else { None };
        let (id, cursor, serial) = (pointer.piece.window, pointer.zone.cursor(), pointer.serial);
        self.redraw(id);
        (cursor != before).then_some((serial, cursor))
    }

    pub fn frame_left(&mut self) {
        if let Some(pointer) = self.input.frame.take() {
            self.release_button(pointer.piece.window);
        }
    }

    fn release_button(&mut self, id: WindowId) {
        if let Some(frame) = self.windows.get_mut(&id).and_then(|window| window.frame.as_mut()) {
            (frame.hovered, frame.pressed) = (None, None);
            self.redraw(id);
        }
    }

    /// The left mouse button was pressed or released on a title bar or an edge.
    pub fn frame_clicked(&mut self, seat: &WlSeat, serial: u32, time: u32, pressed: bool) {
        let Some(FramePointer { piece, zone, .. }) = self.input.frame else {
            return;
        };
        let id = piece.window;
        if pressed {
            self.frame_pressed(id, zone, seat, serial, time);
        } else if let Some(frame) = self.windows.get_mut(&id).and_then(|window| window.frame.as_mut())
            && let Some(button) = frame.pressed.take()
        {
            self.redraw(id);
            if zone == Zone::Button(button) {
                self.use_button(id, button);
            }
        }
    }

    pub fn frame_menu(&mut self, seat: &WlSeat, serial: u32) {
        if let Some(FramePointer { piece, zone: Zone::Title, position: (x, y), .. }) = self.input.frame
            && let Some(window) = self.windows.get(&piece.window)
        {
            window.toplevel.show_window_menu(seat, serial, x as i32, y as i32);
        }
    }

    fn frame_pressed(&mut self, id: WindowId, zone: Zone, seat: &WlSeat, serial: u32, time: u32) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        let last = self.input.title_click.take();
        match zone {
            Zone::Edge(edge) => window.toplevel.resize(seat, serial, edge),
            Zone::Button(button) => {
                if let Some(frame) = &mut window.frame {
                    frame.pressed = Some(button);
                }
                self.redraw(id);
            }
            Zone::Title => {
                let time = Duration::from_millis(time.into());
                let is_second = |(other, before): TitleClick| {
                    other == id && time.checked_sub(before).is_some_and(|passed| passed < DOUBLE_CLICK)
                };
                if last.is_some_and(is_second) {
                    self.use_button(id, Button::Maximize);
                } else {
                    window.toplevel._move(seat, serial);
                    self.input.title_click = Some((id, time));
                }
            }
        }
    }

    fn use_button(&mut self, id: WindowId, button: Button) {
        let Some(window) = self.windows.get(&id) else {
            return;
        };
        let is_maximized = window.frame.as_ref().is_some_and(|frame| frame.state.maximized);
        match button {
            Button::Minimize => window.toplevel.set_minimized(),
            Button::Maximize if is_maximized => window.toplevel.unset_maximized(),
            Button::Maximize => window.toplevel.set_maximized(),
            Button::Close => self.events.push(Event::CloseRequested { window: id }),
        }
    }

    fn touched_zone(&self, piece: PieceOf, x: f64, y: f64) -> Option<Zone> {
        let window = self.windows.get(&piece.window)?;
        let frame = window.frame.as_ref()?;
        Some(frame.zone(self.frames.as_ref()?, frame.position(piece, x, y, window.size), window.size))
    }

    pub fn frame_touched(
        &mut self,
        piece: PieceOf,
        finger: i32,
        (x, y): (f64, f64),
        seat: &WlSeat,
        time: u32,
    ) {
        if let Some(zone) = self.touched_zone(piece, x, y) {
            if let Zone::Button(button) = zone {
                self.input.frame_touch = Some((finger, piece, button));
            }
            self.frame_pressed(piece.window, zone, seat, self.input.serial, time);
        }
    }

    /// Returns false if this finger isn't on a button of a title bar.
    pub fn frame_touch_moved(&mut self, finger: i32, x: f64, y: f64) -> bool {
        let Some((_, piece, button)) = self.input.frame_touch.filter(|touch| touch.0 == finger) else {
            return false;
        };
        if self.touched_zone(piece, x, y) != Some(Zone::Button(button)) {
            self.frame_touch_ended(finger, false);
        }
        true
    }

    /// Returns false if this finger isn't on a button of a title bar.
    pub fn frame_touch_ended(&mut self, finger: i32, lifted: bool) -> bool {
        let Some((_, piece, button)) = self.input.frame_touch.take_if(|touch| touch.0 == finger) else {
            return false;
        };
        self.release_button(piece.window);
        if lifted {
            self.use_button(piece.window, button);
        }
        true
    }

    pub fn frame_touch_cancelled(&mut self) {
        if let Some((finger, ..)) = self.input.frame_touch {
            self.frame_touch_ended(finger, false);
        }
    }
}

impl Dispatch<WlSurface, PieceOf> for State {
    fn event(
        _: &mut Self,
        _: &WlSurface,
        _: wl_surface::Event,
        _: &PieceOf,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlBuffer, Drawn> for State {
    fn event(
        _: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        _: &Drawn,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            buffer.destroy();
        }
    }
}

delegate_noop!(State: WlSubcompositor);
delegate_noop!(State: WlSubsurface);
delegate_noop!(State: WlRegion);

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (i32, i32) = (400, 300);

    fn states(states: &[xdg_toplevel::State]) -> WindowState {
        let bytes: Vec<u8> = states.iter().flat_map(|state| u32::from(*state).to_ne_bytes()).collect();
        WindowState::parse(&bytes)
    }

    #[test]
    fn finds_what_the_mouse_is_on() {
        let zone = |x, y| Zone::find(x, y, SIZE, &Buttons::parse(":close"));
        assert_eq!(zone(200.0, -20.0), Zone::Title);
        assert_eq!(zone(381.0, -20.0), Zone::Button(Button::Close));
        assert_eq!(zone(200.0, -40.0), Zone::Edge(ResizeEdge::Top));
        assert_eq!(zone(-3.0, 100.0), Zone::Edge(ResizeEdge::Left));
        assert_eq!(zone(-3.0, -30.0), Zone::Edge(ResizeEdge::TopLeft));
        assert_eq!(zone(395.0, 303.0), Zone::Edge(ResizeEdge::BottomRight));
        assert_eq!(zone(200.0, 303.0), Zone::Edge(ResizeEdge::Bottom));
        assert_eq!(zone(403.0, 100.0), Zone::Edge(ResizeEdge::Right));
    }

    #[test]
    fn surrounds_the_app() {
        let [above, left, right, below] = areas(SIZE, &states(&[]));
        assert_eq!(
            above,
            Area { x: -SHADOW, y: -BAR - SHADOW, width: 400 + 2 * SHADOW, height: BAR + SHADOW }
        );
        assert_eq!(left, Area { x: -SHADOW, y: 0, width: SHADOW, height: 300 });
        assert_eq!(right, Area { x: 400, y: 0, width: SHADOW, height: 300 });
        assert_eq!(below, Area { x: -SHADOW, y: 300, width: 400 + 2 * SHADOW, height: SHADOW });
    }

    #[test]
    fn has_no_shadow_where_the_window_touches_something() {
        use xdg_toplevel::State::*;
        let maximized = states(&[Maximized, Activated]);
        assert!(maximized.active && maximized.is_fitted());
        assert_eq!(areas(SIZE, &maximized)[0], Area { x: 0, y: -BAR, width: 400, height: BAR });
        // On the left half of the screen, only the right side is free.
        assert_eq!(states(&[TiledLeft, TiledTop, TiledBottom]).shadows(), [0, 0, SHADOW, 0]);
        let fullscreen = states(&[Fullscreen]);
        assert_eq!((fullscreen.bar(), areas(SIZE, &fullscreen)[0].height), (0, 0));
    }
}
