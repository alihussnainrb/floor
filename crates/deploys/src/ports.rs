//! The ports apps answer on: one each, from [`APP_PORTS`] on 127.0.0.1, theirs for as long as
//! they serve, also while they sleep or restart.
//!
//! Every app shares this machine's loopback, so nothing in the kernel ties a port to an app: one
//! could listen on the port of an app that sleeps, crashed or is about to start, and get its
//! requests, sign-in cookies and all. Two things keep that from happening:
//! - the gateway asks here before a connection to an app's port carries anything: whoever
//!   listens there must run as that app's own user ([`Ports::check`]);
//! - an app may not listen on any port of the range but its own. systemd built with BPF support
//!   (Debian 13) refuses it (`SocketBindDeny=`, `SocketBindAllow=` in `floor-app@`); elsewhere
//!   (Ubuntu 24.04) floord stops an app it finds on another's port (`apps::evict`).

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::RangeInclusive;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor_core::{Error, Result};

/// Where apps' ports come from. `floor-app@.service` names the same range. Outside the ports
/// Linux gives to connections and to `listen` without `bind` (32768-60999), which any app gets.
pub const APP_PORTS: RangeInclusive<u16> = 20_000..=29_999;

/// How long systemd's answer about an app's user is believed. An app that stopped for good
/// leaves its user id to a later one.
const BELIEVED: Duration = Duration::from_secs(30);

/// Between two questions to systemd about one port, while who listens there is wrong.
const ASK_AGAIN: Duration = Duration::from_millis(250);

/// Why nothing should be sent to a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wrong {
    /// Its app stopped for good.
    GivenBack(u16),
    Nobody(u16),
    /// `listener`, a user id, isn't who `unit` runs as. `asked`: systemd just said so.
    Another {
        port: u16,
        unit: String,
        listener: u32,
        asked: bool,
    },
}

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Wrong::GivenBack(port) => write!(f, "no app has port {port} any more"),
            Wrong::Nobody(port) => write!(f, "nothing listens on port {port}"),
            Wrong::Another { port, .. } => {
                write!(
                    f,
                    "something other than the app listens on its port, {port}"
                )
            }
        }
    }
}

#[derive(Default)]
pub struct Ports {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    ports: HashMap<u16, Port>,
    /// Where the next search starts, so a port just given back is the last to be used again.
    next: Option<u16>,
}

#[derive(Default)]
struct Port {
    /// Whose it is; None once it's given back, when nobody may answer on it.
    unit: Option<String>,
    /// The user its unit runs as, and when systemd said so.
    user: Option<(u32, Instant)>,
    asked: Option<Instant>,
}

impl Ports {
    /// A port of its own for `unit`.
    pub(crate) fn reserve(&self, unit: &str) -> Result<u16> {
        let mut held = self.held.lock().expect("ports lock");
        let (first, last) = (*APP_PORTS.start(), *APP_PORTS.end());
        let count = u32::from(last - first) + 1;
        let start = held.next.unwrap_or_else(|| {
            // Somewhere else after each restart of floord.
            let random = uuid::Uuid::now_v7().as_u128() as u32;
            first + (random % count) as u16
        });
        let port = (0..count)
            .map(|i| first + ((u32::from(start - first) + i) % count) as u16)
            .filter(|p| held.ports.get(p).is_none_or(|h| h.unit.is_none()))
            .find(|p| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, *p)).is_ok())
            .ok_or_else(|| Error::conflict("every port for apps is in use on this server"))?;
        held.next = Some(if port == last { first } else { port + 1 });
        held.ports.insert(port, Port::of(unit));
        Ok(port)
    }

    /// `port` is `unit`'s already (an app that serves, when floord starts).
    pub(crate) fn hold(&self, port: u16, unit: &str) {
        let mut held = self.held.lock().expect("ports lock");
        held.ports.insert(port, Port::of(unit));
    }

    /// `unit` stopped for good: its port may go to another app.
    pub(crate) fn release(&self, unit: &str) {
        let mut held = self.held.lock().expect("ports lock");
        for p in held.ports.values_mut() {
            if p.unit.as_deref() == Some(unit) {
                *p = Port::default();
            }
        }
    }

    /// `unit` stopped or starts again: who it runs as is asked anew.
    pub(crate) fn forget_user(&self, unit: &str) {
        let mut held = self.held.lock().expect("ports lock");
        for p in held.ports.values_mut() {
            if p.unit.as_deref() == Some(unit) {
                (p.user, p.asked) = (None, None);
            }
        }
    }

    /// Whether `port` belongs to an app at all.
    pub(crate) fn is_apps(&self, port: u16) -> bool {
        let held = self.held.lock().expect("ports lock");
        held.ports.contains_key(&port)
    }

    /// Whether the app that `port` belongs to is the one listening on it. `user_of` asks systemd
    /// which user a unit runs as.
    pub(crate) async fn check<F>(
        &self,
        port: u16,
        listener: Option<u32>,
        user_of: impl FnOnce(String) -> F,
    ) -> std::result::Result<(), Wrong>
    where
        F: Future<Output = Option<u32>>,
    {
        let (unit, listener) = {
            let mut held = self.held.lock().expect("ports lock");
            let Some(p) = held.ports.get_mut(&port) else {
                return Ok(());
            };
            let Some(unit) = p.unit.clone() else {
                return Err(Wrong::GivenBack(port));
            };
            let Some(listener) = listener else {
                return Err(Wrong::Nobody(port));
            };
            let now = Instant::now();
            if let Some((user, at)) = p.user
                && user == listener
                && now.duration_since(at) < BELIEVED
            {
                return Ok(());
            }
            if p.asked.is_some_and(|at| now.duration_since(at) < ASK_AGAIN) {
                return Err(Wrong::Another {
                    port,
                    unit,
                    listener,
                    asked: false,
                });
            }
            p.asked = Some(now);
            (unit, listener)
        };
        let user = user_of(unit.clone()).await;
        if user != Some(listener) {
            return Err(Wrong::Another {
                port,
                unit,
                listener,
                asked: true,
            });
        }
        let mut held = self.held.lock().expect("ports lock");
        if let Some(p) = held.ports.get_mut(&port)
            && p.unit.as_deref() == Some(&unit)
        {
            (p.user, p.asked) = (Some((listener, Instant::now())), None);
        }
        Ok(())
    }
}

impl Port {
    fn of(unit: &str) -> Self {
        Self {
            unit: Some(unit.to_owned()),
            ..Self::default()
        }
    }
}

/// The user id of whoever a connection to 127.0.0.1:`port` reaches, as Linux says it.
pub(crate) fn listener(port: u16) -> Option<u32> {
    // IPv4 first: a socket on every IPv6 address takes IPv4 connections only where no IPv4 one
    // listens.
    ["/proc/net/tcp", "/proc/net/tcp6"]
        .into_iter()
        .find_map(|table| {
            let table = std::io::BufReader::new(std::fs::File::open(table).ok()?);
            listener_in(table, port)
        })
}

/// Reads `/proc/net/tcp` or `/proc/net/tcp6` until the listener is found; Linux lists listeners
/// before connections, so that's a few lines in.
fn listener_in(table: impl std::io::BufRead, port: u16) -> Option<u32> {
    /// `TCP_LISTEN` in the kernel's `tcp_states.h`.
    const LISTEN: &str = "0A";
    table.lines().map_while(std::io::Result::ok).find_map(|l| {
        // sl, local address, remote address, state, queues, timer, retransmits, user id, …
        let mut fields = l.split_ascii_whitespace();
        let (address, local) = fields.nth(1)?.split_once(':')?;
        if u16::from_str_radix(local, 16) != Ok(port)
            || fields.nth(1)? != LISTEN
            || !takes_loopback(address)
        {
            return None;
        }
        fields.nth(3)?.parse().ok()
    })
}

/// Whether a socket on this address (as the tables write it: each 32 bits in the machine's own
/// byte order) takes connections to 127.0.0.1.
fn takes_loopback(address: &str) -> bool {
    let words: Option<Vec<[u8; 4]>> = address
        .as_bytes()
        .chunks(8)
        .map(|w| {
            let w = std::str::from_utf8(w).ok()?;
            Some(u32::from_str_radix(w, 16).ok()?.to_ne_bytes())
        })
        .collect();
    let v4 = |a: Ipv4Addr| a == Ipv4Addr::LOCALHOST || a.is_unspecified();
    match words.as_deref() {
        Some([w]) => v4(Ipv4Addr::from(*w)),
        Some([a, b, c, d]) => {
            let mut bytes = [0; 16];
            for (to, from) in bytes.chunks_mut(4).zip([a, b, c, d]) {
                to.copy_from_slice(from);
            }
            let a = Ipv6Addr::from(bytes);
            a.is_unspecified() || a.to_ipv4_mapped().is_some_and(v4)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_one_apps_until_it_gives_it_back() {
        let ports = Ports::default();
        let a = ports.reserve("a").unwrap();
        let b = ports.reserve("b").unwrap();
        assert!(APP_PORTS.contains(&a) && APP_PORTS.contains(&b));
        assert_ne!(a, b);
        // One that something listens on already is left alone.
        let next = if b == *APP_PORTS.end() {
            *APP_PORTS.start()
        } else {
            b + 1
        };
        let _taken = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, next)).ok();
        assert_ne!(ports.reserve("c").unwrap(), next);

        // The next search starts at a's port: still a's while it sleeps, free once released.
        ports.forget_user("a");
        ports.held.lock().unwrap().next = Some(a);
        assert_ne!(ports.reserve("d").unwrap(), a);
        ports.release("a");
        assert!(ports.is_apps(a));
        ports.held.lock().unwrap().next = Some(a);
        assert_eq!(ports.reserve("e").unwrap(), a);
    }

    #[test]
    fn the_last_port_is_followed_by_the_first() {
        let ports = Ports::default();
        for p in APP_PORTS.skip(1) {
            ports.hold(p, "other");
        }
        ports.held.lock().unwrap().next = Some(*APP_PORTS.end());
        assert_eq!(ports.reserve("a").unwrap(), *APP_PORTS.start());
        let e = ports.reserve("b").unwrap_err().to_string();
        assert!(e.contains("every port"), "{e}");
    }

    /// The point of it all: app B listens on A's port while A sleeps or restarts.
    #[tokio::test]
    async fn only_the_app_itself_answers_on_its_port() {
        async fn is(user: Option<u32>) -> Option<u32> {
            user
        }
        let ports = Ports::default();
        let ask_now = || {
            for p in ports.held.lock().unwrap().ports.values_mut() {
                p.asked = None;
            }
        };
        ports.hold(20_001, "floor-app@a.service");

        // A runs as 61200 and listens itself; systemd is asked once.
        ports
            .check(20_001, Some(61_200), |unit| {
                assert_eq!(unit, "floor-app@a.service");
                is(Some(61_200))
            })
            .await
            .unwrap();
        let unasked = |_: String| async { panic!("asked again") };
        ports.check(20_001, Some(61_200), unasked).await.unwrap();

        // A restarts, and B gets there first.
        let another = |listener, asked| {
            Err(Wrong::Another {
                port: 20_001,
                unit: "floor-app@a.service".into(),
                listener,
                asked,
            })
        };
        let r = ports
            .check(20_001, Some(61_300), |_| is(Some(61_200)))
            .await;
        assert_eq!(r, another(61_300, true));
        // Many requests don't become as many questions.
        let r = ports.check(20_001, Some(61_300), unasked).await;
        assert_eq!(r, another(61_300, false));

        // A sleeps: whoever listens, it isn't A, also with the user id A had.
        ports.forget_user("floor-app@a.service");
        let r = ports.check(20_001, Some(61_200), |_| is(None)).await;
        assert_eq!(r, another(61_200, true));
        ask_now();
        let r = ports.check(20_001, None, unasked).await;
        assert_eq!(r, Err(Wrong::Nobody(20_001)));
        // It wakes as another user, which is fine.
        ports
            .check(20_001, Some(61_400), |_| is(Some(61_400)))
            .await
            .unwrap();

        // Stopped for good: a connection there is for nobody, until another app has the port.
        ports.release("floor-app@a.service");
        let r = ports.check(20_001, Some(61_400), unasked).await;
        assert_eq!(r, Err(Wrong::GivenBack(20_001)));
        // Ports that were never an app's aren't checked (floord, a server's own services).
        ports.check(8080, Some(0), unasked).await.unwrap();
        ports.check(8080, None, unasked).await.unwrap();
    }

    #[test]
    fn listeners_are_read_from_the_kernels_tables() {
        let v4 = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:4E21 00000000:0000 0A 00000000:00000001 00:00000000 00000000 61580        0 123662 2 0 100 0 0 10 0
   1: 0A00000A:4E22 00000000:0000 0A 00000000:00000000 00:00000000 00000000 61581        0 123668 1 0 100 0 0 10 0
   2: 00000000:4E23 00000000:0000 0A 00000000:00000000 00:00000000 00000000 61582        0 123668 1 0 100 0 0 10 0
   3: 0100007F:4E24 0100007F:D668 01 00000000:00000000 00:00000000 00000000 61583        0 0 1 0 20 0 0 10 -1
";
        let v6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:4E25 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000 61584        0 1 1 0 100 0 0 10 0
   1: 0000000000000000FFFF00000100007F:4E26 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000 61585        0 1 1 0 100 0 0 10 0
   2: 00000000000000000000000001000000:4E27 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000 61586        0 1 1 0 100 0 0 10 0
";
        let at = |t: &str, port| listener_in(t.as_bytes(), port);
        if cfg!(target_endian = "little") {
            assert_eq!(at(v4, 20_001), Some(61_580));
            // Another of the machine's addresses, and a connection rather than a listener.
            assert_eq!(at(v4, 20_002), None);
            assert_eq!(at(v4, 20_003), Some(61_582));
            assert_eq!(at(v4, 20_004), None);
            assert_eq!(at(v6, 20_005), Some(61_584));
            assert_eq!(at(v6, 20_006), Some(61_585));
            assert_eq!(at(v6, 20_007), None, "::1 doesn't take 127.0.0.1's");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_listener_is_found() {
        use std::os::unix::fs::MetadataExt as _;
        let me = std::fs::metadata("/proc/self").unwrap().uid();
        for address in ["127.0.0.1:0", "0.0.0.0:0", "[::]:0"] {
            // No IPv6 on this machine.
            let Ok(l) = std::net::TcpListener::bind(address) else {
                continue;
            };
            let port = l.local_addr().unwrap().port();
            assert_eq!(listener(port), Some(me), "{address}");
            drop(l);
            assert_eq!(listener(port), None, "{address}");
        }
    }
}
