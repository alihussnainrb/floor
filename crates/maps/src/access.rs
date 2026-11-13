//! Who is asking, and what they may see. Every question about visibility is answered here.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::keys::{Key, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Only its owner's keys.
    Private,
    /// Every product's server and browser keys.
    Shared,
    /// Public keys too, with only the layer's public fields.
    Public,
}

impl Visibility {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Shared => "shared",
            Self::Public => "public",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "private" => Some(Self::Private),
            "shared" => Some(Self::Shared),
            "public" => Some(Self::Public),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Caller {
    Key(Arc<Key>),
    /// A Floor operator (the console): sees every layer, the platform's own included.
    Operator(String),
    /// A device of the owner's project, sending live values over MQTT: as the owner's server.
    Device {
        owner: String,
        device: String,
    },
}

impl Caller {
    pub fn actor(&self) -> String {
        match self {
            Self::Operator(who) => who.clone(),
            Self::Key(k) => format!("{} ({})", k.owner_name, k.name),
            Self::Device { device, .. } => format!("device {device}"),
        }
    }

    pub fn is_operator(&self) -> bool {
        matches!(self, Self::Operator(_))
    }

    pub fn key(&self) -> Option<&Key> {
        match self {
            Self::Key(k) => Some(k),
            Self::Operator(_) | Self::Device { .. } => None,
        }
    }

    pub fn can_see(&self, owner: &str, v: Visibility) -> bool {
        match self {
            Self::Operator(_) => true,
            Self::Device { owner: o, .. } => v != Visibility::Private || o == owner,
            Self::Key(k) if k.kind == Kind::Public => v == Visibility::Public,
            Self::Key(k) if v == Visibility::Private => k.owner == owner,
            Self::Key(_) => true,
        }
    }

    /// A public key: things come with only their layer's public fields.
    pub fn public_only(&self) -> bool {
        matches!(self, Self::Key(k) if k.kind == Kind::Public)
    }

    /// The owner's server key, which alone may change the owner's layers.
    pub fn owns(&self, owner: &str) -> bool {
        match self {
            Self::Key(k) => k.kind == Kind::Server && k.owner == owner,
            Self::Device { owner: o, .. } => o == owner,
            Self::Operator(_) => false,
        }
    }
}
