use super::tray::Event;
use async_channel::Sender;
use std::io;

// Claim before initializing GPUI or opening HID. The OS releases the name on exit.
#[cfg(windows)]
pub fn claim(tx: Sender<Event>) -> io::Result<bool> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
            System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
        },
        core::w,
    };

    // Auto-reset keeps a launch signalled even before the listener starts waiting.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, w!("Local\\VGNLab.VGNTools.Show")) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: CreateEventW returned a new, non-null handle owned by this process.
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    if existing {
        if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        return Ok(false);
    }
    std::thread::Builder::new()
        .name("vgn-activate".into())
        .spawn(move || {
            while unsafe { WaitForSingleObject(event.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
                if tx.send_blocking(Event::Show).is_err() {
                    break;
                }
            }
        })?;
    Ok(true)
}

#[cfg(target_os = "linux")]
pub fn claim(tx: Sender<Event>) -> io::Result<bool> {
    use std::os::{
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixDatagram},
    };
    // Abstract sockets need no runtime directory or stale lock-file cleanup.
    let name = format!("vgn-tools.{}", unsafe { libc::geteuid() });
    let addr = SocketAddr::from_abstract_name(name.as_bytes())?;
    let socket = match UnixDatagram::bind_addr(&addr) {
        Ok(socket) => socket,
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            UnixDatagram::unbound()?.send_to_addr(b"S", &addr)?;
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    std::thread::Builder::new()
        .name("vgn-activate".into())
        .spawn(move || {
            let mut buf = [0; 2];
            while let Ok(n) = socket.recv(&mut buf) {
                if &buf[..n] == b"S" && tx.send_blocking(Event::Show).is_err() {
                    break;
                }
            }
        })?;
    Ok(true)
}
