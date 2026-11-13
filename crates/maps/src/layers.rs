//! Layers: each product's kind of thing on the map (`traffic.junctions`), with how it is drawn.
//! All of them are kept in memory; every write reloads them.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::access::{Caller, Visibility};

/// The platform's own layer: every signalised junction in OpenStreetMap.
pub const SIGNALS_LAYER: &str = "maps.signals";
/// The platform's own owner.
pub const PLATFORM: &str = "maps";

pub const ICONS: [&str; 6] = ["signal", "junction", "lamp", "gateway", "parking", "dot"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Style {
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub minzoom: f64,
    #[serde(default)]
    pub rotate: Option<String>,
    #[serde(default)]
    pub label: bool,
    /// "" (the icon), "pie" (a junction's live phases) or "head" (a lit signal head).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draw: String,
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub status_words: BTreeMap<String, String>,
}

pub const DRAW_ICON: &str = "";
pub const DRAW_PIE: &str = "pie";
pub const DRAW_HEAD: &str = "head";

impl Style {
    pub fn default_for(_geometry_type: &str) -> Self {
        let map = |pairs: &[(&str, &str)]| {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        Self {
            icon: "dot".into(),
            minzoom: 12.0,
            rotate: None,
            label: false,
            draw: String::new(),
            colors: map(&[
                ("online", "#12805C"),
                ("warn", "#D9480F"),
                ("offline", "#8B95A1"),
                ("on", "#F2A100"),
                ("off", "#8B95A1"),
                ("fault", "#D9480F"),
            ]),
            status_words: map(&[
                ("online", "Online"),
                ("warn", "Needs a look"),
                ("offline", "Offline"),
                ("on", "On"),
                ("off", "Off"),
                ("fault", "Fault"),
            ]),
        }
    }

    /// A new layer's style: Smart Traffic's two layers start drawn as its portal draws them.
    pub fn first(id: &str, geometry_type: &str) -> Self {
        let mut st = Self::default_for(geometry_type);
        match id {
            "traffic.junctions" => {
                st.icon = "junction".into();
                st.draw = DRAW_PIE.into();
            }
            "traffic.signals" => {
                st.icon = "signal".into();
                st.draw = DRAW_HEAD.into();
                st.rotate = Some("heading".into());
                st.minzoom = 15.0;
            }
            _ => {}
        }
        st
    }

    pub fn rotates(&self) -> bool {
        self.rotate.as_deref() == Some("heading")
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    pub id: String,
    pub owner: String,
    pub owner_name: String,
    pub name: String,
    pub geometry_type: String,
    pub visibility: Visibility,
    pub public_fields: Vec<String>,
    pub style: Style,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_sync_at: Option<OffsetDateTime>,
}

fn lower_word(s: &str, first: fn(u8) -> bool, rest: fn(u8) -> bool, max_rest: usize) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && first(b[0]) && b.len() - 1 <= max_rest && b[1..].iter().all(|&c| rest(c))
}

/// `<owner>.<name>`, such as `traffic.junctions`.
pub fn valid_layer_id(id: &str) -> bool {
    let Some((owner, name)) = id.split_once('.') else {
        return false;
    };
    lower_word(
        owner,
        |c| c.is_ascii_lowercase(),
        |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-',
        usize::MAX,
    ) && lower_word(
        name,
        |c| c.is_ascii_lowercase(),
        |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-',
        40,
    )
}

/// A thing's id in its layer: the product's own id for it.
pub fn valid_external_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'-'))
}

/// One lower-case word, such as `online`.
pub fn valid_status(s: &str) -> bool {
    lower_word(
        s,
        |c| c.is_ascii_lowercase(),
        |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_',
        31,
    )
}

pub fn valid_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn valid_owner_id(s: &str) -> bool {
    (2..=31).contains(&s.len())
        && lower_word(
            s,
            |c| c.is_ascii_lowercase(),
            |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-',
            30,
        )
}

#[derive(Default)]
pub struct Registry {
    by_id: RwLock<BTreeMap<String, Arc<Layer>>>,
    version: AtomicI64,
}

type LayerRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    Vec<String>,
    serde_json::Value,
    OffsetDateTime,
    OffsetDateTime,
    Option<OffsetDateTime>,
);

impl Registry {
    pub fn version(&self) -> i64 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Layer>> {
        self.by_id.read().expect("layers lock").get(id).cloned()
    }

    /// The platform's own layers first, then by id.
    pub fn all(&self) -> Vec<Arc<Layer>> {
        let mut out: Vec<_> = self
            .by_id
            .read()
            .expect("layers lock")
            .values()
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            (b.owner == PLATFORM)
                .cmp(&(a.owner == PLATFORM))
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn visible(&self, c: &Caller) -> Vec<Arc<Layer>> {
        self.all()
            .into_iter()
            .filter(|l| c.can_see(&l.owner, l.visibility))
            .collect()
    }

    /// What the style draws: the signals layer only on the console's map. A product's map
    /// already shows the junctions it runs; the rest would be noise there.
    pub fn drawn(&self, c: &Caller) -> Vec<Arc<Layer>> {
        self.visible(c)
            .into_iter()
            .filter(|l| l.id != SIGNALS_LAYER || c.is_operator())
            .collect()
    }

    pub async fn load(&self, db: &PgPool) -> sqlx::Result<()> {
        let rows: Vec<LayerRow> = sqlx::query_as(
            "SELECT l.id, l.owner, o.name, l.name, l.geometry_type, l.visibility, l.public_fields,
                    l.style, l.created_at, l.updated_at, l.last_sync_at
               FROM maps.layers l JOIN maps.owners o ON o.id = l.owner",
        )
        .fetch_all(db)
        .await?;
        let by_id = rows
            .into_iter()
            .map(|r| {
                let style = match &r.7 {
                    serde_json::Value::Object(m) if !m.is_empty() => {
                        serde_json::from_value(r.7.clone())
                            .unwrap_or_else(|_| Style::default_for(&r.4))
                    }
                    _ => Style::default_for(&r.4),
                };
                let l = Layer {
                    id: r.0.clone(),
                    owner: r.1,
                    owner_name: r.2,
                    name: r.3,
                    visibility: Visibility::parse(&r.5).unwrap_or(Visibility::Private),
                    geometry_type: r.4,
                    public_fields: r.6,
                    style,
                    created_at: r.8,
                    updated_at: r.9,
                    last_sync_at: r.10,
                };
                (r.0, Arc::new(l))
            })
            .collect();
        *self.by_id.write().expect("layers lock") = by_id;
        self.version.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert!(valid_layer_id("traffic.junctions"));
        assert!(valid_layer_id("street-lights.poles_2"));
        assert!(!valid_layer_id("Traffic.junctions"));
        assert!(!valid_layer_id("traffic"));
        assert!(!valid_layer_id("traffic.2x"));
        assert!(!valid_layer_id(&format!("t.{}", "a".repeat(42))));
        assert!(valid_external_id("J-12:a.b_c"));
        assert!(!valid_external_id("a b"));
        assert!(valid_status("online"));
        assert!(!valid_status("Online"));
        assert!(valid_colour("#12805C"));
        assert!(!valid_colour("#12805"));
        assert!(valid_owner_id("traffic"));
        assert!(!valid_owner_id("t"));
    }
}
