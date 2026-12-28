// SPDX-License-Identifier: GPL-3.0-or-later
//! Usage: gpu-frames-host SOCKET SECONDS
use std::{
    collections::HashMap,
    error::Error,
    io::IoSliceMut,
    mem::MaybeUninit,
    os::{
        fd::{AsFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    net::{
        AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendFlags,
        SocketAddrUnix, SocketType, connect, recvmsg, send, socket,
    },
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_compositor::WlCompositor,
        wl_registry::{self, WlRegistry},
        wl_surface::WlSurface,
    },
};
use wayland_protocols::{
    wp::linux_dmabuf::zv1::client::{
        zwp_linux_buffer_params_v1::{Flags, ZwpLinuxBufferParamsV1},
        zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
    },
    xdg::shell::client::{
        xdg_surface::{self, XdgSurface},
        xdg_toplevel::{self, XdgToplevel},
        xdg_wm_base::{self, XdgWmBase},
    },
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// A buffer handle as Android's `AHardwareBuffer_sendHandleToUnixSocket` writes it, holding a
/// handle from the minigbm allocator.
#[derive(Debug)]
struct Frame {
    id: u64,
    width: u32,
    height: u32,
    fourcc: u32,
    modifier: u64,
    planes: Vec<(u32, u32)>, // offset, stride
}

impl Frame {
    fn parse(words: &[u32], fds: usize) -> Result<Self> {
        const HEADER: usize = 13;
        const MAX_PLANES: usize = 4;
        if words.first() != Some(&u32::from_be_bytes(*b"GB01")) {
            return Err(format!("unexpected header {words:x?}").into());
        }
        let handle = &words[HEADER..];
        // The number of unused file descriptor slots before the plane data varies between minigbm
        // versions, so find the pixel format and read around it.
        let format = handle
            .iter()
            .position(|w| matches!(&w.to_le_bytes(), b"AB24" | b"XB24" | b"AR24" | b"XR24"))
            .ok_or_else(|| format!("no pixel format in {handle:x?}"))?;
        let planes = format
            .checked_sub(3 + 3 * MAX_PLANES)
            .ok_or("handle too short")?;
        Ok(Self {
            id: u64::from(words[7]) << 32 | u64::from(words[8]),
            width: words[1],
            height: words[2],
            fourcc: handle[format],
            modifier: u64::from(handle[format + 2]) | u64::from(handle[format + 3]) << 32,
            planes: (0..fds.min(MAX_PLANES))
                .map(|p| (handle[planes + MAX_PLANES + p], handle[planes + p]))
                .filter(|&(_, stride)| stride != 0)
                .collect(),
        })
    }
}

struct App {
    socket: OwnedFd,
    configured: bool,
    closed: bool,
    released: u64,
}

impl Dispatch<WlBuffer, u64> for App {
    fn event(
        app: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        id: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            app.released += 1;
            // If Android has gone away, the main loop notices.
            let _ = send(&app.socket, &id.to_ne_bytes(), SendFlags::NOSIGNAL);
        }
    }
}

impl Dispatch<XdgWmBase, ()> for App {
    fn event(
        _: &mut Self,
        base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for App {
    fn event(
        app: &mut Self,
        s: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            s.ack_configure(serial);
            app.configured = true;
        }
    }
}

impl Dispatch<XdgToplevel, ()> for App {
    fn event(
        app: &mut Self,
        _: &XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = e {
            app.closed = true;
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for App {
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

delegate_noop!(App: WlCompositor);
delegate_noop!(App: ignore WlSurface);
delegate_noop!(App: ignore ZwpLinuxDmabufV1);
delegate_noop!(App: ignore ZwpLinuxBufferParamsV1);

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [path, seconds] = args.as_slice() else {
        return Err("usage: gpu-frames-host SOCKET SECONDS".into());
    };
    let run_for = Duration::from_secs(seconds.to_str().ok_or("bad SECONDS")?.parse()?);

    let socket = socket(AddressFamily::UNIX, SocketType::SEQPACKET, None)?;
    connect(&socket, &SocketAddrUnix::new(path.as_bytes())?)?;

    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&connection)?;
    let qh = queue.handle();
    let compositor: WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let base: XdgWmBase = globals.bind(&qh, 1..=6, ())?;
    let dmabuf: ZwpLinuxDmabufV1 = globals.bind(&qh, 3..=3, ())?;

    let surface = compositor.create_surface(&qh, ());
    let toplevel = base
        .get_xdg_surface(&surface, &qh, ())
        .get_toplevel(&qh, ());
    toplevel.set_title("apklander-probe".into());
    toplevel.set_app_id("io.github.drazere.APKLander.Probe".into());
    surface.commit();

    let mut app = App {
        socket,
        configured: false,
        closed: false,
        released: 0,
    };
    while !app.configured {
        queue.blocking_dispatch(&mut app)?;
    }

    let mut buffers: HashMap<u64, WlBuffer> = HashMap::new();
    let mut frames = 0u32;
    let start = Instant::now();
    let mut first_frame = None;
    let mut second = (0, 0u32); // which second, frames in it
    let mut per_second = Vec::new();

    while !app.closed && start.elapsed() < run_for {
        queue.dispatch_pending(&mut app)?;
        connection.flush()?;
        let Some(guard) = connection.prepare_read() else {
            continue;
        };
        let (wayland_ready, socket_ready) = {
            let wayland_fd = guard.connection_fd();
            let mut fds = [
                PollFd::from_borrowed_fd(wayland_fd, PollFlags::IN),
                PollFd::new(&app.socket, PollFlags::IN),
            ];
            poll(
                &mut fds,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: 100_000_000,
                }),
            )?;
            (!fds[0].revents().is_empty(), !fds[1].revents().is_empty())
        };
        if wayland_ready {
            guard.read()?;
        } else {
            drop(guard);
        }
        if !socket_ready {
            continue;
        }

        let mut data = [0u8; 1024];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(16))];
        let mut ancillary = RecvAncillaryBuffer::new(&mut space);
        let message = recvmsg(
            &app.socket,
            &mut [IoSliceMut::new(&mut data)],
            &mut ancillary,
            RecvFlags::CMSG_CLOEXEC,
        )?;
        if message.bytes == 0 {
            println!("android disconnected");
            break;
        }
        let fds: Vec<OwnedFd> = ancillary
            .drain()
            .filter_map(|m| match m {
                RecvAncillaryMessage::ScmRights(fds) => Some(fds),
                _ => None,
            })
            .flatten()
            .collect();
        let words: Vec<u32> = data[..message.bytes]
            .as_chunks()
            .0
            .iter()
            .map(|c| u32::from_ne_bytes(*c))
            .collect();
        let frame = Frame::parse(&words, fds.len())?;

        let buffer = buffers.entry(frame.id).or_insert_with(|| {
            println!(
                "new buffer {:x}: {}x{} {} modifier={:#x} planes={:?} fds={}",
                frame.id,
                frame.width,
                frame.height,
                String::from_utf8_lossy(&frame.fourcc.to_le_bytes()),
                frame.modifier,
                frame.planes,
                fds.len()
            );
            let params = dmabuf.create_params(&qh, ());
            for (index, ((offset, stride), fd)) in frame.planes.iter().zip(&fds).enumerate() {
                let (high, low) = ((frame.modifier >> 32) as u32, frame.modifier as u32);
                params.add(fd.as_fd(), index as u32, *offset, *stride, high, low);
            }
            params.create_immed(
                frame.width as i32,
                frame.height as i32,
                frame.fourcc,
                Flags::empty(),
                &qh,
                frame.id,
            )
        });
        surface.attach(Some(buffer), 0, 0);
        surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        surface.commit();
        frames += 1;
        let now = start.elapsed().as_secs();
        if now != second.0 {
            per_second.push(second.1);
            per_second.resize(now as usize, 0);
            second = (now, 0);
        }
        second.1 += 1;
        first_frame.get_or_insert_with(|| start.elapsed());
    }

    println!("frames in each second: {per_second:?}");
    println!(
        "frames={frames} buffers={} released={} first_frame={first_frame:?} ran_for={:?}",
        buffers.len(),
        app.released,
        start.elapsed()
    );
    Ok(())
}
