//! The live view: a VNC server for one viewer, on this program's input and output (RFB 3.8,
//! RFC 6143, with the Tight encoding). Floor carries the bytes to the console, where noVNC
//! reads them.

use std::collections::VecDeque;
use std::io::{BufReader, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::picture::{Frame, Grid, Rect, TILE};
use super::{Input, Screen, wait_for};

/// Tight, and what the viewer says it can do beside pictures.
const TIGHT: i32 = 7;
const DESKTOP_SIZE: i32 = -223;
const FENCE: i32 = -312;
const CONTINUOUS_UPDATES: i32 = -313;

/// Pictures come no faster, and no slower while the screen changes.
const FASTEST: Duration = Duration::from_millis(33);
const SLOWEST: Duration = Duration::from_millis(500);
/// How often to look for a change that doesn't announce itself: the mouse, moved by hand.
const TICK: Duration = Duration::from_millis(100);
/// Look at the whole screen this often whatever the desktop says.
const ANYWAY: Duration = Duration::from_secs(1);
/// What was sent rough is sent again once it's been still for this long.
const STILL: Duration = Duration::from_millis(500);
/// Changes up to this many pixels are sent sharp at once: typing, a menu.
const SMALL: usize = 24 * TILE * TILE;
/// How much is made sharp at a time, so that the next change doesn't have to wait long.
const SHARPENED: usize = 128 * TILE * TILE;
const SHARP: u8 = 90;
/// Updates on their way at once, and how much later than the quickest one may arrive before no
/// more are sent.
const IN_FLIGHT: usize = 8;
const LATE: Duration = Duration::from_millis(60);
/// How long a screen has to come on.
const WAKES_IN: Duration = Duration::from_secs(4);

/// What the viewer said, for the side that sends.
#[derive(Default)]
struct Said {
    /// Its first request came: it knows the picture's size.
    started: bool,
    /// It asked for one update.
    asked: bool,
    /// It wants all of the picture.
    all: bool,
    /// It takes updates as they come.
    continuous: bool,
    /// It ended that, and waits to hear so.
    stopped: bool,
    encodings: Option<Vec<i32>>,
    /// The last update it has read, and when it said so.
    read: Option<(u32, Instant)>,
    wants_hands: bool,
    gone: bool,
}

/// The mouse and the keyboard, once the viewer has used one. Whoever ends the session takes
/// them out, which lets go of what's pressed.
#[derive(Clone, Default)]
pub struct Hands(Arc<Mutex<Option<Box<dyn Input>>>>);

impl Hands {
    fn hold(&self) -> MutexGuard<'_, Option<Box<dyn Input>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn let_go(&self) {
        self.hold().take();
    }
}

struct Link {
    said: Mutex<Said>,
    /// There are hands now, or there won't be.
    given: Condvar,
    /// Wakes the side that sends.
    bell: UnixStream,
}

impl Link {
    fn said(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, what: impl FnOnce(&mut Said)) {
        what(&mut self.said());
        // Full means it's ringing already.
        let _ = (&self.bell).write(&[1]);
    }
}

/// Show `screen` until the viewer leaves.
pub fn serve(
    mut from: impl Read + Send + 'static,
    mut to: impl Write,
    mut screen: Box<dyn Screen>,
    hands: &Hands,
) -> Result<(), String> {
    let mut now = Frame::default();
    if let Err(e) = screen.grab(&mut now) {
        // It went off by itself, as at home: move the mouse.
        let mut input = screen.input().map_err(|_| e.clone())?;
        let until = Instant::now() + WAKES_IN;
        while let Err(e) = screen.grab(&mut now) {
            if Instant::now() > until {
                return Err(e);
            }
            input.wake()?;
            wait_for(&[screen.fd()], Some(TICK))?;
            screen.changed()?;
        }
    }

    if !greet(&mut from, &mut to, &now)? {
        return Ok(());
    }
    let (bell, rings) = UnixStream::pair().map_err(|e| e.to_string())?;
    for end in [&bell, &rings] {
        end.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let link = Arc::new(Link {
        said: Mutex::default(),
        given: Condvar::new(),
        bell,
    });
    {
        let (link, hands) = (link.clone(), hands.clone());
        std::thread::spawn(move || {
            // Any end is the viewer's.
            let _ = listen(&mut BufReader::new(from), &link, &hands);
            link.tell(|s| s.gone = true);
        });
    }
    let done = Sender::new(to, now).run(&mut *screen, &link, &rings, hands);
    hands.let_go();
    done
}

/// Say hello. False if the viewer left already.
fn greet(from: &mut impl Read, to: &mut impl Write, frame: &Frame) -> Result<bool, String> {
    let mut version = [0; 12];
    let mut one = [0; 1];
    let hello = |to: &mut dyn Write, b: &[u8]| to.write_all(b).and_then(|()| to.flush());
    if hello(to, b"RFB 003.008\n").is_err() || from.read_exact(&mut version).is_err() {
        return Ok(false);
    }
    if &version != b"RFB 003.008\n" {
        return Err("the viewer speaks another version of VNC".into());
    }
    // One kind of security, none: who may be here was settled before.
    if hello(to, &[1, 1]).is_err() || from.read_exact(&mut one).is_err() {
        return Ok(false);
    }
    if hello(to, &[0; 4]).is_err() || from.read_exact(&mut one).is_err() {
        return Ok(false);
    }
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let name = name.trim().as_bytes();
    let mut init = Vec::new();
    init.extend((frame.width as u16).to_be_bytes());
    init.extend((frame.height as u16).to_be_bytes());
    // 32 bits a pixel, 24 of them used, lowest byte first; red, green and blue up to 255.
    init.extend([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend((name.len() as u32).to_be_bytes());
    init.extend(name);
    Ok(hello(to, &init).is_ok())
}

/// Take in what the viewer says, until it leaves.
fn listen(from: &mut impl Read, link: &Link, hands: &Hands) -> std::io::Result<()> {
    fn take<const N: usize>(from: &mut impl Read) -> std::io::Result<[u8; N]> {
        let mut b = [0; N];
        from.read_exact(&mut b).map(|()| b)
    }
    fn skip(from: &mut impl Read, n: u64) -> std::io::Result<()> {
        std::io::copy(&mut from.take(n), &mut std::io::sink()).map(|_| ())
    }
    let mut no_hands = false;
    let mut with_hands = |what: &dyn Fn(&mut dyn Input) -> Result<(), String>| {
        if no_hands {
            return;
        }
        if hands.hold().is_none() {
            link.tell(|s| s.wants_hands = true);
            let said = link.said();
            let given = link.given.wait_while(said, |s| s.wants_hands);
            drop(given.unwrap_or_else(PoisonError::into_inner));
        }
        let done = hands.hold().as_mut().map(|h| what(&mut **h));
        no_hands = done.is_none();
        if let Some(Err(e)) = done {
            eprintln!("floor-agent: {e}");
        }
    };
    loop {
        let [kind] = take(from)?;
        match kind {
            // SetPixelFormat: Tight's pictures have one of their own.
            0 => skip(from, 19)?,
            // SetEncodings
            2 => {
                let [_, a, b] = take(from)?;
                let mut all = Vec::new();
                for _ in 0..u16::from_be_bytes([a, b]) {
                    all.push(i32::from_be_bytes(take(from)?));
                }
                link.tell(|s| s.encodings = Some(all));
            }
            // FramebufferUpdateRequest
            3 => {
                let [only_changes, ..] = take::<9>(from)?;
                link.tell(|s| {
                    s.started = true;
                    s.asked = true;
                    s.all |= only_changes == 0;
                });
            }
            // KeyEvent
            4 => {
                let [down, _, _, symbol @ ..] = take::<7>(from)?;
                let symbol = u32::from_be_bytes(symbol);
                with_hands(&|h| h.key(symbol, down != 0));
            }
            // PointerEvent
            5 => {
                let [buttons, x0, x1, y0, y1] = take(from)?;
                let (x, y) = (u16::from_be_bytes([x0, x1]), u16::from_be_bytes([y0, y1]));
                with_hands(&|h| h.pointer(x, y, buttons.into()));
            }
            // ClientCutText
            6 => {
                let [_, _, _, len @ ..] = take::<7>(from)?;
                skip(from, i32::from_be_bytes(len).unsigned_abs().into())?;
            }
            // EnableContinuousUpdates
            150 => {
                let [on, ..] = take::<9>(from)?;
                link.tell(|s| {
                    s.started = true;
                    s.stopped |= s.continuous && on == 0;
                    s.continuous = on != 0;
                });
            }
            // ClientFence
            248 => {
                let [_, _, _, f0, _, _, _, len] = take::<8>(from)?;
                let mut said = vec![0; len.into()];
                from.read_exact(&mut said)?;
                // Ours come back without the bit that asks for an answer.
                if let (0, Ok(n)) = (f0 & 0x80, <[u8; 4]>::try_from(&said[..])) {
                    let n = u32::from_be_bytes(n);
                    link.tell(|s| s.read = Some((n, Instant::now())));
                }
            }
            // SetDesktopSize: the screen has the size it has.
            251 => {
                let [_, _, _, _, _, screens, _] = take::<7>(from)?;
                skip(from, u64::from(screens) * 16)?;
            }
            other => {
                eprintln!("floor-agent: the viewer sent something unknown ({other})");
                return Ok(());
            }
        }
    }
}

struct Sender<W> {
    to: W,
    /// The screen as it is, and as the viewer has it.
    now: Frame,
    sent: Frame,
    grid: Grid,
    /// Squares that were sent rough: when they last changed.
    rough: Vec<Option<Instant>>,
    encodings: Vec<i32>,
    /// Updates the viewer hasn't read yet.
    on_the_way: VecDeque<(u32, Instant)>,
    number: u32,
    quickest: Duration,
    quality: u8,
}

impl<W: Write> Sender<W> {
    fn new(to: W, now: Frame) -> Self {
        let grid = Grid::of(&now);
        Self {
            to,
            sent: now.clone(),
            grid,
            rough: vec![None; grid.len()],
            now,
            encodings: Vec::new(),
            on_the_way: VecDeque::new(),
            number: 0,
            quickest: Duration::MAX,
            quality: 65,
        }
    }

    fn can(&self, what: i32) -> bool {
        self.encodings.contains(&what)
    }

    fn write(&mut self, b: &[u8]) -> Result<(), Gone> {
        self.to.write_all(b).and(self.to.flush()).map_err(|_| Gone)
    }

    fn run(
        &mut self,
        screen: &mut dyn Screen,
        link: &Link,
        mut rings: &UnixStream,
        hands: &Hands,
    ) -> Result<(), String> {
        let mut looked = Instant::now();
        let mut due = looked;
        // It has nothing yet.
        let mut all = true;
        let mut may_send = false;
        loop {
            while rings.read(&mut [0; 64]).is_ok_and(|n| n > 0) {}
            let (encodings, stopped, read, wants_hands);
            {
                let mut said = link.said();
                if said.gone {
                    return Ok(());
                }
                encodings = said.encodings.take();
                stopped = std::mem::take(&mut said.stopped);
                read = said.read.take();
                wants_hands = said.wants_hands;
                all |= std::mem::take(&mut said.all);
                may_send |= said.started && (said.continuous || said.asked);
                if !said.continuous {
                    may_send &= said.asked;
                }
            }
            if wants_hands {
                match screen.input() {
                    Ok(h) => *hands.hold() = Some(h),
                    Err(e) => eprintln!("floor-agent: {e}"),
                }
                link.said().wants_hands = false;
                link.given.notify_all();
            }
            if let Some(list) = encodings {
                let could = self.can(CONTINUOUS_UPDATES);
                self.encodings = list;
                if !self.can(TIGHT) || !self.can(DESKTOP_SIZE) {
                    return Err("the viewer can't show this kind of picture".into());
                }
                if self.can(CONTINUOUS_UPDATES) && !could && self.write(&[150]).is_err() {
                    return Ok(());
                }
            }
            if stopped && self.write(&[150]).is_err() {
                return Ok(());
            }
            if let Some((n, at)) = read {
                self.was_read(n, at);
            }

            let now = Instant::now();
            if !may_send || self.encodings.is_empty() || self.is_full(now) {
                wait_for(&[rings.as_fd()], None)?;
                continue;
            }
            if now < due {
                // A Wayland desktop takes a few words back and forth for each picture.
                screen.changed()?;
                wait_for(&[rings.as_fd(), screen.fd()], Some(due - now))?;
                continue;
            }
            let done = if all || screen.changed()? || looked.elapsed() >= ANYWAY {
                looked = now;
                screen.grab(&mut self.now)?;
                self.send_changes(now, std::mem::take(&mut all))
            } else {
                self.sharpen(now)
            };
            match done {
                Ok(true) => {
                    may_send = false;
                    link.said().asked = false;
                }
                Ok(false) => {}
                Err(Problem::Gone) => return Ok(()),
                Err(Problem::Failed(e)) => return Err(e),
            }
            // Half the time at most goes into this.
            due = now + (now.elapsed() * 2).clamp(FASTEST, SLOWEST);
            if !matches!(done, Ok(true)) && !screen.changed()? {
                let wait = self
                    .next_sharpening(now)
                    .map_or(TICK, |t| t.min(TICK))
                    .max(FASTEST);
                wait_for(&[rings.as_fd(), screen.fd()], Some(wait))?;
            }
        }
    }

    /// As many are on their way as should be. Then the next thing to happen is one's arrival.
    fn is_full(&self, now: Instant) -> bool {
        let Some((_, oldest)) = self.on_the_way.front() else {
            return false;
        };
        self.on_the_way.len() >= IN_FLIGHT
            || now.duration_since(*oldest) > self.quickest.saturating_add(LATE)
    }

    fn was_read(&mut self, n: u32, at: Instant) {
        while let Some((number, sent)) = self.on_the_way.front().copied() {
            if n.wrapping_sub(number) > u32::MAX / 2 {
                break;
            }
            self.on_the_way.pop_front();
            if number == n {
                let took = at.saturating_duration_since(sent);
                self.quickest = self.quickest.min(took);
                let late = took - self.quickest;
                if late > LATE * 4 {
                    self.quality = self.quality.saturating_sub(8).max(35);
                } else if late < LATE {
                    self.quality = (self.quality + 2).min(80);
                }
            }
        }
    }

    /// Send what's new on the screen. False if nothing is.
    fn send_changes(&mut self, at: Instant, all: bool) -> Result<bool, Problem> {
        let mut all = all;
        if (self.now.width, self.now.height) != (self.sent.width, self.sent.height) {
            self.grid = Grid::of(&self.now);
            self.sent = self.now.clone();
            self.rough = vec![None; self.grid.len()];
            let size = Rect {
                x: 0,
                y: 0,
                w: self.now.width,
                h: self.now.height,
            };
            let mut update = vec![0, 0, 0, 1];
            head(&mut update, size, DESKTOP_SIZE);
            self.write(&update)?;
            all = true;
        }
        let changed = if all {
            vec![true; self.grid.len()]
        } else {
            self.grid.changed(&self.sent, &self.now)
        };
        if !changed.contains(&true) {
            return Ok(false);
        }
        let pieces = self.grid.pieces(&self.now, &changed);
        let pictures = pieces.iter().filter(|p| p.1.is_none());
        let sharp = pictures.map(|p| p.0.area()).sum::<usize>() <= SMALL;
        for (rough, _) in self.rough.iter_mut().zip(&changed).filter(|(_, c)| **c) {
            *rough = (!sharp).then_some(at);
        }
        let quality = if sharp { SHARP } else { self.quality };
        self.send(&pieces, quality, sharp)?;
        for (r, _) in &pieces {
            for y in r.y..r.y + r.h {
                let new = self.now.row(r.x, y, r.w);
                self.sent.row_mut(r.x, y, r.w).copy_from_slice(new);
            }
        }
        Ok(true)
    }

    fn next_sharpening(&self, now: Instant) -> Option<Duration> {
        let oldest = self.rough.iter().flatten().min()?;
        Some((*oldest + STILL).saturating_duration_since(now))
    }

    /// Send some of what was sent rough and has been still since once more, sharp.
    fn sharpen(&mut self, now: Instant) -> Result<bool, Problem> {
        let mut left = SHARPENED / (TILE * TILE);
        let mut marked = vec![false; self.grid.len()];
        for (mark, rough) in marked.iter_mut().zip(&mut self.rough) {
            if left > 0 && rough.is_some_and(|t| now.duration_since(t) >= STILL) {
                (*mark, *rough) = (true, None);
                left -= 1;
            }
        }
        if !marked.contains(&true) {
            return Ok(false);
        }
        // From what the viewer has: a change since is for its own update.
        let mut pieces = self.grid.pieces(&self.sent, &marked);
        // One colour was right the first time.
        pieces.retain(|p| p.1.is_none());
        if pieces.is_empty() {
            return Ok(false);
        }
        std::mem::swap(&mut self.now, &mut self.sent);
        let done = self.send(&pieces, SHARP, true);
        std::mem::swap(&mut self.now, &mut self.sent);
        done.map(|()| true)
    }

    /// Send these pieces of `now` as one update.
    fn send(
        &mut self,
        pieces: &[(Rect, Option<[u8; 3]>)],
        quality: u8,
        sharp: bool,
    ) -> Result<(), Problem> {
        let started = Instant::now();
        // More than a pixel count's worth of squares don't fit in one, on no screen there is.
        let count = u16::try_from(pieces.len()).map_err(|_| "the screen is too large")?;
        let mut update = vec![0, 0];
        update.extend(count.to_be_bytes());
        let pictures: Vec<Rect> = pieces
            .iter()
            .filter(|p| p.1.is_none())
            .map(|p| p.0)
            .collect();
        let mut pictures = jpegs(&self.now, &pictures, quality, sharp)?.into_iter();
        for (r, colour) in pieces {
            head(&mut update, *r, TIGHT);
            if let Some(rgb) = colour {
                update.push(0x80);
                update.extend(rgb);
            } else if let Some(jpeg) = pictures.next() {
                update.push(0x90);
                length(&mut update, jpeg.len());
                update.extend(jpeg);
            }
        }
        if self.can(FENCE) {
            self.number = self.number.wrapping_add(1);
            // Answer (the highest bit) once all before it is read (the lowest).
            update.extend([248, 0, 0, 0, 0x80, 0, 0, 1, 4]);
            update.extend(self.number.to_be_bytes());
            self.on_the_way.push_back((self.number, started));
        }
        Ok(self.write(&update)?)
    }
}

/// The viewer left.
struct Gone;

enum Problem {
    Gone,
    Failed(String),
}

impl From<Gone> for Problem {
    fn from(_: Gone) -> Self {
        Self::Gone
    }
}

impl From<String> for Problem {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

impl From<&str> for Problem {
    fn from(e: &str) -> Self {
        Self::Failed(e.into())
    }
}

/// Where a part of an update goes, and what it is.
fn head(update: &mut Vec<u8>, r: Rect, kind: i32) {
    for n in [r.x, r.y, r.w, r.h] {
        update.extend((n as u16).to_be_bytes());
    }
    update.extend(kind.to_be_bytes());
}

/// A length as Tight writes it: seven bits a byte, lowest first, and eight in the third.
fn length(update: &mut Vec<u8>, n: usize) {
    let (a, b, c) = (n & 127, n >> 7 & 127, n >> 14);
    if c > 0 {
        update.extend([a as u8 | 128, b as u8 | 128, c as u8]);
    } else if b > 0 {
        update.extend([a as u8 | 128, b as u8]);
    } else {
        update.push(a as u8);
    }
}

/// The JPEG of each, made on up to half the processor's cores: the device has work of its own.
fn jpegs(f: &Frame, parts: &[Rect], quality: u8, sharp: bool) -> Result<Vec<Vec<u8>>, String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let workers = (cores / 2).clamp(1, 4).min(parts.len());
    let next = AtomicUsize::new(0);
    let work = || {
        let mut made = Vec::new();
        while let Some(r) = parts.get(next.fetch_add(1, Ordering::Relaxed)) {
            made.push((*r, f.jpeg(*r, quality, sharp)?));
        }
        Ok::<_, String>(made)
    };
    let mut made = if workers < 2 {
        work()?
    } else {
        std::thread::scope(|s| {
            let others: Vec<_> = (1..workers).map(|_| s.spawn(work)).collect();
            let mut made = work()?;
            for o in others {
                made.extend(o.join().map_err(|_| "couldn't make a JPEG")??);
            }
            Ok::<_, String>(made)
        })?
    };
    let place = |r: &Rect| parts.iter().position(|p| p == r);
    made.sort_by_key(|(r, _)| place(r));
    Ok(made.into_iter().map(|(_, jpeg)| jpeg).collect())
}
