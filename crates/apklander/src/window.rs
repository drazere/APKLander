// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window system has to provide. Nothing outside a backend may use its types, so that X11 can be
//! added next to Wayland later.

use std::{
    os::fd::{BorrowedFd, OwnedFd},
    time::Duration,
};

use crate::Result;

pub type WindowId = u32;
pub type BufferId = u64;

/// An app frame in GPU memory.
#[derive(Debug)]
pub struct Buffer {
    pub width: u32,
    pub height: u32,
    /// The pixel format, as a DRM fourcc code.
    pub fourcc: u32,
    pub modifier: u64,
    pub planes: Vec<Plane>,
}

#[derive(Debug)]
pub struct Plane {
    pub fd: OwnedFd,
    pub offset: u32,
    pub stride: u32,
}

/// Positions are in physical pixels from the window's top left corner.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Also sent once the window is first given a size. `width` and `height` are in physical pixels.
    Resized {
        window: WindowId,
        width: u32,
        height: u32,
        scale: f64,
    },
    /// The desktop has decided on the size of a window from `place`.
    Placed {
        window: WindowId,
    },
    CloseRequested {
        window: WindowId,
    },
    BufferReleased {
        window: WindowId,
        buffer: BufferId,
    },
    /// The window has the keyboard now.
    Focused {
        window: WindowId,
    },
    /// Keys repeat at the speed set in the desktop. All of them are released before the window loses the focus.
    Key {
        window: WindowId,
        key: Key,
        action: KeyAction,
    },
    PointerMoved {
        window: WindowId,
        x: f32,
        y: f32,
    },
    PointerLeft {
        window: WindowId,
    },
    /// `button` is a Linux input event code.
    Button {
        window: WindowId,
        button: u32,
        pressed: bool,
    },
    /// In wheel clicks. Positive is right and up.
    Scrolled {
        window: WindowId,
        horizontal: f32,
        vertical: f32,
    },
    Touch {
        window: WindowId,
        id: i32,
        phase: TouchPhase,
        x: f32,
        y: f32,
    },
    /// What is on the desktop's clipboard, or `None` if nothing is. Not sent for what came from `copy`, and only while
    /// one of the windows has the focus. It can be sent again without a change.
    ClipboardChanged(Option<Clip>),
}

/// Text on the clipboard.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Clip {
    pub text: String,
    /// It's a password, for example. Android then hides it where it would show what was copied.
    pub secret: bool,
}

/// What a key means with the desktop's keyboard layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    /// One of Android's key codes, and its flags for the modifiers.
    Code { code: u32, meta: u32 },
    /// A character that isn't on a US keyboard. It is pressed and repeated, but never released.
    Character(char),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyAction {
    Release,
    Press,
    Repeat,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    /// Every finger on the window is cancelled. `id` and the position mean nothing.
    Cancel,
}

/// How title bars look, on desktops where we have to draw them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    pub dark: bool,
    /// Which buttons there are, the way GNOME writes it: "appmenu:minimize,close".
    pub buttons: Option<String>,
    /// Name and size, for example "Adwaita Sans 11".
    pub font: Option<String>,
}

pub trait Backend {
    /// Waits until there are new events, one of `others` is readable, or time runs out. Returns which of
    /// `others` are readable.
    fn wait(&mut self, others: &[BorrowedFd<'_>], timeout: Option<Duration>) -> Result<Vec<bool>>;

    fn take_events(&mut self) -> Vec<Event>;

    /// Opens a window. It appears once it has been resized and shown a buffer.
    fn open(&mut self, window: WindowId, title: &str, app_id: &str);

    /// Shows the window empty, because many desktops only decide then how large it is. `Placed` follows, unless the
    /// window is hidden. Does nothing and returns false if the size is known without that.
    fn place(&mut self, window: WindowId, dark: bool) -> bool;

    fn set_title(&mut self, window: WindowId, title: &str);

    /// Used for title bars, if the backend draws any.
    fn set_style(&mut self, style: Style);

    /// Brings a visible window to the front. The desktop only allows it with a token it gave out for a click
    /// or key press. Without one it may just highlight the window.
    fn activate(&mut self, window: WindowId, token: Option<&str>);

    fn close(&mut self, window: WindowId);

    /// Makes a buffer known. The backend can forget buffers whose size differs from the newest one.
    fn add_buffer(&mut self, window: WindowId, id: BufferId, buffer: Buffer);

    /// Whether to send `ClipboardChanged`. Without that, nothing on the clipboard is read.
    fn watch_clipboard(&mut self, on: bool);

    /// Puts text on the desktop's clipboard. That only works while one of the windows has the focus.
    fn copy(&mut self, clip: Clip);

    /// Shows a known buffer. `BufferReleased` follows when it's no longer needed.
    fn show(&mut self, window: WindowId, buffer: BufferId);
}
