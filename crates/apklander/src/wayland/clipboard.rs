// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop's clipboard. Wayland only shows it to the program that has the focus.

use std::{
    fs::File,
    io::Write,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    sync::{Arc, Mutex},
    thread,
};

use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::Errno,
    pipe::{PipeFlags, pipe_with},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
    },
};

use super::State;
use crate::{
    Result,
    window::{Clip, Event},
};

/// The names that programs use for text, the best one first.
const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// Password managers add this, so that clipboard histories leave the text out.
const SECRET_TYPE: &str = "x-kde-passwordManagerHint";
/// Marks what came from Android, so that it isn't sent back there.
const OWN_TYPE: &str = "application/x-apklander";
/// Android can't take much more at once.
const MAX_TEXT: usize = 256 * 1024;

#[derive(Default)]
pub struct Clipboard {
    pub manager: Option<WlDataDeviceManager>,
    watched: bool,
    /// What was copied last, on the desktop or by us.
    offer: Option<WlDataOffer>,
    reading: Option<Reading>,
    /// Something is being dragged over a window. Apps don't get it.
    dragged: Option<WlDataOffer>,
}

struct Reading {
    pipe: OwnedFd,
    text: Vec<u8>,
    secret: bool,
}

/// What an offer can be read as.
#[derive(Default)]
pub struct Types(Mutex<Vec<String>>);

impl Clipboard {
    pub fn new(manager: Option<WlDataDeviceManager>) -> Self {
        Self { manager, ..Self::default() }
    }

    pub fn watch(&mut self, on: bool) -> Option<Event> {
        if self.watched == on {
            return None;
        }
        self.watched = on;
        // Without an offer, it's only unknown so far what is on the clipboard.
        if on && self.offer.is_none() { None } else { self.start_reading() }
    }

    /// Becomes readable when more of the text has arrived.
    pub fn pipe(&self) -> Option<BorrowedFd<'_>> {
        self.reading.as_ref().map(|reading| reading.pipe.as_fd())
    }

    fn start_reading(&mut self) -> Option<Event> {
        self.reading = None;
        if !self.watched {
            return None;
        }
        let Some(offer) = &self.offer else {
            return Some(Event::ClipboardChanged(None));
        };
        let types = offer.data::<Types>()?.0.lock().unwrap();
        let has = |wanted: &str| types.iter().any(|name| name == wanted);
        if has(OWN_TYPE) {
            return None;
        }
        let wanted = TEXT_TYPES.into_iter().find(|name| has(name))?;
        match receive(offer, wanted) {
            Ok(pipe) => self.reading = Some(Reading { pipe, text: Vec::new(), secret: has(SECRET_TYPE) }),
            Err(error) => eprintln!("apklander: can't read the clipboard: {error}"),
        }
        None
    }

    /// Reads what has arrived. The other program can take its time, so this never waits for it.
    pub fn read(&mut self) -> Option<Event> {
        let reading = self.reading.as_mut()?;
        let mut part = [0; 16 * 1024];
        loop {
            match rustix::io::read(&reading.pipe, &mut part) {
                Ok(0) => break,
                Ok(length) => reading.text.extend(&part[..length]),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => return None,
                Err(error) => {
                    eprintln!("apklander: can't read the clipboard: {error}");
                    self.reading = None;
                    return None;
                }
            }
            if reading.text.len() > MAX_TEXT {
                eprintln!("apklander: the text on the clipboard is too long for Android");
                self.reading = None;
                return None;
            }
        }
        let Reading { text, secret, .. } = self.reading.take()?;
        let text = String::from_utf8_lossy(&text).into_owned();
        (!text.is_empty()).then_some(Event::ClipboardChanged(Some(Clip { text, secret })))
    }

    /// The desktop ignores this unless `serial` is from the newest key press or click on one of our windows.
    pub fn offer<'a>(
        &self,
        clip: Clip,
        devices: impl Iterator<Item = &'a WlDataDevice>,
        serial: u32,
        qh: &QueueHandle<State>,
    ) {
        let Some(manager) = &self.manager else {
            return;
        };
        let clip = Arc::new(clip);
        for device in devices {
            let source = manager.create_data_source(qh, clip.clone());
            for name in TEXT_TYPES.into_iter().chain([OWN_TYPE]).chain(clip.secret.then_some(SECRET_TYPE)) {
                source.offer(name.into());
            }
            device.set_selection(Some(&source), serial);
        }
    }
}

fn receive(offer: &WlDataOffer, name: &str) -> Result<OwnedFd> {
    let (ours, theirs) = pipe_with(PipeFlags::CLOEXEC)?;
    // Only our end, because other programs may not expect it.
    fcntl_setfl(&ours, fcntl_getfl(&ours)? | OFlags::NONBLOCK)?;
    offer.receive(name.into(), theirs.as_fd());
    Ok(ours)
}

/// Gives our text to a program that pastes it.
fn send(clip: &Clip, name: &str, pipe: OwnedFd) -> Result<()> {
    let text = match name {
        OWN_TYPE => "",
        SECRET_TYPE => "secret",
        _ => &clip.text,
    };
    fcntl_setfl(&pipe, fcntl_getfl(&pipe)? - OFlags::NONBLOCK)?;
    Ok(File::from(pipe).write_all(text.as_bytes())?)
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let clipboard = &mut state.clipboard;
        let old = match event {
            // Comes whenever one of our windows gets the focus, and when something is copied while it has it.
            wl_data_device::Event::Selection { id } => {
                let old = std::mem::replace(&mut clipboard.offer, id);
                state.events.extend(clipboard.start_reading());
                old
            }
            wl_data_device::Event::Enter { id, .. } => std::mem::replace(&mut clipboard.dragged, id),
            wl_data_device::Event::Leave | wl_data_device::Event::Drop => clipboard.dragged.take(),
            _ => None,
        };
        if let Some(old) = old {
            old.destroy();
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Types::default()),
    ]);
}

impl Dispatch<WlDataOffer, Types> for State {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        types: &Types,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            types.0.lock().unwrap().push(mime_type);
        }
    }
}

impl Dispatch<WlDataSource, Arc<Clip>> for State {
    fn event(
        _: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        clip: &Arc<Clip>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let clip = clip.clone();
                // The other program can read slowly, or never. If it stops reading, that's its own decision.
                thread::spawn(move || drop(send(&clip, &mime_type, fd)));
            }
            // Something else was copied.
            wl_data_source::Event::Cancelled => source.destroy(),
            _ => {}
        }
    }
}

delegate_noop!(State: WlDataDeviceManager);

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn pipe() -> (OwnedFd, OwnedFd) {
        pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).unwrap()
    }

    fn reading(pipe: OwnedFd, secret: bool) -> Clipboard {
        Clipboard { reading: Some(Reading { pipe, text: Vec::new(), secret }), ..Clipboard::default() }
    }

    #[test]
    fn reads_text_that_arrives_in_parts() {
        let (ours, theirs) = pipe();
        let mut clipboard = reading(ours, true);
        assert_eq!(clipboard.read(), None);
        // In the middle of a character.
        rustix::io::write(&theirs, &"né".as_bytes()[..2]).unwrap();
        assert_eq!(clipboard.read(), None);
        rustix::io::write(&theirs, &"né".as_bytes()[2..]).unwrap();
        drop(theirs);
        let clip = Clip { text: "né".into(), secret: true };
        assert_eq!(clipboard.read(), Some(Event::ClipboardChanged(Some(clip))));
        assert!(clipboard.pipe().is_none());
    }

    #[test]
    fn gives_up_on_text_that_is_too_long() {
        let (ours, theirs) = pipe();
        let mut clipboard = reading(ours, false);
        let writer = thread::spawn(move || {
            let clip = Clip { text: "x".repeat(MAX_TEXT + 1), secret: false };
            send(&clip, "text/plain", theirs).is_ok()
        });
        while clipboard.pipe().is_some() {
            assert_eq!(clipboard.read(), None);
        }
        // It hears that nobody reads anymore, unless it was done already.
        writer.join().unwrap();
    }

    #[test]
    fn gives_text_to_other_programs() {
        for (name, expected) in [("UTF8_STRING", "pässword"), (SECRET_TYPE, "secret"), (OWN_TYPE, "")] {
            let (ours, theirs) = pipe();
            send(&Clip { text: "pässword".into(), secret: true }, name, theirs).unwrap();
            let mut text = String::new();
            File::from(ours).read_to_string(&mut text).unwrap();
            assert_eq!(text, expected);
        }
    }
}
