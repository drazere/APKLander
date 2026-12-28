// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection to the bridge inside Android.

use std::{
    io::{IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    path::Path,
};

use rustix::{
    io::Errno,
    net::{
        AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
        SendAncillaryMessage, SendFlags, SocketAddrUnix, SocketFlags, SocketType, connect, recvmsg, send,
        sendmsg, socket_with,
    },
};

use crate::{
    Result,
    protocol::{FromBridge, MAX_MESSAGE, MAX_PLANES, ToBridge, VERSION},
};

pub struct Bridge(OwnedFd);

impl Bridge {
    pub fn connect(path: &Path) -> Result<Self> {
        let socket = socket_with(AddressFamily::UNIX, SocketType::SEQPACKET, SocketFlags::CLOEXEC, None)?;
        connect(&socket, &SocketAddrUnix::new(path)?).map_err(|e| {
            format!("can't reach the bridge at {}: {e}. Is it running in Android?", path.display())
        })?;
        let bridge = Self(socket);
        bridge.send(&ToBridge::Hello { version: VERSION })?;
        Ok(bridge)
    }

    pub fn send(&self, message: &ToBridge) -> Result<()> {
        send(&self.0, &message.encode(), SendFlags::NOSIGNAL).map_err(|e| format!("lost the bridge: {e}"))?;
        Ok(())
    }

    /// Android can then read the file, even if it's in a folder that Android doesn't see.
    pub fn send_with_file(&self, message: &ToBridge, file: BorrowedFd) -> Result<()> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = SendAncillaryBuffer::new(&mut space);
        let files = [file];
        ancillary.push(SendAncillaryMessage::ScmRights(&files));
        let data = message.encode();
        sendmsg(&self.0, &[IoSlice::new(&data)], &mut ancillary, SendFlags::NOSIGNAL)
            .map_err(|e| format!("lost the bridge: {e}"))?;
        Ok(())
    }

    /// The next message, or `None` if none is waiting.
    pub fn receive(&self) -> Result<Option<FromBridge>> {
        let mut data = [0; MAX_MESSAGE];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_PLANES))];
        let mut ancillary = RecvAncillaryBuffer::new(&mut space);
        let flags = RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT;
        let message = match recvmsg(&self.0, &mut [IoSliceMut::new(&mut data)], &mut ancillary, flags) {
            Err(Errno::AGAIN) => return Ok(None),
            result => result?,
        };
        if message.bytes == 0 {
            return Err("the bridge in Android has stopped".into());
        }
        let fds = ancillary
            .drain()
            .filter_map(|m| if let RecvAncillaryMessage::ScmRights(fds) = m { Some(fds) } else { None })
            .flatten()
            .collect();
        FromBridge::decode(&data[..message.bytes], fds).map(Some)
    }
}

impl AsFd for Bridge {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
