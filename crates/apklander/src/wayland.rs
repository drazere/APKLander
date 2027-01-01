// SPDX-License-Identifier: GPL-3.0-or-later
//! The Wayland window backend.

mod clipboard;
mod frame;
mod paint;

use std::{
    collections::HashMap,
    fs::File,
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::fs::FileExt,
    },
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::WaylandError,
    delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_data_device::WlDataDevice,
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::{self, WlSurface},
        wl_touch::{self, WlTouch},
    },
};
use wayland_protocols::{
    wp::{
        cursor_shape::v1::client::{
            wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
            wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
        },
        fractional_scale::v1::client::{
            wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            wp_fractional_scale_v1::{self, WpFractionalScaleV1},
        },
        linux_dmabuf::zv1::client::{
            zwp_linux_buffer_params_v1::{Flags, ZwpLinuxBufferParamsV1},
            zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        },
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    xdg::{
        activation::v1::client::{
            xdg_activation_token_v1::{self, XdgActivationTokenV1},
            xdg_activation_v1::XdgActivationV1,
        },
        decoration::zv1::client::{
            zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
            zxdg_toplevel_decoration_v1::{Mode, ZxdgToplevelDecorationV1},
        },
        shell::client::{
            xdg_surface::{self, XdgSurface},
            xdg_toplevel::{self, XdgToplevel},
            xdg_wm_base::{self, XdgWmBase},
        },
    },
};

use crate::{
    Result, files,
    keyboard::Keyboard,
    wayland::{
        clipboard::Clipboard,
        frame::{Frame, FramePointer, Frames, PieceOf, TitleClick, WindowState},
        paint::Button,
    },
    window::{Backend, Buffer, BufferId, Clip, Event, KeyAction, Style, TouchPhase, WindowId},
};

/// Used when the compositor leaves the size to us. Shaped like a phone.
const DEFAULT_SIZE: (i32, i32) = (450, 800);

/// Linux input event codes.
const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;

/// What a window shows until the app does. Similar to what Android uses.
const EMPTY_LIGHT: u32 = 0xFFFA_FAFA;
const EMPTY_DARK: u32 = 0xFF12_1212;

pub struct Wayland {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
}

struct State {
    queue: QueueHandle<State>,
    globals: Globals,
    /// Only there if the desktop leaves title bars to us.
    frames: Option<Frames>,
    windows: HashMap<WindowId, Window>,
    seats: Vec<Seat>,
    input: Input,
    clipboard: Clipboard,
    events: Vec<Event>,
}

struct Globals {
    compositor: WlCompositor,
    shm: WlShm,
    shell: XdgWmBase,
    dmabuf: ZwpLinuxDmabufV1,
    viewporter: WpViewporter,
    fractional_scale: Option<WpFractionalScaleManagerV1>,
    decorations: Option<ZxdgDecorationManagerV1>,
    cursor_shape: Option<WpCursorShapeManagerV1>,
    activation: Option<XdgActivationV1>,
}

struct Window {
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    viewport: WpViewport,
    fractional_scale: Option<WpFractionalScaleV1>,
    decoration: Option<ZxdgToplevelDecorationV1>,
    frame: Option<Frame>,
    state: WindowState,
    /// Of the app, without a title bar. In the compositor's units. Takes effect with the next `xdg_surface.configure`.
    size: (i32, i32),
    /// The size to go back to when the window isn't maximized any more, in case the compositor doesn't say.
    free_size: (i32, i32),
    /// How much room there is, if the compositor says so.
    bounds: Option<(i32, i32)>,
    /// Whether the compositor has decided on the size, or leaves it to us so far.
    size_known: bool,
    configured: bool,
    scale: f64,
    scale_known: bool,
    /// Shown before the first buffer, to find out the size.
    empty: Option<WlBuffer>,
    placed: bool,
    buffers: HashMap<BufferId, KnownBuffer>,
    buffer_size: (u32, u32),
    /// The compositor hasn't asked for another frame yet, for example because the window is hidden.
    waiting: bool,
    /// Shown as soon as the compositor wants another frame.
    next: Option<BufferId>,
}

struct KnownBuffer {
    buffer: WlBuffer,
    size: (u32, u32),
    in_use: bool,
}

#[derive(Default)]
struct Input {
    keyboard: Keyboard,
    keyboard_window: Option<WindowId>,
    repeat_speed: RepeatSpeed,
    /// The key being held, and when it repeats next.
    repeating: Option<(u32, Instant)>,
    pointer_window: Option<WindowId>,
    /// The mouse on a title bar or an edge that we have drawn.
    frame: Option<FramePointer>,
    /// The finger on a button of such a title bar.
    frame_touch: Option<(i32, PieceOf, Button)>,
    title_click: Option<TitleClick>,
    scroll: Scroll,
    /// Which window each finger is on.
    touches: HashMap<i32, WindowId>,
    /// Belongs to the newest key press, click or touch. The desktop wants to know what made us copy something.
    serial: u32,
}

/// How keys repeat, as set in the desktop.
#[derive(Clone, Copy)]
struct RepeatSpeed {
    delay: Duration,
    /// `None` if keys don't repeat.
    interval: Option<Duration>,
}

impl Default for RepeatSpeed {
    fn default() -> Self {
        Self { delay: Duration::from_millis(500), interval: Some(Duration::from_millis(33)) }
    }
}

struct Seat {
    seat: WlSeat,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    touch: Option<WlTouch>,
    clipboard: Option<WlDataDevice>,
}

impl Seat {
    fn new(seat: WlSeat, clipboard: Option<WlDataDevice>) -> Self {
        Self { seat, keyboard: None, pointer: None, touch: None, clipboard }
    }
}

/// Scroll events collected until the end of the pointer frame.
#[derive(Default)]
struct Scroll {
    /// In the compositor's units, from touchpads.
    smooth: (f64, f64),
    /// In 120ths of a wheel click.
    wheel: (i32, i32),
}

impl Wayland {
    pub fn connect() -> Result<Self> {
        let connection = Connection::connect_to_env().map_err(|e| match std::env::var_os("DISPLAY") {
            Some(_) => "X11 isn't supported yet. APKLander needs a Wayland desktop for now.".to_string(),
            None => format!("can't connect to the Wayland desktop: {e}"),
        })?;
        let (globals, queue) = registry_queue_init::<State>(&connection)?;
        let qh = queue.handle();
        let clipboard = Clipboard::new(globals.bind(&qh, 1..=3, ()).ok());
        let bound = Globals::bind(&globals, &qh)?;
        let frames = match bound.decorations {
            Some(_) => None,
            None => globals.bind(&qh, 1..=1, ()).ok().map(Frames::new),
        };
        let state = State {
            queue: qh.clone(),
            globals: bound,
            frames,
            windows: HashMap::new(),
            seats: globals.contents().with_list(|list| {
                list.iter()
                    .filter(|g| g.interface == WlSeat::interface().name)
                    .map(|g| {
                        let seat = globals.registry().bind(g.name, g.version.min(9), &qh, ());
                        let clipboard = clipboard.manager.as_ref();
                        let clipboard = clipboard.map(|manager| manager.get_data_device(&seat, &qh, ()));
                        Seat::new(seat, clipboard)
                    })
                    .collect()
            }),
            input: Input::default(),
            clipboard,
            events: Vec::new(),
        };
        Ok(Self { connection, queue, state })
    }

    /// Whether the desktop has what the windows need. Opens none.
    pub fn check() -> Result<()> {
        Self::connect().map(drop)
    }

    fn flush(&self) -> Result<()> {
        match self.connection.flush() {
            // The rest is sent on the next call.
            Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            result => Ok(result?),
        }
    }
}

impl Globals {
    fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> Result<Self> {
        let missing = |what: &'static str| move |_| format!("the desktop doesn't support {what}");
        Ok(Self {
            compositor: globals.bind(qh, 4..=6, ()).map_err(missing("wl_compositor"))?,
            shm: globals.bind(qh, 1..=1, ()).map_err(missing("wl_shm"))?,
            shell: globals.bind(qh, 1..=6, ()).map_err(missing("xdg-shell"))?,
            dmabuf: globals.bind(qh, 3..=3, ()).map_err(missing("GPU buffer sharing (linux-dmabuf)"))?,
            viewporter: globals.bind(qh, 1..=1, ()).map_err(missing("viewporter"))?,
            fractional_scale: globals.bind(qh, 1..=1, ()).ok(),
            decorations: globals.bind(qh, 1..=1, ()).ok(),
            cursor_shape: globals.bind(qh, 1..=1, ()).ok(),
            activation: globals.bind(qh, 1..=1, ()).ok(),
        })
    }
}

impl Backend for Wayland {
    fn wait(&mut self, others: &[BorrowedFd<'_>], timeout: Option<Duration>) -> Result<Vec<bool>> {
        let guard = loop {
            self.queue.dispatch_pending(&mut self.state)?;
            self.flush()?;
            if !self.state.events.is_empty() {
                return Ok(vec![false; others.len()]);
            }
            if let Some(guard) = self.queue.prepare_read() {
                break guard;
            }
        };
        let mut fds = vec![PollFd::from_borrowed_fd(guard.connection_fd(), PollFlags::IN)];
        fds.extend(others.iter().map(|fd| PollFd::from_borrowed_fd(*fd, PollFlags::IN)));
        fds.extend(self.state.clipboard.pipe().map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN)));
        let until_repeat =
            self.state.input.repeating.map(|(_, at)| at.saturating_duration_since(Instant::now()));
        let timeout = [timeout, until_repeat].into_iter().flatten().min();
        let timeout = timeout.map(Timespec::try_from).transpose()?;
        match poll(&mut fds, timeout.as_ref()) {
            Err(rustix::io::Errno::INTR) => return Ok(vec![false; others.len()]),
            result => result?,
        };
        let ready: Vec<bool> = fds.iter().map(|fd| !fd.revents().is_empty()).collect();
        drop(fds);
        if ready[0] {
            match guard.read() {
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => 0,
                result => result?,
            };
            self.queue.dispatch_pending(&mut self.state)?;
        }
        if ready.get(1 + others.len()) == Some(&true) {
            let copied = self.state.clipboard.read();
            self.state.events.extend(copied);
        }
        // After reading, so that a key that was just released doesn't repeat again.
        self.state.repeat_key();
        Ok(ready[1..=others.len()].to_vec())
    }

    fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.state.events)
    }

    fn open(&mut self, id: WindowId, title: &str, app_id: &str) {
        let (globals, qh) = (&self.state.globals, &self.queue.handle());
        let surface = globals.compositor.create_surface(qh, id);
        let xdg_surface = globals.shell.get_xdg_surface(&surface, qh, id);
        let toplevel = xdg_surface.get_toplevel(qh, id);
        toplevel.set_title(title.into());
        toplevel.set_app_id(app_id.into());
        let frame = self.state.frames.as_ref().map(|frames| {
            let window = (id, &surface, &toplevel);
            Frame::new(frames, &globals.compositor, &globals.viewporter, window, title, qh)
        });
        let decoration = globals.decorations.as_ref().map(|manager| {
            let decoration = manager.get_toplevel_decoration(&toplevel, qh, ());
            decoration.set_mode(Mode::ServerSide);
            decoration
        });
        let window = Window {
            viewport: globals.viewporter.get_viewport(&surface, qh, ()),
            fractional_scale: globals
                .fractional_scale
                .as_ref()
                .map(|manager| manager.get_fractional_scale(&surface, qh, id)),
            decoration,
            frame,
            state: WindowState::default(),
            size: DEFAULT_SIZE,
            free_size: DEFAULT_SIZE,
            bounds: None,
            size_known: false,
            configured: false,
            scale: 1.0,
            scale_known: false,
            empty: None,
            placed: false,
            buffers: HashMap::new(),
            buffer_size: (0, 0),
            waiting: false,
            next: None,
            surface,
            xdg_surface,
            toplevel,
        };
        window.surface.commit();
        self.state.windows.insert(id, window);
    }

    fn place(&mut self, id: WindowId, dark: bool) -> bool {
        let Some(window) = self.state.windows.get_mut(&id) else {
            return false;
        };
        if window.size_known && window.scale_known {
            return false;
        }
        let color = if dark { EMPTY_DARK } else { EMPTY_LIGHT };
        let pixel = match files::in_memory(&color.to_le_bytes()) {
            Ok(pixel) => pixel,
            Err(error) => {
                eprintln!("apklander: can't show an empty window: {error}");
                return false;
            }
        };
        let qh = &self.queue.handle();
        let pool = self.state.globals.shm.create_pool(pixel.as_fd(), 4, qh, ());
        let buffer = pool.create_buffer(0, 1, 1, 4, Format::Xrgb8888, qh, ());
        pool.destroy();
        window.attach(id, &buffer, qh);
        window.empty = Some(buffer);
        true
    }

    fn set_title(&mut self, id: WindowId, title: &str) {
        if let Some(window) = self.state.windows.get_mut(&id) {
            window.toplevel.set_title(title.into());
            if let Some(frame) = &mut window.frame {
                frame.set_title(title);
            }
        }
        self.state.redraw(id);
    }

    fn set_style(&mut self, style: Style) {
        if let Some(frames) = &mut self.state.frames {
            frames.set_style(&style);
        }
        let windows: Vec<_> = self.state.windows.keys().copied().collect();
        windows.into_iter().for_each(|id| self.state.redraw(id));
    }

    fn activate(&mut self, id: WindowId, token: Option<&str>) {
        let (Some(activation), Some(window)) = (&self.state.globals.activation, self.state.windows.get(&id))
        else {
            return;
        };
        match token {
            Some(token) => activation.activate(token.into(), &window.surface),
            None => activation.get_activation_token(&self.queue.handle(), id).commit(),
        }
    }

    fn close(&mut self, id: WindowId) {
        // Dropping the entry first makes late events for this window fall through.
        if let Some(window) = self.state.windows.remove(&id) {
            window.destroy();
        }
    }

    fn add_buffer(&mut self, id: WindowId, buffer_id: BufferId, buffer: Buffer) {
        let Some(window) = self.state.windows.get_mut(&id) else {
            return;
        };
        let size = (buffer.width, buffer.height);
        let qh = &self.queue.handle();
        let params = self.state.globals.dmabuf.create_params(qh, ());
        let (high, low) = ((buffer.modifier >> 32) as u32, buffer.modifier as u32);
        for (index, plane) in buffer.planes.iter().enumerate() {
            params.add(plane.fd.as_fd(), index as u32, plane.offset, plane.stride, high, low);
        }
        let (width, height) = (size.0 as i32, size.1 as i32);
        let user_data = (id, buffer_id);
        let wl_buffer = params.create_immed(width, height, buffer.fourcc, Flags::empty(), qh, user_data);
        params.destroy();

        window.buffer_size = size;
        window.forget_old_buffers();
        window.buffers.insert(buffer_id, KnownBuffer { buffer: wl_buffer, size, in_use: false });
    }

    fn watch_clipboard(&mut self, on: bool) {
        let copied = self.state.clipboard.watch(on);
        self.state.events.extend(copied);
    }

    fn copy(&mut self, clip: Clip) {
        let State { clipboard, seats, input, .. } = &self.state;
        let devices = seats.iter().filter_map(|seat| seat.clipboard.as_ref());
        clipboard.offer(clip, devices, input.serial, &self.queue.handle());
    }

    fn show(&mut self, id: WindowId, buffer: BufferId) {
        let Some(window) = self.state.windows.get_mut(&id) else {
            return;
        };
        if !window.waiting {
            window.present(id, buffer, &self.queue.handle());
        } else if let Some(skipped) = window.next.replace(buffer)
            && skipped != buffer
        {
            self.state.events.push(Event::BufferReleased { window: id, buffer: skipped });
        }
    }
}

impl Window {
    /// Draws the title bar and the edges, if they are ours. They appear with the next commit. Returns whether
    /// anything has changed.
    fn draw_frame(
        &mut self,
        frames: Option<&mut Frames>,
        globals: &Globals,
        qh: &QueueHandle<State>,
    ) -> bool {
        let (Some(frame), Some(frames)) = (&mut self.frame, frames) else {
            return false;
        };
        let bar = frame.state.bar();
        self.xdg_surface.set_window_geometry(0, -bar, self.size.0, self.size.1 + bar);
        frame.draw(frames, (&globals.compositor, &globals.shm), self.size, self.scale, qh)
    }

    /// Whether something is attached to the surface, so that it's visible.
    fn has_content(&self) -> bool {
        self.empty.is_some() || !self.buffers.is_empty()
    }

    /// Takes the size and state that the compositor wants.
    fn configure(&mut self, (width, height): (i32, i32), state: WindowState) {
        let bar = if self.frame.is_some() { state.bar() } else { 0 };
        self.size_known |= width > 0 && height > 0;
        // Zero means that the size is up to us, so it stays as it is, or as it was before the compositor chose it.
        let own = if self.state.is_fitted() && !state.is_fitted() { self.free_size } else { self.size };
        let own = match self.bounds {
            Some(bounds) if !self.size_known => (own.0.min(bounds.0), own.1.min(bounds.1 - bar)),
            _ => own,
        };
        self.size = (
            if width > 0 { width } else { own.0.max(1) },
            if height > 0 { (height - bar).max(1) } else { own.1.max(1) },
        );
        if !state.is_fitted() {
            self.free_size = self.size;
        }
        self.state = state;
        if let Some(frame) = &mut self.frame {
            frame.state = state;
        }
    }

    fn present(&mut self, id: WindowId, buffer: BufferId, qh: &QueueHandle<State>) {
        let Some(known) = self.buffers.get_mut(&buffer) else {
            return;
        };
        known.in_use = true;
        let buffer = known.buffer.clone();
        self.attach(id, &buffer, qh);
    }

    fn attach(&mut self, id: WindowId, buffer: &WlBuffer, qh: &QueueHandle<State>) {
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.viewport.set_destination(self.size.0, self.size.1);
        self.surface.frame(qh, id);
        self.surface.commit();
        self.waiting = true;
    }

    /// Buffers from before a resize are never shown again, but the visible one has to stay for now.
    fn forget_old_buffers(&mut self) {
        let (size, next) = (self.buffer_size, self.next);
        self.buffers.retain(|id, known| {
            let keep = known.size == size || known.in_use || next == Some(*id);
            if !keep {
                known.buffer.destroy();
            }
            keep
        });
    }

    fn physical_size(&self) -> (u32, u32) {
        let physical = |size: i32| (f64::from(size) * self.scale).round() as u32;
        (physical(self.size.0), physical(self.size.1))
    }

    fn resized(&self, window: WindowId) -> Event {
        let (width, height) = self.physical_size();
        Event::Resized { window, width, height, scale: self.scale }
    }

    fn destroy(self) {
        for known in self.buffers.into_values() {
            known.buffer.destroy();
        }
        if let Some(empty) = self.empty {
            empty.destroy();
        }
        if let Some(fractional_scale) = self.fractional_scale {
            fractional_scale.destroy();
        }
        if let Some(decoration) = self.decoration {
            decoration.destroy();
        }
        if let Some(frame) = self.frame {
            frame.destroy();
        }
        self.viewport.destroy();
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.surface.destroy();
    }
}

impl State {
    /// Shows a window's title bar as it should be now.
    fn redraw(&mut self, id: WindowId) {
        if let Some(window) = self.windows.get_mut(&id)
            && window.configured
            && window.draw_frame(self.frames.as_mut(), &self.globals, &self.queue)
            && window.has_content()
        {
            window.surface.commit();
        }
    }

    fn set_cursor(&self, pointer: &WlPointer, serial: u32, shape: Shape) {
        if let Some(manager) = &self.globals.cursor_shape {
            let device = manager.get_pointer(pointer, &self.queue, ());
            device.set_shape(serial, shape);
            device.destroy();
        }
    }

    fn set_scale(&mut self, id: WindowId, scale: f64) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        window.scale_known = true;
        if window.scale != scale {
            window.scale = scale;
            if window.configured {
                self.events.push(window.resized(id));
            }
            self.redraw(id);
        }
    }

    /// Turns a position on a window into physical pixels.
    fn position(&self, id: WindowId, x: f64, y: f64) -> (f32, f32) {
        let scale = self.windows.get(&id).map_or(1.0, |window| window.scale);
        ((x * scale) as f32, (y * scale) as f32)
    }

    fn pointer_moved(&mut self, x: f64, y: f64) {
        let Some(window) = self.input.pointer_window else {
            return;
        };
        let (x, y) = self.position(window, x, y);
        let event = Event::PointerMoved { window, x, y };
        // Mice can report far more often than anything is drawn. Only the latest position matters.
        match self.events.last_mut() {
            Some(last) if matches!(&*last, Event::PointerMoved { window: w, .. } if *w == window) => {
                *last = event
            }
            _ => self.events.push(event),
        }
    }

    fn finish_scroll(&mut self) {
        /// How far a touchpad has to move for one wheel click. Android scrolls by about this much.
        const DISTANCE_PER_CLICK: f64 = 64.0;
        let Scroll { smooth, wheel } = std::mem::take(&mut self.input.scroll);
        let clicks = |smooth: f64, wheel: i32| match wheel {
            0 => (smooth / DISTANCE_PER_CLICK) as f32,
            _ => wheel as f32 / 120.0,
        };
        // Wayland counts down as positive, Android up.
        let (horizontal, vertical) = (clicks(smooth.0, wheel.0), -clicks(smooth.1, wheel.1));
        if let Some(window) = self.input.pointer_window
            && (horizontal != 0.0 || vertical != 0.0)
        {
            self.events.push(Event::Scrolled { window, horizontal, vertical });
        }
    }

    fn repeat_key(&mut self) {
        let Input { keyboard_window: Some(window), repeating: Some((code, at)), repeat_speed, .. } =
            self.input
        else {
            return;
        };
        let now = Instant::now();
        if let Some(interval) = repeat_speed.interval
            && now >= at
        {
            self.key(window, code, KeyAction::Repeat);
            self.input.repeating = Some((code, now + interval));
        }
    }

    fn key(&mut self, window: WindowId, code: u32, action: KeyAction) {
        let keys = self.input.keyboard.key(code, action);
        self.events.extend(keys.into_iter().map(|key| Event::Key { window, key, action }));
    }

    fn cancel_touches(&mut self) {
        let mut windows: Vec<_> = self.input.touches.drain().map(|(_, window)| window).collect();
        windows.sort_unstable();
        windows.dedup();
        let cancel = |window| Event::Touch { window, id: 0, phase: TouchPhase::Cancel, x: 0.0, y: 0.0 };
        self.events.extend(windows.into_iter().map(cancel));
    }
}

/// The window a surface belongs to.
fn window_of(surface: &WlSurface) -> Option<WindowId> {
    surface.data::<WindowId>().copied()
}

impl Dispatch<XdgActivationTokenV1, WindowId> for State {
    fn event(
        state: &mut Self,
        request: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            request.destroy();
            if let (Some(activation), Some(window)) = (&state.globals.activation, state.windows.get(id)) {
                activation.activate(token, &window.surface);
            }
        }
    }
}

impl Dispatch<XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        shell: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<XdgToplevel, WindowId> for State {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, states } => {
                if let Some(window) = state.windows.get_mut(id) {
                    window.configure((width, height), WindowState::parse(&states));
                }
            }
            xdg_toplevel::Event::ConfigureBounds { width, height } => {
                if let Some(window) = state.windows.get_mut(id) {
                    window.bounds = (width > 0 && height > 0).then_some((width, height));
                }
            }
            xdg_toplevel::Event::Close => state.events.push(Event::CloseRequested { window: *id }),
            _ => {}
        }
    }
}

impl Dispatch<XdgSurface, WindowId> for State {
    fn event(
        state: &mut Self,
        xdg_surface: &XdgSurface,
        event: xdg_surface::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let xdg_surface::Event::Configure { serial } = event else {
            return;
        };
        let Some(window) = state.windows.get_mut(id) else {
            return;
        };
        xdg_surface.ack_configure(serial);
        window.configured = true;
        window.draw_frame(state.frames.as_mut(), &state.globals, &state.queue);
        if window.has_content() {
            // Stretches the last frame until the app has drawn one in the new size.
            window.viewport.set_destination(window.size.0, window.size.1);
            window.surface.commit();
        }
        state.events.push(window.resized(*id));
    }
}

impl Dispatch<WlSurface, WindowId> for State {
    fn event(
        state: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Whole-number scaling, for desktops without fractional scaling.
        if let wl_surface::Event::PreferredBufferScale { factor } = event
            && state.globals.fractional_scale.is_none()
        {
            state.set_scale(*id, f64::from(factor));
        }
    }
}

impl Dispatch<WpFractionalScaleV1, WindowId> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.set_scale(*id, f64::from(scale) / 120.0);
        }
    }
}

impl Dispatch<WlCallback, WindowId> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        id: &WindowId,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_callback::Event::Done { .. } = event else {
            return;
        };
        let Some(window) = state.windows.get_mut(id) else {
            return;
        };
        window.waiting = false;
        if !window.placed {
            // The compositor has drawn it, so it knows where and how large.
            window.placed = true;
            state.events.push(Event::Placed { window: *id });
        }
        if let Some(next) = window.next.take() {
            window.present(*id, next, qh);
        }
    }
}

impl Dispatch<WlBuffer, (WindowId, BufferId)> for State {
    fn event(
        state: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        &(window, buffer): &(WindowId, BufferId),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wl_buffer::Event::Release = event else { return };
        let Some(entry) = state.windows.get_mut(&window) else {
            return;
        };
        if let Some(known) = entry.buffers.get_mut(&buffer) {
            known.in_use = false;
        }
        entry.forget_old_buffers();
        state.events.push(Event::BufferReleased { window, buffer });
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(capabilities) } = event else {
            return;
        };
        let Some(devices) = state.seats.iter_mut().find(|s| s.seat == *seat) else {
            return;
        };
        let Seat { keyboard, pointer, touch, .. } = devices;
        // Devices can come and go. Asking twice for the same one would double its events.
        update(keyboard, capabilities.contains(wl_seat::Capability::Keyboard), || seat.get_keyboard(qh, ()));
        update(pointer, capabilities.contains(wl_seat::Capability::Pointer), || seat.get_pointer(qh, ()));
        update(touch, capabilities.contains(wl_seat::Capability::Touch), || seat.get_touch(qh, ()));
    }
}

fn update<T>(device: &mut Option<T>, present: bool, get: impl FnOnce() -> T) {
    if !present {
        *device = None;
    } else if device.is_none() {
        *device = Some(get());
    }
}

/// The file is shared with other programs, so its size may not be what it was announced as.
fn read_layout(file: OwnedFd, size: u32) -> Result<Vec<u8>> {
    let mut text = vec![0; size as usize];
    File::from(file)
        .read_exact_at(&mut text, 0)
        .map_err(|e| format!("can't get the desktop's keyboard layout: {e}"))?;
    Ok(text)
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Keymap {
                format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
                fd,
                size,
            } => {
                let layout = read_layout(fd, size).and_then(|layout| state.input.keyboard.set_layout(layout));
                if let Err(error) = layout {
                    eprintln!("apklander: {error}");
                }
            }
            wl_keyboard::Event::Enter { serial, surface, .. } => {
                state.input.serial = serial;
                state.input.keyboard_window = window_of(&surface);
                if let Some(window) = state.input.keyboard_window {
                    state.events.push(Event::Focused { window });
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                state.input.repeating = None;
                let held = state.input.keyboard.release_all();
                if let Some(window) = state.input.keyboard_window.take() {
                    let action = KeyAction::Release;
                    state.events.extend(held.into_iter().map(|key| Event::Key { window, key, action }));
                }
            }
            wl_keyboard::Event::Key { serial, key, state: WEnum::Value(key_state), .. } => {
                state.input.serial = serial;
                if let Some(window) = state.input.keyboard_window
                    && key_state != wl_keyboard::KeyState::Repeated
                {
                    let pressed = key_state == wl_keyboard::KeyState::Pressed;
                    let action = if pressed { KeyAction::Press } else { KeyAction::Release };
                    state.key(window, key, action);

                    let RepeatSpeed { delay, interval } = state.input.repeat_speed;
                    if pressed && state.input.keyboard.repeats(key) && interval.is_some() {
                        state.input.repeating = Some((key, Instant::now() + delay));
                    } else if state.input.repeating.is_some_and(|(code, _)| code == key) {
                        state.input.repeating = None;
                    }
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.input.repeat_speed = RepeatSpeed {
                    delay: Duration::from_millis(delay.max(0) as u64),
                    interval: (rate > 0).then(|| Duration::from_secs(1) / rate as u32),
                };
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                state.input.keyboard.set_modifiers(mods_depressed, mods_latched, mods_locked, group);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { serial, surface, surface_x, surface_y } => {
                state.input.pointer_window = window_of(&surface);
                let piece = surface.data::<PieceOf>();
                let shape = piece.and_then(|piece| state.frame_entered(*piece, surface_x, surface_y, serial));
                state.set_cursor(pointer, serial, shape.unwrap_or(Shape::Default));
                state.pointer_moved(surface_x, surface_y);
            }
            wl_pointer::Event::Leave { .. } => {
                state.frame_left();
                if let Some(window) = state.input.pointer_window.take() {
                    state.events.push(Event::PointerLeft { window });
                }
            }
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                if let Some((serial, shape)) = state.frame_pointed(surface_x, surface_y) {
                    state.set_cursor(pointer, serial, shape);
                }
                state.pointer_moved(surface_x, surface_y)
            }
            wl_pointer::Event::Button { serial, time, button, state: WEnum::Value(button_state) } => {
                state.input.serial = serial;
                let pressed = button_state == wl_pointer::ButtonState::Pressed;
                if state.input.frame.is_some() {
                    let seat = state.seats.iter().find(|seat| seat.pointer.as_ref() == Some(pointer));
                    let Some(seat) = seat.map(|seat| seat.seat.clone()) else { return };
                    match button {
                        LEFT_BUTTON => state.frame_clicked(&seat, serial, time, pressed),
                        RIGHT_BUTTON if pressed => state.frame_menu(&seat, serial),
                        _ => {}
                    }
                } else if let Some(window) = state.input.pointer_window {
                    state.events.push(Event::Button { window, button, pressed });
                }
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. } => {
                let smooth = &mut state.input.scroll.smooth;
                match axis {
                    wl_pointer::Axis::HorizontalScroll => smooth.0 += value,
                    _ => smooth.1 += value,
                }
            }
            wl_pointer::Event::AxisValue120 { axis: WEnum::Value(axis), value120 } => {
                let wheel = &mut state.input.scroll.wheel;
                match axis {
                    wl_pointer::Axis::HorizontalScroll => wheel.0 += value120,
                    _ => wheel.1 += value120,
                }
            }
            wl_pointer::Event::Frame => state.finish_scroll(),
            _ => {}
        }
        // Before version 5 there are no frames, so every event stands alone.
        if pointer.version() < 5 {
            state.finish_scroll();
        }
    }
}

impl Dispatch<WlTouch, ()> for State {
    fn event(
        state: &mut Self,
        touch: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let (id, phase, position) = match event {
            wl_touch::Event::Down { serial, time, surface, id, x, y } => {
                state.input.serial = serial;
                if let Some(piece) = surface.data::<PieceOf>() {
                    let seat = state.seats.iter().find(|seat| seat.touch.as_ref() == Some(touch));
                    let Some(seat) = seat.map(|seat| seat.seat.clone()) else { return };
                    return state.frame_touched(*piece, id, (x, y), &seat, time);
                }
                let Some(window) = window_of(&surface) else { return };
                state.input.touches.insert(id, window);
                (id, TouchPhase::Down, (x, y))
            }
            wl_touch::Event::Motion { id, x, y, .. } if state.frame_touch_moved(id, x, y) => return,
            wl_touch::Event::Motion { id, x, y, .. } => (id, TouchPhase::Move, (x, y)),
            wl_touch::Event::Up { id, .. } if state.frame_touch_ended(id, true) => return,
            // Android lifts the finger where it last was, whatever position is given here.
            wl_touch::Event::Up { id, .. } => (id, TouchPhase::Up, (0.0, 0.0)),
            wl_touch::Event::Cancel => {
                state.frame_touch_cancelled();
                return state.cancel_touches();
            }
            _ => return,
        };
        let Some(&window) = state.input.touches.get(&id) else {
            return;
        };
        if phase == TouchPhase::Up {
            state.input.touches.remove(&id);
        }
        let (x, y) = state.position(window, position.0, position.1);
        state.events.push(Event::Touch { window, id, phase, x, y });
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: WlShmPool);
// Only for the empty one. The others have to know which one was released.
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
delegate_noop!(State: WpFractionalScaleManagerV1);
delegate_noop!(State: WpCursorShapeManagerV1);
delegate_noop!(State: WpCursorShapeDeviceV1);
delegate_noop!(State: XdgActivationV1);
delegate_noop!(State: ZxdgDecorationManagerV1);
delegate_noop!(State: ignore ZxdgToplevelDecorationV1);
delegate_noop!(State: ignore ZwpLinuxDmabufV1);
delegate_noop!(State: ignore ZwpLinuxBufferParamsV1);
