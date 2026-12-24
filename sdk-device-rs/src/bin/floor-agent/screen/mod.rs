//! This device's screen, for Floor Connect: `floor-agent screenshot` makes a picture of it, and
//! `floor-agent screen` shows it live and takes the mouse and the keyboard. Both run as the
//! `[connect]` user, so they see that user's desktop and no other.

mod keys;
mod picture;
mod rfb;
mod wayland;
mod x11;

use std::collections::BTreeSet;
use std::fs::File;
use std::os::fd::BorrowedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, ftruncate, memfd_create};

pub use rfb::{Hands, serve};

use picture::Frame;

/// A desktop's screen.
pub trait Screen {
    /// The picture as it is now. `frame` holds the last one, and takes the new one's size.
    fn grab(&mut self, frame: &mut Frame) -> Result<(), String>;
    /// Whether anything may have changed since the last picture.
    fn changed(&mut self) -> Result<bool, String>;
    /// What to wait on for a change.
    fn fd(&self) -> BorrowedFd<'_>;
    fn input(&self) -> Result<Box<dyn Input>, String>;
}

/// A desktop's mouse and keyboard. Dropped, it lets go of everything.
pub trait Input: Send {
    /// The mouse is at this pixel of the picture, with these buttons down (as VNC counts them).
    fn pointer(&mut self, x: u16, y: u16, buttons: u16) -> Result<(), String>;
    /// A key went down or up, by the symbol it types.
    fn key(&mut self, symbol: u32, down: bool) -> Result<(), String>;
    /// Turn on a screen that went off by itself.
    fn wake(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// Memory that a display server can be given.
fn shared_memory(size: usize) -> Result<File, String> {
    let made = memfd_create("floor-agent", MemfdFlags::CLOEXEC)
        .and_then(|m| ftruncate(&m, size as u64).map(|()| m));
    made.map(File::from)
        .map_err(|e| format!("no memory for the picture: {e}"))
}

/// Until one of `fds` has something to read, or the time is up.
fn wait_for(fds: &[BorrowedFd<'_>], at_most: Option<Duration>) -> Result<(), String> {
    let mut fds: Vec<PollFd<'_>> = fds
        .iter()
        .map(|f| PollFd::from_borrowed_fd(*f, PollFlags::IN))
        .collect();
    let time = at_most.map(|d| Timespec {
        tv_sec: d.as_secs() as i64,
        tv_nsec: d.subsec_nanos().into(),
    });
    match poll(&mut fds, time.as_ref()) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(e) => Err(format!("poll: {e}")),
    }
}

/// Where this user's desktops may be.
#[derive(Default, Debug)]
struct Found {
    wayland: BTreeSet<PathBuf>,
    x11: BTreeSet<u32>,
    /// Files with keys to X servers.
    keys: BTreeSet<PathBuf>,
}

impl Found {
    /// From what the user's programs were started with.
    fn learn(&mut self, environ: &[u8]) {
        let var = |name: &str| {
            let of = |v: &'_ [u8]| -> Option<PathBuf> {
                let v = v.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
                (!v.is_empty()).then(|| std::ffi::OsStr::from_bytes(v).into())
            };
            environ.split(|b| *b == 0).find_map(of)
        };
        if let Some(socket) = var("WAYLAND_DISPLAY") {
            // An absolute one stands alone.
            let dir = var("XDG_RUNTIME_DIR").unwrap_or_default();
            let socket = dir.join(socket);
            if socket.is_absolute() {
                self.wayland.insert(socket);
            }
        }
        let display = var("DISPLAY");
        if let Some(n) = display.as_deref().and_then(Path::to_str).and_then(local) {
            self.x11.insert(n);
            self.keys.extend(var("XAUTHORITY"));
        }
    }

    fn look() -> Self {
        let mut found = Self::default();
        let me = rustix::process::geteuid();
        // Root may look at anyone's, and only root's own shell gets here as root.
        let mine = |of: u32| me.is_root() || of == me.as_raw();
        let entries = |dir: &str| std::fs::read_dir(dir).into_iter().flatten().flatten();
        for p in entries("/proc") {
            let is_process = p.file_name().as_bytes().iter().all(u8::is_ascii_digit);
            if is_process && p.metadata().is_ok_and(|m| mine(m.uid())) {
                let environ = std::fs::read(p.path().join("environ"));
                found.learn(&environ.unwrap_or_default());
            }
        }
        // A desktop none of whose programs could be asked.
        for dir in entries("/run/user").filter(|d| d.metadata().is_ok_and(|m| mine(m.uid()))) {
            for socket in entries(&dir.path().to_string_lossy()) {
                let name = socket.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("wayland-") && !name.ends_with(".lock") {
                    found.wayland.insert(socket.path());
                }
            }
        }
        for socket in entries("/tmp/.X11-unix") {
            let name = socket.file_name();
            let number = name.to_str().and_then(|n| n.strip_prefix('X'));
            found.x11.extend(number.and_then(|n| n.parse::<u32>().ok()));
        }
        if let Some(home) = std::env::var_os("HOME") {
            found.keys.insert(Path::new(&home).join(".Xauthority"));
        }
        found.wayland.retain(|s| s.exists());
        found
    }
}

/// The number of a display on this device. Not `localhost:10`, which is someone's own screen at
/// the other end of an ssh connection.
fn local(display: &str) -> Option<u32> {
    let rest = display
        .strip_prefix("unix:")
        .or_else(|| display.strip_prefix(':'))?;
    rest.split('.').next()?.parse().ok()
}

/// This user's desktop.
pub fn open() -> Result<Box<dyn Screen>, String> {
    let found = Found::look();
    let mut why = None;
    for socket in &found.wayland {
        match wayland::Wayland::open(socket, true) {
            Ok(s) => return Ok(Box::new(s)),
            Err(e) => why = Some(e),
        }
    }
    let keys: Vec<PathBuf> = found.keys.into_iter().collect();
    let mut someone_elses = false;
    for number in found.x11 {
        let at = x11::Display {
            number,
            keys: keys.clone(),
        };
        if at.connect().is_err() {
            someone_elses = true;
            continue;
        }
        match x11::X11::open(&at, true) {
            Ok(s) => return Ok(Box::new(s)),
            // What's behind an X server for old programs is the Wayland desktop.
            Err(e) => why = why.or(Some(e)),
        }
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "this user".into());
    Err(match why {
        Some(e) => format!("couldn't open {user}'s screen: {e}"),
        None if someone_elses => format!(
            "the desktop open on this device isn't {user}'s: name the user it runs as under [connect] in /etc/floor/agent.toml"
        ),
        None => format!("{user} has no desktop open on this device"),
    })
}

/// A JPEG of the screen as it is now, its longer side at most `max_side` pixels (0: as it is).
pub fn screenshot(max_side: usize) -> Result<Vec<u8>, String> {
    let mut frame = Frame::default();
    open()?.grab(&mut frame)?;
    let frame = frame.shrunk(max_side);
    frame.jpeg(frame.whole(), 85, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_devices_screens_count() {
        assert_eq!(local(":0"), Some(0));
        assert_eq!(local(":1.0"), Some(1));
        assert_eq!(local("unix:2"), Some(2));
        assert_eq!(local("localhost:10.0"), None, "ssh -X");
        assert_eq!(local("10.0.0.7:0"), None);
        assert_eq!(local(""), None);
    }

    #[test]
    fn desktops_are_found_from_what_runs_in_them() {
        let mut found = Found::default();
        found.learn(b"HOME=/home/pi\0XDG_RUNTIME_DIR=/run/user/1000\0WAYLAND_DISPLAY=wayland-0\0");
        found.learn(b"WAYLAND_DISPLAY=wayland-7\0");
        found.learn(b"DISPLAY=:0\0XAUTHORITY=/home/pi/.Xauthority\0NOT_DISPLAY=:9\0");
        found.learn(b"DISPLAY=localhost:10.0\0XAUTHORITY=/tmp/ssh\0");
        found.learn(b"");
        assert_eq!(
            found.wayland,
            [PathBuf::from("/run/user/1000/wayland-0")].into()
        );
        assert_eq!(found.x11, [0].into());
        assert_eq!(found.keys, [PathBuf::from("/home/pi/.Xauthority")].into());
    }
}
