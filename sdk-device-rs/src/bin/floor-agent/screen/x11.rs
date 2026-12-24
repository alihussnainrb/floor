//! The screen, the mouse and the keyboard of an X11 desktop (Xorg).

use std::collections::HashMap;
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::damage::{ConnectionExt as _, ReportLevel};
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, ImageFormat, ImageOrder,
    KEY_PRESS_EVENT, KEY_RELEASE_EVENT, KeyButMask, MOTION_NOTIFY_EVENT, ScreenSaver,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::{DefaultStream, RustConnection};

use super::picture::{Format, Frame};
use super::{Input, Screen, keys};

/// How often to ask where the mouse is: moving it changes nothing else.
const POINTER_EVERY: Duration = Duration::from_millis(80);

/// Where an X server is, and the files that may hold the key to it.
#[derive(Clone, Debug)]
pub struct Display {
    pub number: u32,
    pub keys: Vec<PathBuf>,
}

fn said(e: impl std::fmt::Display) -> String {
    format!("the X server: {e}")
}

impl Display {
    pub fn connect(&self) -> Result<RustConnection, String> {
        let path = format!("/tmp/.X11-unix/X{}", self.number);
        // With each key there is, then without: a server can let its own user in.
        let mut keys: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        for file in &self.keys {
            let known = std::fs::read(file).map(|f| cookies(&f, self.number));
            keys.extend(known.unwrap_or_default());
        }
        keys.push((Vec::new(), Vec::new()));
        let mut why = String::new();
        for (name, key) in keys {
            let stream = UnixStream::connect(&path).map_err(|e| format!("{path}: {e}"))?;
            let (stream, _) = DefaultStream::from_unix_stream(stream).map_err(said)?;
            match RustConnection::connect_to_stream_with_auth_info(stream, 0, name, key) {
                Ok(c) => return Ok(c),
                Err(e) => why = said(e),
            }
        }
        Err(why)
    }
}

/// The cookies for display `number` in an `.Xauthority` file: each a protocol's name and data.
fn cookies(file: &[u8], number: u32) -> Vec<(Vec<u8>, Vec<u8>)> {
    fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (len, after) = rest.split_first_chunk::<2>()?;
        let len = usize::from(u16::from_be_bytes(*len));
        let field = after.get(..len)?;
        *rest = &after[len..];
        Some(field)
    }
    let mut found = Vec::new();
    let mut rest = file;
    // Of each: the kind of address, the address, the display, the protocol and its data.
    while let Some((_, after)) = rest.split_first_chunk::<2>() {
        rest = after;
        let mut next = || field(&mut rest);
        let (Some(_), Some(display), Some(name), Some(data)) = (next(), next(), next(), next())
        else {
            break;
        };
        if display.is_empty() || display == number.to_string().as_bytes() {
            found.push((name.to_vec(), data.to_vec()));
        }
    }
    found
}

/// Memory the X server puts the picture in.
struct Shared {
    segment: u32,
    memory: File,
    size: usize,
}

pub struct X11 {
    conn: RustConnection,
    at: Display,
    root: u32,
    format: Format,
    /// What a row's bytes are a multiple of.
    pad: usize,
    shared: Option<Shared>,
    can_share: bool,
    damage: Option<u32>,
    dirty: bool,
    /// Draw the mouse, which isn't part of the picture.
    cursor: Option<(i16, i16)>,
    looked: Instant,
    row: Vec<u8>,
}

impl X11 {
    pub fn open(at: &Display, cursor: bool) -> Result<Self, String> {
        let conn = at.connect()?;
        let setup = conn.setup();
        let screen = &setup.roots[0];
        let (root, depth) = (screen.root, screen.root_depth);
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == screen.root_visual);
        let pixmap = setup.pixmap_formats.iter().find(|f| f.depth == depth);
        let (Some(visual), Some(pixmap)) = (visual, pixmap) else {
            return Err("the X server doesn't say what its pixels are".into());
        };
        let little = setup.image_byte_order == ImageOrder::LSB_FIRST;
        let format = match (pixmap.bits_per_pixel, visual.red_mask, visual.green_mask) {
            (32, 0xff_0000, 0xff00) if little => Format::Bgrx,
            (32, 0xff, 0xff00) if little => Format::Rgbx,
            (32, 0x3ff0_0000, 0xf_fc00) if little => Format::Bgr10,
            (32, 0x3ff, 0xf_fc00) if little => Format::Rgb10,
            (16, 0xf800, 0x7e0) if little => Format::Bgr565,
            _ => {
                return Err(format!(
                    "floor-agent can't read a screen with {depth} bits a pixel"
                ));
            }
        };
        let pad = usize::from(pixmap.scanline_pad / 8).max(1);

        let has = |name| conn.extension_information(name).ok().flatten().is_some();
        let asked = conn.query_extension(b"XWAYLAND").map_err(said)?;
        let mut xwayland = asked.reply().map_err(said)?.present;
        if has("RANDR") {
            // Xwayland before 23.1 only shows in its outputs' names.
            let outputs = conn
                .randr_get_screen_resources_current(root)
                .ok()
                .and_then(|c| c.reply().ok());
            for o in outputs.iter().flat_map(|r| &r.outputs) {
                let info = conn.randr_get_output_info(*o, 0).ok();
                let name = info.and_then(|c| c.reply().ok()).map(|i| i.name);
                xwayland |= name.is_some_and(|n| n.starts_with(b"XWAYLAND"));
            }
        }
        if xwayland {
            return Err("this X server is only for old programs on a Wayland desktop".into());
        }

        // Xorg's own screen saver can cover the picture with black.
        let _ = conn.force_screen_saver(ScreenSaver::RESET);

        // Without these the picture is asked for more often, and comes slower.
        let can_share = has("MIT-SHM")
            && conn
                .shm_query_version()
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|v| (v.major_version, v.minor_version) >= (1, 2));
        let has_cursor = cursor
            && has("XFIXES")
            && conn
                .xfixes_query_version(5, 0)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some();
        let mut damage = None;
        if has("DAMAGE")
            && conn
                .damage_query_version(1, 1)
                .is_ok_and(|c| c.reply().is_ok())
        {
            let id = conn.generate_id().map_err(said)?;
            let made = conn.damage_create(id, root, ReportLevel::NON_EMPTY);
            if made.is_ok_and(|c| c.check().is_ok()) {
                damage = Some(id);
            }
        }
        Ok(Self {
            conn,
            at: at.clone(),
            root,
            format,
            pad,
            shared: None,
            can_share,
            damage,
            dirty: true,
            cursor: has_cursor.then_some((0, 0)),
            looked: Instant::now(),
            row: Vec::new(),
        })
    }

    /// Memory for `size` bytes that the X server can write in.
    fn share(&mut self, size: usize) -> Result<(), String> {
        if self.shared.as_ref().is_some_and(|s| s.size == size) {
            return Ok(());
        }
        if let Some(old) = self.shared.take() {
            let _ = self.conn.shm_detach(old.segment);
        }
        let memory = super::shared_memory(size)?;
        let segment = self.conn.generate_id().map_err(said)?;
        let theirs = memory.try_clone().map_err(said)?;
        self.conn
            .shm_attach_fd(segment, theirs, false)
            .map_err(said)?
            .check()
            .map_err(said)?;
        self.shared = Some(Shared {
            segment,
            memory,
            size,
        });
        Ok(())
    }

    fn read(&mut self, frame: &mut Frame) -> Result<(), String> {
        let (w, h) = (frame.width, frame.height);
        let stride = (w * self.format.bytes()).next_multiple_of(self.pad);
        if self.can_share && self.share(stride * h).is_err() {
            self.can_share = false;
        }
        let whole = |conn: &RustConnection| -> Result<Vec<u8>, String> {
            let asked = conn.get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                w as u16,
                h as u16,
                !0,
            );
            Ok(asked.map_err(said)?.reply().map_err(said)?.data)
        };
        let Some(shared) = self.shared.as_ref().filter(|_| self.can_share) else {
            let data = whole(&self.conn)?;
            for (y, from) in data.chunks_exact(stride).take(h).enumerate() {
                self.format.read(from, frame.row_mut(0, y, w));
            }
            return Ok(());
        };
        self.conn
            .shm_get_image(
                self.root,
                0,
                0,
                w as u16,
                h as u16,
                !0,
                ImageFormat::Z_PIXMAP.into(),
                shared.segment,
                0,
            )
            .map_err(said)?
            .reply()
            .map_err(said)?;
        if self.format == Format::Bgrx && stride == w * 4 {
            return shared.memory.read_exact_at(&mut frame.px, 0).map_err(said);
        }
        self.row.resize(stride, 0);
        for y in 0..h {
            let at = (y * stride) as u64;
            shared
                .memory
                .read_exact_at(&mut self.row, at)
                .map_err(said)?;
            self.format.read(&self.row, frame.row_mut(0, y, w));
        }
        Ok(())
    }

    fn draw_cursor(&mut self, frame: &mut Frame) -> Result<(), String> {
        let asked = self.conn.xfixes_get_cursor_image().map_err(said)?;
        // Without a mouse there may be none.
        let Ok(c) = asked.reply() else { return Ok(()) };
        self.cursor = Some((c.x, c.y));
        let left = i32::from(c.x) - i32::from(c.xhot);
        let top = i32::from(c.y) - i32::from(c.yhot);
        for (i, argb) in c.cursor_image.iter().enumerate() {
            let (dx, dy) = (i % usize::from(c.width), i / usize::from(c.width));
            let place = |at: i32, by: usize, end: usize| {
                usize::try_from(at + by as i32).ok().filter(|p| *p < end)
            };
            let (Some(x), Some(y)) = (place(left, dx, frame.width), place(top, dy, frame.height))
            else {
                continue;
            };
            let [b, g, r, a] = argb.to_le_bytes();
            let under = 255 - u32::from(a);
            for (to, over) in frame.row_mut(x, y, 1).iter_mut().zip([b, g, r]) {
                // Its colours have the alpha in them already.
                *to = (u32::from(over) + (u32::from(*to) * under + 127) / 255).min(255) as u8;
            }
        }
        Ok(())
    }
}

impl Screen for X11 {
    fn grab(&mut self, frame: &mut Frame) -> Result<(), String> {
        // What changes from here on is for the next time.
        self.dirty = false;
        if let Some(d) = self.damage {
            self.conn
                .damage_subtract(d, x11rb::NONE, x11rb::NONE)
                .map_err(said)?;
        }
        let size = self.conn.get_geometry(self.root).map_err(said)?;
        let size = size.reply().map_err(said)?;
        let (w, h) = (usize::from(size.width), usize::from(size.height));
        if (frame.width, frame.height) != (w, h) {
            *frame = Frame::new(w, h);
        }
        self.read(frame)?;
        if self.cursor.is_some() {
            self.draw_cursor(frame)?;
        }
        Ok(())
    }

    fn changed(&mut self) -> Result<bool, String> {
        // Nothing will tell: it has to be looked at.
        self.dirty |= self.damage.is_none();
        while let Some(event) = self.conn.poll_for_event().map_err(said)? {
            self.dirty |= matches!(event, Event::DamageNotify(_));
        }
        if let Some(was) = self.cursor
            && !self.dirty
            && self.looked.elapsed() >= POINTER_EVERY
        {
            self.looked = Instant::now();
            let p = self.conn.query_pointer(self.root).map_err(said)?;
            let p = p.reply().map_err(said)?;
            self.dirty = (p.root_x, p.root_y) != was;
        }
        Ok(self.dirty)
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.conn.stream().as_fd()
    }

    fn input(&self) -> Result<Box<dyn Input>, String> {
        Ok(Box::new(Hands::new(self.at.connect()?)?))
    }
}

/// A mouse and a keyboard, on a connection of their own.
struct Hands {
    conn: RustConnection,
    root: u32,
    buttons: u16,
    /// The modifiers that are down, by symbol: the key that is.
    held: HashMap<u32, u8>,
    first: u8,
    per_key: usize,
    /// Every key's symbols, one after another.
    symbols: Vec<u32>,
    /// Keys the layout doesn't use, for symbols it doesn't have. The one used longest ago first.
    spare: Vec<u8>,
    borrowed: Vec<u8>,
}

impl Hands {
    fn new(conn: RustConnection) -> Result<Self, String> {
        let there = conn.extension_information("XTEST").map_err(said)?;
        if there.is_none() {
            return Err("this X server takes no input from programs (no XTEST)".into());
        }
        let setup = conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let root = setup.roots[0].root;
        let mut hands = Self {
            conn,
            root,
            buttons: 0,
            held: HashMap::new(),
            first,
            per_key: 1,
            symbols: Vec::new(),
            spare: Vec::new(),
            borrowed: Vec::new(),
        };
        hands.read_layout(last - first + 1)?;
        let empty = |keys: &[u32]| keys.iter().all(|k| *k == 0);
        hands.spare = (first..=last)
            .filter(|k| empty(hands.symbols_of(*k)))
            .take(8)
            .collect();
        Ok(hands)
    }

    fn read_layout(&mut self, keys: u8) -> Result<(), String> {
        let asked = self.conn.get_keyboard_mapping(self.first, keys);
        let map = asked.map_err(said)?.reply().map_err(said)?;
        self.per_key = usize::from(map.keysyms_per_keycode).max(1);
        self.symbols = map.keysyms;
        Ok(())
    }

    fn symbols_of(&self, key: u8) -> &[u32] {
        let at = usize::from(key - self.first) * self.per_key;
        self.symbols.get(at..at + self.per_key).unwrap_or_default()
    }

    /// The key for `symbol` in the layout group in use, and whether it takes Shift.
    fn key_for(&self, symbol: u32, group: usize) -> Option<(u8, bool)> {
        for shift in [false, true] {
            let level = group * 2 + usize::from(shift);
            let at = self
                .symbols
                .chunks_exact(self.per_key)
                .position(|k| k.get(level) == Some(&symbol));
            if let Some(at) = at {
                return Some((self.first + u8::try_from(at).ok()?, shift));
            }
        }
        None
    }

    /// Put `symbol` on a key the layout doesn't use.
    fn borrow(&mut self, symbol: u32) -> Result<Option<u8>, String> {
        if self.spare.is_empty() {
            return Ok(None);
        }
        let key = self.spare.remove(0);
        self.spare.push(key);
        self.conn
            .change_keyboard_mapping(1, key, 2, &[symbol, symbol])
            .map_err(said)?;
        if !self.borrowed.contains(&key) {
            self.borrowed.push(key);
        }
        let at = usize::from(key - self.first) * self.per_key;
        if let Some(keys) = self.symbols.get_mut(at..at + self.per_key) {
            keys.fill(symbol);
        }
        Ok(Some(key))
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), String> {
        self.conn
            .xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0)
            .map_err(said)?;
        Ok(())
    }

    fn press(&self, key: u8, down: bool) -> Result<(), String> {
        let kind = if down {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        self.fake(kind, key, 0, 0)
    }
}

impl Input for Hands {
    fn pointer(&mut self, x: u16, y: u16, buttons: u16) -> Result<(), String> {
        let place = |n: u16| i16::try_from(n).unwrap_or(i16::MAX);
        self.fake(MOTION_NOTIFY_EVENT, 0, place(x), place(y))?;
        // X counts the same buttons from 1: left, middle, right, then the wheel four ways.
        for bit in (0..9).filter(|b| (self.buttons ^ buttons) >> b & 1 == 1) {
            let kind = if buttons >> bit & 1 == 1 {
                BUTTON_PRESS_EVENT
            } else {
                BUTTON_RELEASE_EVENT
            };
            self.fake(kind, bit + 1, 0, 0)?;
        }
        self.buttons = buttons;
        self.conn.flush().map_err(said)
    }

    fn key(&mut self, symbol: u32, down: bool) -> Result<(), String> {
        let Some(symbol) = keys::plain(symbol) else {
            return Ok(());
        };
        if keys::is_modifier(symbol) {
            if !down {
                if let Some(key) = self.held.remove(&symbol) {
                    self.press(key, false)?;
                }
            } else if let Some((key, _)) = self.key_for(symbol, 0) {
                self.press(key, true)?;
                self.held.insert(symbol, key);
            }
            return self.conn.flush().map_err(said);
        }
        if !down {
            return Ok(());
        }
        let now = self.conn.query_pointer(self.root).map_err(said)?;
        let now = u16::from(now.reply().map_err(said)?.mask);
        // The layout group is in the two bits above the buttons'.
        let group = usize::from(now >> 13 & 3).min(1);
        let found = match self.key_for(symbol, group) {
            Some(found) => Some(found),
            None => self.borrow(symbol)?.map(|key| (key, false)),
        };
        let Some((key, mut shift)) = found else {
            return Ok(());
        };
        if now & u16::from(KeyButMask::LOCK) != 0 && keys::is_letter(symbol) {
            shift = !shift;
        }
        let held = now & u16::from(KeyButMask::SHIFT) != 0;
        // The symbol was typed on another keyboard, whose Shift may not be ours.
        let around: Vec<u8> = if self.borrowed.contains(&key) || shift == held {
            Vec::new()
        } else if shift {
            self.key_for(keys::SHIFT_L, 0)
                .map(|k| k.0)
                .into_iter()
                .collect()
        } else {
            let shifts = [keys::SHIFT_L, keys::SHIFT_R];
            shifts
                .iter()
                .filter_map(|s| self.held.get(s).copied())
                .collect()
        };
        for s in &around {
            self.press(*s, shift)?;
        }
        self.press(key, true)?;
        self.press(key, false)?;
        for s in &around {
            self.press(*s, !shift)?;
        }
        self.conn.flush().map_err(said)
    }
}

impl Drop for Hands {
    /// Leave nothing pressed, and the keyboard as it was.
    fn drop(&mut self) {
        for key in std::mem::take(&mut self.held).into_values() {
            let _ = self.press(key, false);
        }
        for bit in (0..9).filter(|b| self.buttons >> b & 1 == 1) {
            let _ = self.fake(BUTTON_RELEASE_EVENT, bit + 1, 0, 0);
        }
        for key in &self.borrowed {
            let _ = self.conn.change_keyboard_mapping(1, *key, 1, &[0]);
        }
        // Until the server has taken it all: closing first could lose some.
        let _ = self.conn.get_input_focus().map(|c| c.reply());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_cookies_are_found() {
        let entry = |display: &str, data: &[u8]| {
            let mut e = 256u16.to_be_bytes().to_vec();
            for f in [b"gate", display.as_bytes(), b"MIT-MAGIC-COOKIE-1", data] {
                e.extend((f.len() as u16).to_be_bytes());
                e.extend(f);
            }
            e
        };
        let file = [entry("0", b"zero"), entry("1", b"one"), entry("", b"any")].concat();
        let data = |n| -> Vec<Vec<u8>> { cookies(&file, n).into_iter().map(|c| c.1).collect() };
        assert_eq!(data(0), [b"zero".to_vec(), b"any".to_vec()]);
        assert_eq!(data(7), [b"any".to_vec()]);
        // A file cut short, or something else altogether.
        assert_eq!(cookies(&file[..file.len() - 2], 1).len(), 1);
        assert!(cookies(b"#!/bin/sh\n", 0).is_empty());
    }
}
