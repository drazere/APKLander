// SPDX-License-Identifier: GPL-3.0-or-later
//! Test helper: a virtual mouse and keyboard that stay connected while commands are read from standard
//! input, one per line. Works on desktops based on wlroots, such as Sway in headless mode.
//!
//! ```text
//! size W H          the size of the screen, needed before the first move
//! move X Y
//! button CODE 0|1   a Linux button code, such as 272 for the left button
//! wheel CLICKS      scrolls down, and wheel-up scrolls up
//! key CODE 0|1      a Linux key code, such as 30 for A
//! mods BITS [GROUP] the held modifiers: 1 Shift, 4 Ctrl, 8 Alt, 128 AltGr. And which layout, counted from 0
//! layout NAME       the keyboard layout, such as de, or us+ru:2 for two of them
//! sleep MS
//! ```

use std::{
    error::Error,
    io::Write,
    os::fd::AsFd,
    time::{Duration, Instant},
};

use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_keyboard::KeymapFormat,
        wl_pointer::{Axis, AxisSource, ButtonState},
        wl_registry::{self, WlRegistry},
        wl_seat::WlSeat,
    },
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

fn set_layout(keyboard: &ZwpVirtualKeyboardV1, name: &str) -> Result<(), Box<dyn Error>> {
    let keymap = format!(
        r#"xkb_keymap {{
            xkb_keycodes {{ include "evdev+aliases(qwerty)" }};
            xkb_types {{ include "complete" }};
            xkb_compat {{ include "complete" }};
            xkb_symbols {{ include "pc+{name}+inet(evdev)" }};
        }};"#
    ) + "\0";
    let mut file = std::fs::File::from(rustix::fs::memfd_create("keymap", rustix::fs::MemfdFlags::CLOEXEC)?);
    file.write_all(keymap.as_bytes())?;
    keyboard.keymap(KeymapFormat::XkbV1 as u32, file.as_fd(), keymap.len() as u32);
    Ok(())
}

struct State;

fn main() -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
    let qh = queue.handle();
    let seat: WlSeat = globals.bind(&qh, 1..=1, ())?;
    let pointers: ZwlrVirtualPointerManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let keyboards: ZwpVirtualKeyboardManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let pointer = pointers.create_virtual_pointer(Some(&seat), &qh, ());
    let keyboard = keyboards.create_virtual_keyboard(&seat, &qh, ());

    set_layout(&keyboard, "us")?;
    queue.roundtrip(&mut State)?;
    // Apps need a moment to notice the new devices.
    std::thread::sleep(Duration::from_millis(200));

    let start = Instant::now();
    let mut screen = (0, 0);
    for line in std::io::stdin().lines() {
        let line = line?;
        let mut words = line.split_whitespace();
        let Some(command) = words.next() else { continue };
        if command == "layout" {
            set_layout(&keyboard, words.next().ok_or("layout needs a name")?)?;
            queue.roundtrip(&mut State)?;
            continue;
        }
        let numbers = words.map(str::parse).collect::<Result<Vec<u32>, _>>();
        let numbers = numbers.map_err(|e| format!("{line}: {e}"))?;
        let time = start.elapsed().as_millis() as u32;
        match (command, numbers.as_slice()) {
            ("size", &[width, height]) => screen = (width, height),
            ("move", &[x, y]) => {
                pointer.motion_absolute(time, x, y, screen.0, screen.1);
                pointer.frame();
            }
            ("button", &[code, pressed]) => {
                pointer.button(
                    time,
                    code,
                    if pressed != 0 { ButtonState::Pressed } else { ButtonState::Released },
                );
                pointer.frame();
            }
            ("wheel" | "wheel-up", &[clicks]) => {
                let clicks = if command == "wheel" { clicks as i32 } else { -(clicks as i32) };
                pointer.axis_source(AxisSource::Wheel);
                pointer.axis_discrete(time, Axis::VerticalScroll, f64::from(clicks) * 15.0, clicks);
                pointer.frame();
            }
            ("key", &[code, pressed]) => keyboard.key(time, code, pressed),
            ("mods", &[bits]) => keyboard.modifiers(bits, 0, 0, 0),
            ("mods", &[bits, group]) => keyboard.modifiers(bits, 0, 0, group),
            ("sleep", &[ms]) => std::thread::sleep(Duration::from_millis(ms.into())),
            _ => return Err(format!("unknown command: {line}").into()),
        }
        queue.roundtrip(&mut State)?;
    }
    Ok(())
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

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ZwlrVirtualPointerV1);
delegate_noop!(State: ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ZwpVirtualKeyboardV1);
