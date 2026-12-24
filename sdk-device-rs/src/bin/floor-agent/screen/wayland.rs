//! The screens, the mouse and the keyboard of a Wayland desktop that lets programs at them: labwc
//! (Raspberry Pi OS), sway, Wayfire, cage and others built on wlroots. GNOME and KDE don't.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::{self, Transform, WlOutput};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1;
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_v1::{
    Mode, ZwlrOutputPowerV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    self as copy, ZwlrScreencopyFrameV1,
};
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::picture::{Format, Frame};
use super::{Input, Screen, keys, wait_for};

/// How long a desktop has to give its first picture.
const FIRST: Duration = Duration::from_secs(5);
/// A screen that refuses this often in a row is off. It's asked again now and then.
const REFUSALS: u32 = 5;
const ASK_AGAIN: Duration = Duration::from_millis(500);

fn said(e: impl std::fmt::Display) -> String {
    format!("the Wayland desktop: {e}")
}

/// What a picture is like, as the desktop says before it makes one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Layout {
    code: wl_shm::Format,
    format: Format,
    width: usize,
    height: usize,
    stride: usize,
}

/// Memory the desktop puts a picture in.
struct Shared {
    layout: Layout,
    memory: File,
    buffer: WlBuffer,
}

/// One monitor.
struct Monitor {
    /// The desktop's number for it.
    id: u32,
    output: WlOutput,
    /// Where it is on the desktop.
    x: i32,
    y: i32,
    transform: Transform,
    offered: Option<Layout>,
    shared: Option<Shared>,
    upside_down: bool,
    /// A picture was asked for and hasn't come.
    asked: Option<Instant>,
    /// A new one is in memory.
    ready: bool,
    /// There's been one.
    seen: bool,
    refused: u32,
    refused_at: Instant,
}

impl Monitor {
    /// Its size as it's looked at.
    fn size(&self) -> Option<(usize, usize)> {
        let l = &self.shared.as_ref()?.layout;
        Some(if sideways(self.transform) {
            (l.height, l.width)
        } else {
            (l.width, l.height)
        })
    }

    fn off(&self) -> bool {
        let silent = self.asked.is_some_and(|t| t.elapsed() >= FIRST);
        self.refused >= REFUSALS || (!self.seen && silent)
    }

    /// Put its picture in `frame`, `left` pixels from the left, the way it's looked at.
    fn read(&self, frame: &mut Frame, left: usize) -> Result<(), String> {
        let Some(Shared { layout, memory, .. }) = &self.shared else {
            return Ok(());
        };
        let (w, h) = (layout.width, layout.height);
        let mut raw = vec![0; w * layout.format.bytes()];
        let mut row = vec![0; w * 4];
        for y in 0..h {
            memory
                .read_exact_at(&mut raw, (y * layout.stride) as u64)
                .map_err(said)?;
            let y = if self.upside_down { h - 1 - y } else { y };
            if self.transform == Transform::Normal {
                layout.format.read(&raw, frame.row_mut(left, y, w));
                continue;
            }
            layout.format.read(&raw, &mut row);
            for (x, p) in row.as_chunks::<4>().0.iter().enumerate() {
                let (tx, ty) = upright(self.transform, x, y, w, h);
                frame.row_mut(left + tx, ty, 1).copy_from_slice(p);
            }
        }
        Ok(())
    }
}

fn sideways(t: Transform) -> bool {
    matches!(
        t,
        Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
    )
}

/// Where the pixel at `(x, y)` of a turned monitor's `w` by `h` memory is when looked at.
fn upright(t: Transform, x: usize, y: usize, w: usize, h: usize) -> (usize, usize) {
    match t {
        Transform::_90 => (h - 1 - y, x),
        Transform::_180 => (w - 1 - x, h - 1 - y),
        Transform::_270 => (y, w - 1 - x),
        Transform::Flipped => (w - 1 - x, y),
        Transform::Flipped90 => (y, x),
        Transform::Flipped180 => (x, h - 1 - y),
        Transform::Flipped270 => (h - 1 - y, w - 1 - x),
        _ => (x, y),
    }
}

/// A monitor's place in the one picture of them all, side by side.
#[derive(Clone, PartialEq, Debug)]
struct Placed {
    output: WlOutput,
    left: usize,
    width: usize,
    height: usize,
}

#[derive(Default)]
struct Desktop {
    cursor: bool,
    shm: Option<WlShm>,
    screencopy: Option<ZwlrScreencopyManagerV1>,
    seat: Option<WlSeat>,
    pointers: Option<ZwlrVirtualPointerManagerV1>,
    keyboards: Option<ZwpVirtualKeyboardManagerV1>,
    power: Option<ZwlrOutputPowerManagerV1>,
    monitors: Vec<Monitor>,
    failed: Option<String>,
}

impl Desktop {
    /// Ask for a picture of each monitor that owes none.
    fn ask(&mut self, qh: &QueueHandle<Self>) {
        let Some(manager) = &self.screencopy else {
            return;
        };
        for m in &mut self.monitors {
            let rests = m.off() && m.refused_at.elapsed() < ASK_AGAIN;
            if m.asked.is_none() && !m.ready && !rests {
                m.asked = Some(Instant::now());
                m.offered = None;
                manager.capture_output(i32::from(self.cursor), &m.output, qh, m.id);
            }
        }
    }

    /// The desktop said all about the picture it'll make: give it the memory.
    fn give(&mut self, frame: &ZwlrScreencopyFrameV1, id: u32, qh: &QueueHandle<Self>) {
        let monitor = self.monitors.iter_mut().find(|m| m.id == id);
        let (Some(m), Some(shm)) = (monitor, &self.shm) else {
            frame.destroy();
            return;
        };
        let Some(layout) = m.offered else {
            self.failed = Some("floor-agent can't read this desktop's kind of picture".into());
            return;
        };
        if m.shared.as_ref().is_none_or(|s| s.layout != layout) {
            if let Some(old) = m.shared.take() {
                old.buffer.destroy();
            }
            let size = layout.stride * layout.height;
            let memory = match super::shared_memory(size) {
                Ok(m) => m,
                Err(e) => {
                    self.failed = Some(e);
                    return;
                }
            };
            let pool = shm.create_pool(memory.as_fd(), size as i32, qh, ());
            let buffer = pool.create_buffer(
                0,
                layout.width as i32,
                layout.height as i32,
                layout.stride as i32,
                layout.code,
                qh,
                (),
            );
            pool.destroy();
            m.shared = Some(Shared {
                layout,
                memory,
                buffer,
            });
            m.seen = false;
        }
        if let Some(shared) = &m.shared {
            // The first one at once, and later ones once something changed.
            if m.seen && frame.version() >= 2 {
                frame.copy_with_damage(&shared.buffer);
            } else {
                frame.copy(&shared.buffer);
            }
        }
    }
}

pub struct Wayland {
    conn: Connection,
    queue: EventQueue<Desktop>,
    desktop: Desktop,
    /// For the mouse, which moves over the picture.
    placed: Arc<Mutex<Vec<Placed>>>,
}

impl Wayland {
    pub fn open(socket: &Path, cursor: bool) -> Result<Self, String> {
        let stream =
            UnixStream::connect(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
        let conn = Connection::from_socket(stream).map_err(said)?;
        let mut queue = conn.new_event_queue();
        let _registry = conn.display().get_registry(&queue.handle(), ());
        let mut desktop = Desktop {
            cursor,
            ..Desktop::default()
        };
        // What there is, then what each monitor is like.
        queue.roundtrip(&mut desktop).map_err(said)?;
        queue.roundtrip(&mut desktop).map_err(said)?;
        if desktop.screencopy.is_none() || desktop.shm.is_none() {
            return Err("this Wayland desktop doesn't let programs see the screen".into());
        }
        Ok(Self {
            conn,
            queue,
            desktop,
            placed: Arc::default(),
        })
    }

    /// Take in what the desktop said, waiting at most this long for it to say something.
    fn hear(&mut self, wait: Duration) -> Result<(), String> {
        let before = self
            .queue
            .dispatch_pending(&mut self.desktop)
            .map_err(said)?;
        self.desktop.ask(&self.queue.handle());
        self.conn.flush().map_err(said)?;
        if let Some(guard) = self.queue.prepare_read()
            && before == 0
        {
            wait_for(&[guard.connection_fd()], Some(wait))?;
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(said(e)),
            }
        }
        self.queue
            .dispatch_pending(&mut self.desktop)
            .map_err(said)?;
        self.conn.flush().map_err(said)?;
        self.desktop.failed.take().map_or(Ok(()), Err)
    }
}

impl Screen for Wayland {
    fn grab(&mut self, frame: &mut Frame) -> Result<(), String> {
        let until = Instant::now() + FIRST;
        // At first, and for a monitor that was just added.
        while self.desktop.monitors.iter().any(|m| !m.seen && !m.off()) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            self.hear(left)?;
        }
        let monitors = &mut self.desktop.monitors;
        monitors.sort_by_key(|m| (m.x, m.y));
        let mut placed = Vec::new();
        let mut left = 0;
        for m in monitors.iter().filter(|m| m.seen && !m.off()) {
            if let Some((width, height)) = m.size() {
                placed.push(Placed {
                    output: m.output.clone(),
                    left,
                    width,
                    height,
                });
                left += width;
            }
        }
        let height = placed.iter().map(|p| p.height).max();
        let Some(height) = height else {
            // It went off while someone looks: what they do turns it on again.
            if frame.width > 0 {
                return Ok(());
            }
            return Err("the desktop is there, but its screen is off".into());
        };
        let mut shown = self.placed.lock().expect("places lock");
        let moved = *shown != placed || (frame.width, frame.height) != (left, height);
        if moved {
            *frame = Frame::new(left, height);
            shown.clone_from(&placed);
        }
        drop(shown);
        for p in &placed {
            let m = monitors.iter_mut().find(|m| m.output == p.output);
            if let Some(m) = m.filter(|m| m.ready || moved) {
                m.read(frame, p.left)?;
                m.ready = false;
            }
        }
        self.desktop.ask(&self.queue.handle());
        self.conn.flush().map_err(said)
    }

    fn changed(&mut self) -> Result<bool, String> {
        self.hear(Duration::ZERO)?;
        Ok(self.desktop.monitors.iter().any(|m| m.ready))
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }

    fn input(&self) -> Result<Box<dyn Input>, String> {
        let d = &self.desktop;
        let (Some(seat), Some(pointers), Some(keyboards)) = (&d.seat, &d.pointers, &d.keyboards)
        else {
            return Err("this Wayland desktop takes no input from programs".into());
        };
        let qh = self.queue.handle();
        let mut hands = Hands {
            conn: self.conn.clone(),
            keyboard: keyboards.create_virtual_keyboard(seat, &qh, ()),
            qh,
            seat: seat.clone(),
            pointers: pointers.clone(),
            placed: self.placed.clone(),
            mice: HashMap::new(),
            started: Instant::now(),
            buttons: 0,
            pressed_on: None,
            held: Vec::new(),
            extra: Vec::new(),
        };
        hands.lay_out()?;
        Ok(Box::new(hands))
    }

    fn wake(&mut self) -> Result<(), String> {
        let (d, qh) = (&self.desktop, self.queue.handle());
        if let Some(power) = &d.power {
            for m in &d.monitors {
                let one = power.get_output_power(&m.output, &qh, ());
                one.set_mode(Mode::On);
                one.destroy();
            }
        }
        // Whatever turned it off hears that someone's there.
        if let (Some(seat), Some(pointers)) = (&d.seat, &d.pointers) {
            let mouse = pointers.create_virtual_pointer(Some(seat), &qh, ());
            for by in [1.0, -1.0] {
                mouse.motion(0, by, 0.0);
                mouse.frame();
            }
            mouse.destroy();
        }
        self.conn.flush().map_err(said)
    }
}

/// A mouse for each monitor, and a keyboard.
struct Hands {
    conn: Connection,
    qh: QueueHandle<Desktop>,
    seat: WlSeat,
    pointers: ZwlrVirtualPointerManagerV1,
    keyboard: ZwpVirtualKeyboardV1,
    placed: Arc<Mutex<Vec<Placed>>>,
    mice: HashMap<u32, ZwlrVirtualPointerV1>,
    started: Instant,
    buttons: u16,
    /// The mouse that pressed what's down: it lets go too.
    pressed_on: Option<ZwlrVirtualPointerV1>,
    held: Vec<u32>,
    /// Symbols a US keyboard doesn't have, on the keys from F13 on. The last one is the newest.
    extra: Vec<u32>,
}

/// F13 to F24: keys that exist everywhere and that hardly any keyboard has.
const EXTRA_KEYS: std::ops::RangeInclusive<u32> = 183..=194;

/// The bit each modifier has in a keymap made of the usual parts.
fn modifier_bit(symbol: u32) -> u32 {
    match symbol {
        keys::SHIFT_L | keys::SHIFT_R => 1,
        0xffe3 | 0xffe4 => 1 << 2,
        0xffe9 | 0xffea => 1 << 3,
        // Meta and Super.
        0xffe7 | 0xffe8 | 0xffeb | 0xffec => 1 << 6,
        _ => 0,
    }
}

fn keymap(extra: &[u32]) -> String {
    let mut map = String::from(
        "xkb_keymap {\n\
         xkb_keycodes { include \"evdev+aliases(qwerty)\" };\n\
         xkb_types { include \"complete\" };\n\
         xkb_compatibility { include \"complete\" };\n\
         xkb_symbols { include \"pc+us+inet(evdev)\"\n",
    );
    for (n, symbol) in extra.iter().enumerate() {
        let _ = writeln!(
            map,
            "replace key <FK{}> {{ [ {symbol:#x}, {symbol:#x} ] }};",
            13 + n
        );
    }
    map.push_str("};\n};\n");
    map
}

impl Hands {
    fn now(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    /// Tell the desktop which symbols our keys have.
    fn lay_out(&mut self) -> Result<(), String> {
        let mut map = keymap(&self.extra).into_bytes();
        map.push(0);
        let memory = super::shared_memory(map.len())?;
        memory.write_all_at(&map, 0).map_err(said)?;
        // 1: the text form of an XKB keymap.
        self.keyboard.keymap(1, memory.as_fd(), map.len() as u32);
        self.tell_modifiers(self.modifiers());
        self.conn.flush().map_err(said)
    }

    fn modifiers(&self) -> u32 {
        self.held.iter().fold(0, |all, s| all | modifier_bit(*s))
    }

    fn tell_modifiers(&self, held: u32) {
        self.keyboard.modifiers(held, 0, 0, 0);
    }

    fn mouse_on(&mut self, output: &WlOutput) -> ZwlrVirtualPointerV1 {
        let id = output.id().protocol_id();
        let make = || {
            let (seat, qh) = (Some(&self.seat), &self.qh);
            if self.pointers.version() >= 2 {
                self.pointers
                    .create_virtual_pointer_with_output(seat, Some(output), qh, ())
            } else {
                self.pointers.create_virtual_pointer(seat, qh, ())
            }
        };
        self.mice.entry(id).or_insert_with(make).clone()
    }

    fn let_go(&mut self, buttons: u16) {
        let Some(mouse) = &self.pressed_on else {
            return;
        };
        for (bit, code) in BUTTONS {
            if buttons & bit != 0 {
                mouse.button(self.now(), code, ButtonState::Released);
                mouse.frame();
            }
        }
    }
}

/// VNC's bit for each button, and Linux's number: left, middle, right, back and forward.
const BUTTONS: [(u16, u32); 5] = [
    (1, 0x110),
    (2, 0x112),
    (4, 0x111),
    (1 << 7, 0x113),
    (1 << 8, 0x114),
];

impl Input for Hands {
    fn pointer(&mut self, x: u16, y: u16, buttons: u16) -> Result<(), String> {
        let (x, y) = (usize::from(x), usize::from(y));
        let place = {
            let placed = self.placed.lock().expect("places lock");
            let on = placed.iter().find(|p| x < p.left + p.width);
            on.or(placed.last()).cloned()
        };
        let Some(p) = place else { return Ok(()) };
        let mouse = self.mouse_on(&p.output);
        let time = self.now();
        let within = |at: usize, end: usize| at.min(end.saturating_sub(1)) as u32;
        mouse.motion_absolute(
            time,
            within(x.saturating_sub(p.left), p.width),
            within(y, p.height),
            p.width as u32,
            p.height as u32,
        );
        mouse.frame();
        let pressed = buttons & !self.buttons;
        self.let_go(self.buttons & !buttons);
        for (bit, code) in BUTTONS {
            if pressed & bit != 0 {
                mouse.button(time, code, ButtonState::Pressed);
                mouse.frame();
                self.pressed_on = Some(mouse.clone());
            }
        }
        // The wheel comes as buttons too: up, down, left and right.
        for (bit, axis, steps) in [
            (1 << 3, Axis::VerticalScroll, -1),
            (1 << 4, Axis::VerticalScroll, 1),
            (1 << 5, Axis::HorizontalScroll, -1),
            (1 << 6, Axis::HorizontalScroll, 1),
        ] {
            if pressed & bit != 0 {
                mouse.axis_source(AxisSource::Wheel);
                mouse.axis_discrete(time, axis, f64::from(steps * 15), steps);
                mouse.frame();
            }
        }
        self.buttons = buttons;
        self.conn.flush().map_err(said)
    }

    fn key(&mut self, symbol: u32, down: bool) -> Result<(), String> {
        let Some(symbol) = keys::plain(symbol) else {
            return Ok(());
        };
        let time = self.now();
        if keys::is_modifier(symbol) {
            let Some((key, _)) = keys::on_us_keyboard(symbol) else {
                return Ok(());
            };
            if self.held.contains(&symbol) == down {
                return Ok(());
            }
            if down {
                self.held.push(symbol);
            } else {
                self.held.retain(|s| *s != symbol);
            }
            self.keyboard.key(time, key, u32::from(down));
            self.tell_modifiers(self.modifiers());
            return self.conn.flush().map_err(said);
        }
        if !down {
            return Ok(());
        }
        let (key, shift) = match keys::on_us_keyboard(symbol) {
            Some(found) => found,
            None => {
                let at = match self.extra.iter().position(|s| *s == symbol) {
                    Some(at) => at,
                    None => {
                        if self.extra.len() == EXTRA_KEYS.count() {
                            self.extra.clear();
                        }
                        self.extra.push(symbol);
                        self.lay_out()?;
                        self.extra.len() - 1
                    }
                };
                (EXTRA_KEYS.start() + at as u32, false)
            }
        };
        // The symbol was typed on another keyboard, whose Shift may not be ours.
        let held = self.modifiers();
        let needed = if shift { held | 1 } else { held & !1 };
        if needed != held {
            self.tell_modifiers(needed);
        }
        self.keyboard.key(time, key, 1);
        self.keyboard.key(time, key, 0);
        if needed != held {
            self.tell_modifiers(held);
        }
        self.conn.flush().map_err(said)
    }
}

impl Drop for Hands {
    /// Leave nothing pressed.
    fn drop(&mut self) {
        self.let_go(self.buttons);
        for symbol in std::mem::take(&mut self.held) {
            if let Some((key, _)) = keys::on_us_keyboard(symbol) {
                self.keyboard.key(self.now(), key, 0);
            }
        }
        self.tell_modifiers(0);
        self.keyboard.destroy();
        for mouse in self.mice.values() {
            mouse.destroy();
        }
        let _ = self.conn.roundtrip();
    }
}

impl Dispatch<WlRegistry, ()> for Desktop {
    fn event(
        d: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                "wl_shm" => d.shm = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" if d.seat.is_none() => d.seat = Some(registry.bind(name, 1, qh, ())),
                "zwlr_screencopy_manager_v1" => {
                    d.screencopy = Some(registry.bind(name, version.min(3), qh, ()));
                }
                "zwlr_virtual_pointer_manager_v1" => {
                    d.pointers = Some(registry.bind(name, version.min(2), qh, ()));
                }
                "zwp_virtual_keyboard_manager_v1" => {
                    d.keyboards = Some(registry.bind(name, 1, qh, ()));
                }
                "zwlr_output_power_manager_v1" => {
                    d.power = Some(registry.bind(name, 1, qh, ()));
                }
                "wl_output" => d.monitors.push(Monitor {
                    id: name,
                    output: registry.bind(name, version.min(2), qh, name),
                    x: 0,
                    y: 0,
                    transform: Transform::Normal,
                    offered: None,
                    shared: None,
                    upside_down: false,
                    asked: None,
                    ready: false,
                    seen: false,
                    refused: 0,
                    refused_at: Instant::now(),
                }),
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => d.monitors.retain(|m| m.id != name),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for Desktop {
    fn event(
        d: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(m) = d.monitors.iter_mut().find(|m| m.id == *id) else {
            return;
        };
        if let wl_output::Event::Geometry {
            x, y, transform, ..
        } = event
        {
            (m.x, m.y) = (x, y);
            m.transform = transform.into_result().unwrap_or(Transform::Normal);
        }
        // It changed, so it may be on again.
        m.refused = 0;
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, u32> for Desktop {
    fn event(
        d: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: copy::Event,
        id: &u32,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let monitor = d.monitors.iter_mut().find(|m| m.id == *id);
        match event {
            copy::Event::Buffer {
                format: WEnum::Value(code),
                width,
                height,
                stride,
            } => {
                use wl_shm::Format as F;
                let format = match code {
                    F::Argb8888 | F::Xrgb8888 => Format::Bgrx,
                    F::Abgr8888 | F::Xbgr8888 => Format::Rgbx,
                    F::Argb2101010 | F::Xrgb2101010 => Format::Bgr10,
                    F::Abgr2101010 | F::Xbgr2101010 => Format::Rgb10,
                    F::Rgb565 => Format::Bgr565,
                    _ => return,
                };
                if let Some(m) = monitor {
                    m.offered = Some(Layout {
                        code,
                        format,
                        width: width as usize,
                        height: height as usize,
                        stride: stride as usize,
                    });
                }
                if frame.version() < 3 {
                    d.give(frame, *id, qh);
                }
            }
            copy::Event::BufferDone => d.give(frame, *id, qh),
            copy::Event::Flags { flags } => {
                if let (Some(m), WEnum::Value(f)) = (monitor, flags) {
                    m.upside_down = f.contains(copy::Flags::YInvert);
                }
            }
            copy::Event::Ready { .. } => {
                frame.destroy();
                if let Some(m) = monitor {
                    (m.asked, m.ready, m.seen, m.refused) = (None, true, true, 0);
                }
            }
            copy::Event::Failed => {
                frame.destroy();
                if let Some(m) = monitor {
                    m.asked = None;
                    m.refused += 1;
                    m.refused_at = Instant::now();
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(Desktop: ignore WlShm);
delegate_noop!(Desktop: ignore WlSeat);
delegate_noop!(Desktop: ignore WlBuffer);
delegate_noop!(Desktop: WlShmPool);
delegate_noop!(Desktop: ZwlrScreencopyManagerV1);
delegate_noop!(Desktop: ZwlrOutputPowerManagerV1);
delegate_noop!(Desktop: ignore ZwlrOutputPowerV1);
delegate_noop!(Desktop: ZwlrVirtualPointerManagerV1);
delegate_noop!(Desktop: ZwlrVirtualPointerV1);
delegate_noop!(Desktop: ZwpVirtualKeyboardManagerV1);
delegate_noop!(Desktop: ZwpVirtualKeyboardV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_monitor_keeps_every_pixel() {
        let (w, h) = (5, 3);
        for t in [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ] {
            let (tw, th) = if sideways(t) { (h, w) } else { (w, h) };
            let mut seen = std::collections::HashSet::new();
            for y in 0..h {
                for x in 0..w {
                    let (tx, ty) = upright(t, x, y, w, h);
                    assert!(tx < tw && ty < th, "{t:?}");
                    seen.insert((tx, ty));
                }
            }
            assert_eq!(seen.len(), w * h, "{t:?}");
        }
    }

    #[test]
    fn symbols_go_on_keys_of_their_own() {
        let map = keymap(&[0xe9, 0x0100_20ac]);
        assert!(
            map.contains("replace key <FK13> { [ 0xe9, 0xe9 ] };"),
            "{map}"
        );
        assert!(map.contains("replace key <FK14> { [ 0x10020ac, 0x10020ac ] };"));
        assert_eq!(modifier_bit(0xffe3), 4);
    }
}
