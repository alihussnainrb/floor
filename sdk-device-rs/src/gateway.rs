use std::collections::BTreeMap;
use std::path::PathBuf;

use tokio::sync::mpsc;

use crate::connection::{Handle, Sink};
use crate::{Claim, Config, Device, DeviceKey, Error, Event, Publisher, Result};

/// A gateway speaking for several devices: LoRa or Modbus nodes behind it, each with its own
/// identity in Floor.
///
/// Floor's protocol confines every device token to its own `<project>/<hardware id>/` topics, so
/// a gateway holds a key for each child and runs each through the whole protocol: its own claim,
/// its own hourly token and its own MQTT connection. The gateway's own identity can be one of
/// them. Each child shows in the console as its own device, with its own presence, health,
/// settings, commands and releases.
///
/// ```no_run
/// # async fn run() -> floor_device::Result<()> {
/// use floor_device::{Config, Event, Gateway};
///
/// let mut gw = Gateway::new("/var/lib/floor/keys");
/// for node in ["SL-SW-0001", "SL-SW-0002"] {
///     gw.add(Config::new("https://app.usefloor.dev", "sl", node).kind("sl-switch")).await?;
/// }
/// while let Some((node, event)) = gw.next().await {
///     match event {
///         Event::Command(cmd) => {
///             // Pass it over the radio to `node`, then answer.
///             cmd.ack(serde_json::json!({ "relayed": true })).await?;
///         }
///         Event::Waiting => println!("{node} waits for approval"),
///         _ => {}
///     }
/// }
/// # Ok(()) }
/// ```
pub struct Gateway {
    keys: PathBuf,
    tx: mpsc::Sender<(String, Event)>,
    rx: mpsc::Receiver<(String, Event)>,
    children: BTreeMap<String, Child>,
}

struct Child {
    device: Device,
    handle: Handle,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway")
            .field("keys", &self.keys)
            .field("children", &self.children.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Gateway {
    /// Children's keys live in `keys_dir`, one file each (`<project>.<hardware id>.key`),
    /// made the first time a child is added.
    pub fn new(keys_dir: impl Into<PathBuf>) -> Self {
        let (tx, rx) = mpsc::channel(1024);
        Self {
            keys: keys_dir.into(),
            tx,
            rx,
            children: BTreeMap::new(),
        }
    }

    /// Claim a child and connect it (now, or once an operator lets it in: its events say
    /// [`Event::Waiting`] meanwhile).
    pub async fn add(&mut self, config: Config) -> Result<Claim> {
        let path = self
            .keys
            .join(format!("{}.{}.key", config.project(), config.hardware_id()));
        let (key, _) = DeviceKey::load_or_create(path)?;
        self.add_with_key(config, key).await
    }

    /// [`Gateway::add`] with a key kept elsewhere (a secure element, a TPM).
    pub async fn add_with_key(&mut self, config: Config, key: DeviceKey) -> Result<Claim> {
        let hw = config.hardware_id().to_owned();
        if self.children.contains_key(&hw) {
            return Err(Error::Config(format!(
                "{hw} is already one of this gateway's devices"
            )));
        }
        let device = Device::new(config, key)?;
        let claim = device.claim().await?;
        let handle = device
            .spawn_into(Sink::Tagged(hw.clone(), self.tx.clone()))
            .await?;
        self.children.insert(hw, Child { device, handle });
        Ok(claim)
    }

    /// Publish as one of the children.
    pub fn publisher(&self, hardware_id: &str) -> Option<Publisher> {
        self.children
            .get(hardware_id)
            .map(|c| c.handle.publisher.clone())
    }

    pub fn device(&self, hardware_id: &str) -> Option<&Device> {
        self.children.get(hardware_id).map(|c| &c.device)
    }

    pub fn children(&self) -> impl Iterator<Item = &str> {
        self.children.keys().map(String::as_str)
    }

    /// Disconnect a child and stop speaking for it (Floor keeps it; revoke it there to remove it).
    pub async fn remove(&mut self, hardware_id: &str) -> bool {
        match self.children.remove(hardware_id) {
            Some(child) => {
                child.handle.close().await;
                true
            }
            None => false,
        }
    }

    /// The next event of any child, with the child's hardware ID.
    pub async fn next(&mut self) -> Option<(String, Event)> {
        self.rx.recv().await
    }

    /// Close every child's connection, all at once: each gets up to 5 seconds for what's in
    /// its outbox to reach Floor.
    pub async fn close(self) {
        let Self { rx, children, .. } = self;
        drop(rx);
        for child in children.values() {
            child.handle.stop();
        }
        for (_, child) in children {
            child.handle.close().await;
        }
    }
}
