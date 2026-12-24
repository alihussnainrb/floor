use std::time::Duration;

use crate::outbox::Outbox;
use crate::{Error, Result};

/// Who the device is and where Floor is.
#[derive(Debug, Clone)]
pub struct Config {
    pub(crate) url: String,
    pub(crate) mqtt: Option<String>,
    pub(crate) project: String,
    pub(crate) hardware_id: String,
    pub(crate) claim_code: Option<String>,
    pub(crate) certificate_chain: Option<String>,
    pub(crate) root_certificates: Vec<String>,
    pub(crate) kind: Option<String>,
    pub(crate) firmware_version: Option<String>,
    pub(crate) subscribe: Vec<String>,
    pub(crate) keep_alive: Duration,
    pub(crate) approval_retry: Duration,
    pub(crate) outbox: Option<Outbox>,
    pub(crate) reconnect_spread: Duration,
    #[cfg(feature = "connect")]
    pub(crate) connect: Option<crate::connect::ConnectPolicy>,
}

impl Config {
    /// `url` is the project's address (`https://sl.floor.example`), or the public URL of a Floor you
    /// run yourself. The device signs its assertions for `<url>/v1/devices/token`, so an address
    /// Floor doesn't know (an IP, a second name) is refused.
    pub fn new(
        url: impl Into<String>,
        project: impl Into<String>,
        hardware_id: impl Into<String>,
    ) -> Self {
        Self {
            url: url.into().trim_end_matches('/').to_owned(),
            mqtt: None,
            project: project.into(),
            hardware_id: hardware_id.into(),
            claim_code: None,
            certificate_chain: None,
            root_certificates: Vec::new(),
            kind: None,
            firmware_version: None,
            subscribe: Vec::new(),
            keep_alive: Duration::from_secs(30),
            approval_retry: Duration::from_secs(120),
            outbox: Some(Outbox::default()),
            reconnect_spread: Duration::from_secs(5),
            #[cfg(feature = "connect")]
            connect: None,
        }
    }

    /// The broker: `mqtts://host:8883`, `mqtt://host:1883`, or MQTT over WebSocket,
    /// `wss://host/mqtt` (for networks that only let HTTPS out). By default it follows `url`:
    /// MQTT over TLS on port 8883 for https, plain MQTT on 1883 for http (a Floor on your
    /// machine).
    pub fn mqtt(mut self, url: impl Into<String>) -> Self {
        self.mqtt = Some(url.into());
        self
    }

    /// The code printed on the label. With an auto-approve code the device is let in at once;
    /// without a code it waits for an operator.
    pub fn claim_code(mut self, code: impl Into<String>) -> Self {
        self.claim_code = Some(code.into());
        self
    }

    /// The device's certificate chain (PEM, its own certificate first, with the hardware ID as
    /// its common name), for enrollment groups that trust the factory's CA.
    pub fn certificate_chain(mut self, pem: impl Into<String>) -> Self {
        self.certificate_chain = Some(pem.into());
        self
    }

    /// Trust this CA too (PEM, one or more certificates), beside the public web's: for a Floor you
    /// run yourself with a certificate of your own.
    pub fn root_certificate(mut self, pem: impl Into<String>) -> Self {
        self.root_certificates.push(pem.into());
        self
    }

    /// The device type (releases target it), e.g. `sl-gateway`.
    pub fn kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = Some(kind.into());
        self
    }

    pub fn firmware_version(mut self, version: impl Into<String>) -> Self {
        self.firmware_version = Some(version.into());
        self
    }

    /// Also subscribe to a subtopic of the device's own, e.g. `app/display`; its messages
    /// come as [`Event::Message`](crate::Event::Message).
    pub fn subscribe(mut self, subtopic: impl Into<String>) -> Self {
        self.subscribe.push(subtopic.into());
        self
    }

    /// MQTT keep-alive (30 s by default).
    pub fn keep_alive(mut self, every: Duration) -> Self {
        self.keep_alive = every;
        self
    }

    /// How often a device waiting for approval asks again (2 minutes by default).
    pub fn approval_retry(mut self, every: Duration) -> Self {
        self.approval_retry = every;
        self
    }

    /// How telemetry is kept while offline ([`Outbox::default`] unless you change it).
    pub fn outbox(mut self, outbox: Outbox) -> Self {
        self.outbox = Some(outbox);
        self
    }

    /// Keep nothing while offline: [`Publisher::telemetry`](crate::Publisher::telemetry) fails
    /// with [`Error::NotConnected`] then, as in 0.1.
    pub fn no_outbox(mut self) -> Self {
        self.outbox = None;
        self
    }

    /// After a connection drops, wait a random time up to this before connecting again (5 s by
    /// default). When floord restarts, every device drops at once; spreading them over 5 s
    /// turns 1,000 gateways into about 200 sign-ins a second instead of 1,000 in the same
    /// instant. Later retries back off from 1 s to 60 s, each with jitter.
    pub fn reconnect_spread(mut self, spread: Duration) -> Self {
        self.reconnect_spread = spread;
        self
    }

    /// Answer Floor Connect rings with a shell ([`ConnectPolicy`](crate::ConnectPolicy)). Off
    /// unless you call this: floord can ring, but only the device decides to answer.
    #[cfg(feature = "connect")]
    pub fn connect(mut self, policy: crate::connect::ConnectPolicy) -> Self {
        self.connect = Some(policy);
        self
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    pub fn hardware_id(&self) -> &str {
        &self.hardware_id
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if !(self.url.starts_with("https://") || self.url.starts_with("http://")) {
            return Err(Error::Config(format!(
                "Floor's URL must start with https:// or http://, not {:?}",
                self.url
            )));
        }
        if self.project.is_empty() {
            return Err(Error::Config("the project slug is empty".into()));
        }
        if !valid_hardware_id(&self.hardware_id) {
            return Err(Error::Config(format!(
                "hardware ID {:?} must be 1-64 of letters, digits, '.', '_' and '-', starting with a letter or digit",
                self.hardware_id
            )));
        }
        self.mqtt_endpoint().map(|_| ())
    }

    pub(crate) fn token_url(&self) -> String {
        format!("{}/v1/devices/token", self.url)
    }

    pub(crate) fn prefix(&self) -> String {
        format!("{}/{}/", self.project, self.hardware_id)
    }

    /// Another way to the broker, for networks that keep the usual one's port closed: unless the
    /// program said which to use.
    pub(crate) fn other_endpoint(&self) -> Option<Endpoint> {
        let rest = self.url.strip_prefix("https://")?;
        if self.mqtt.is_some() {
            return None;
        }
        let authority = rest.split('/').next().unwrap_or_default();
        let over = self.clone().mqtt(format!("wss://{authority}/mqtt"));
        over.mqtt_endpoint().ok()
    }

    pub(crate) fn mqtt_endpoint(&self) -> Result<Endpoint> {
        let url = match &self.mqtt {
            Some(u) => u.clone(),
            None => {
                let (tls, rest) = match self.url.split_once("://") {
                    Some(("https", rest)) => (true, rest),
                    Some((_, rest)) => (false, rest),
                    None => (false, self.url.as_str()),
                };
                let host = host_of(rest);
                if tls {
                    format!("mqtts://{host}:8883")
                } else {
                    format!("mqtt://{host}:1883")
                }
            }
        };
        let (scheme, rest) = url
            .split_once("://")
            .ok_or_else(|| Error::Config(format!("the MQTT URL {url:?} has no scheme")))?;
        let host_port = |default: u16| -> Result<(String, u16)> {
            let authority = rest.split('/').next().unwrap_or_default();
            let (host, port) = match authority.rsplit_once(':') {
                Some((h, p)) if !h.ends_with(']') || authority.starts_with('[') => (
                    h.trim_matches(|c| c == '[' || c == ']').to_owned(),
                    p.parse()
                        .map_err(|_| Error::Config(format!("bad port in {url:?}")))?,
                ),
                _ => (authority.to_owned(), default),
            };
            if host.is_empty() {
                return Err(Error::Config(format!("no host in {url:?}")));
            }
            Ok((host, port))
        };
        match scheme {
            "mqtt" | "tcp" => {
                let (host, port) = host_port(1883)?;
                Ok(Endpoint::Tcp { host, port })
            }
            "mqtts" | "ssl" | "tls" => {
                let (host, port) = host_port(8883)?;
                Ok(Endpoint::Tls { host, port })
            }
            "ws" | "wss" => {
                let tls = scheme == "wss";
                let (host, port) = host_port(if tls { 443 } else { 80 })?;
                let path = match rest.find('/') {
                    Some(i) => &rest[i..],
                    None => "/mqtt",
                };
                let url = format!("{scheme}://{host}:{port}{path}");
                Ok(if tls {
                    Endpoint::Wss { url, port }
                } else {
                    Endpoint::Ws { url, port }
                })
            }
            other => Err(Error::Config(format!("unknown MQTT scheme {other:?}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Endpoint {
    Tcp {
        host: String,
        port: u16,
    },
    Tls {
        host: String,
        port: u16,
    },
    /// MQTT over WebSocket: the whole URL, e.g. `wss://sl.floor.example:443/mqtt`.
    Ws {
        url: String,
        port: u16,
    },
    Wss {
        url: String,
        port: u16,
    },
}

fn host_of(rest: &str) -> String {
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.starts_with('[') {
        return authority
            .split(']')
            .next()
            .unwrap_or_default()
            .trim_start_matches('[')
            .to_owned();
    }
    authority.split(':').next().unwrap_or_default().to_owned()
}

/// Floor's rule for hardware IDs.
pub fn valid_hardware_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_ids() {
        for ok in ["SL-GW-0142", "PC-F9-CTRL", "jetson.gate_2"] {
            assert!(valid_hardware_id(ok), "{ok}");
        }
        for bad in ["", "-x", "a/b", "a#", "a+b", "a b", &"x".repeat(65)] {
            assert!(!valid_hardware_id(bad), "{bad}");
        }
    }

    #[test]
    fn mqtt_follows_floors_url() {
        let c = Config::new("https://sl.floor.example/", "sl", "GW-1");
        assert_eq!(c.url, "https://sl.floor.example");
        assert_eq!(c.token_url(), "https://sl.floor.example/v1/devices/token");
        assert_eq!(c.prefix(), "sl/GW-1/");
        assert_eq!(
            c.mqtt_endpoint().unwrap(),
            Endpoint::Tls {
                host: "sl.floor.example".into(),
                port: 8883
            }
        );
        let c = Config::new("http://127.0.0.1:8080", "sl", "GW-1");
        assert_eq!(
            c.mqtt_endpoint().unwrap(),
            Endpoint::Tcp {
                host: "127.0.0.1".into(),
                port: 1883
            }
        );
        let c = c.mqtt("mqtt://broker.local:2883");
        assert_eq!(
            c.mqtt_endpoint().unwrap(),
            Endpoint::Tcp {
                host: "broker.local".into(),
                port: 2883
            }
        );
        assert!(c.clone().mqtt("mqtts://x").mqtt_endpoint().is_ok());
        assert_eq!(
            c.clone()
                .mqtt("wss://sl.floor.example/mqtt")
                .mqtt_endpoint()
                .unwrap(),
            Endpoint::Wss {
                url: "wss://sl.floor.example:443/mqtt".into(),
                port: 443
            }
        );
        assert_eq!(
            c.clone()
                .mqtt("ws://127.0.0.1:8080")
                .mqtt_endpoint()
                .unwrap(),
            Endpoint::Ws {
                url: "ws://127.0.0.1:8080/mqtt".into(),
                port: 8080
            }
        );
        assert!(c.clone().mqtt("gopher://x").validate().is_err());
        assert!(
            Config::new("sl.floor.example", "sl", "GW-1")
                .validate()
                .is_err()
        );
        assert!(Config::new("https://x", "sl", "a b").validate().is_err());
        assert!(Config::new("https://x", "", "GW-1").validate().is_err());
        assert!(Config::new("https://x", "sl", "GW-1").validate().is_ok());
    }
}
