//! A thing on the map, as a product sends it and as it is kept: its geometry checked and written
//! one way only, so the same thing sent twice is "unchanged", and every change it makes put into
//! words for its history.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use time::OffsetDateTime;

use crate::layers::{Layer, valid_external_id, valid_status};

const MAX_VERTICES: usize = 20_000;

fn geometry_types(layer: &str) -> &'static [&'static str] {
    match layer {
        "point" => &["Point", "MultiPoint"],
        "line" => &["LineString", "MultiLineString"],
        "polygon" => &["Polygon", "MultiPolygon"],
        _ => &[],
    }
}

pub fn valid_geometry_type(t: &str) -> bool {
    !geometry_types(t).is_empty()
}

/// The geometry as kept: `{"type":…,"coordinates":…}` with every position rounded to 7
/// decimals (about a centimetre).
pub fn canonical_geometry(raw: Option<&Value>, layer_geometry: &str) -> Result<String, String> {
    let g = match raw {
        None | Some(Value::Null) => return Err("a geometry is required".into()),
        Some(Value::Object(m)) => m,
        Some(_) => return Err("the geometry is not GeoJSON".into()),
    };
    let t = g.get("type").and_then(Value::as_str).unwrap_or_default();
    if !geometry_types(layer_geometry).contains(&t) {
        let what = if t.is_empty() {
            "geometry with no type"
        } else {
            t
        };
        return Err(format!(
            "this layer holds {layer_geometry} things; a {what} does not fit"
        ));
    }
    let mut n = 0;
    let mut out = String::new();
    write_coords(
        &mut out,
        g.get("coordinates").unwrap_or(&Value::Null),
        &mut n,
    )?;
    if n == 0 {
        return Err("the geometry has no coordinates".into());
    }
    Ok(format!(r#"{{"type":"{t}","coordinates":{out}}}"#))
}

fn write_coords(b: &mut String, v: &Value, n: &mut usize) -> Result<(), String> {
    let Value::Array(arr) = v else {
        return Err("coordinates must be arrays of [longitude, latitude]".into());
    };
    if arr.len() >= 2
        && let Some(lng) = arr[0].as_f64()
    {
        let lat = arr[1].as_f64();
        let Some(lat) = lat.filter(|_| arr.len() <= 3) else {
            return Err("a position is [longitude, latitude]".into());
        };
        if !(-180.0..=180.0).contains(&lng) || !(-90.0..=90.0).contains(&lat) {
            return Err(format!("[{lng}, {lat}] is not a longitude and latitude"));
        }
        *n += 1;
        if *n > MAX_VERTICES {
            return Err(format!(
                "a geometry may have at most {MAX_VERTICES} positions"
            ));
        }
        b.push_str(&format!("[{},{}]", round7(lng), round7(lat)));
        return Ok(());
    }
    b.push('[');
    for (i, e) in arr.iter().enumerate() {
        if i > 0 {
            b.push(',');
        }
        write_coords(b, e, n)?;
    }
    b.push(']');
    Ok(())
}

fn round7(f: f64) -> String {
    let r = (f * 1e7).round() / 1e7;
    // Shortest form that reads back the same: 73 not 73.0, 33.6844 not 33.684400000000004.
    let s = format!("{r}");
    if r == 0.0 { "0".into() } else { s }
}

/// The first position of a canonical geometry.
fn first_position(canonical: &str) -> Option<(f64, f64)> {
    let i = canonical.find(r#""coordinates":"#)?;
    let s = canonical[i + 14..].trim_start_matches('[');
    let end = s.find(']')?;
    let mut parts = s[..end].split(',');
    let lng = parts.next()?.parse().ok()?;
    let lat = parts.next()?.parse().ok()?;
    Some((lng, lat))
}

pub fn metres(lng1: f64, lat1: f64, lng2: f64, lat2: f64) -> f64 {
    const R: f64 = 6_371_008.8;
    let rad = std::f64::consts::PI / 180.0;
    let d_lat = (lat2 - lat1) * rad;
    let d_lng = (lng2 - lng1) * rad;
    let a = (d_lat / 2.0).sin().powi(2)
        + (lat1 * rad).cos() * (lat2 * rad).cos() * (d_lng / 2.0).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

/// JSON written with its object keys sorted at every level, so equal values read the same.
pub fn canonical_json(v: &Value) -> String {
    let mut out = String::new();
    write_canonical(&mut out, v);
    out
}

fn write_canonical(out: &mut String, v: &Value) {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*k).clone()).to_string());
                out.push(':');
                write_canonical(out, &m[*k]);
            }
            out.push('}');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(out, e);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

pub fn canonical_properties(raw: Option<&Value>) -> Result<String, String> {
    match raw {
        None | Some(Value::Null) => Ok("{}".into()),
        Some(v @ Value::Object(_)) => {
            let s = canonical_json(v);
            if s.len() > 8192 {
                return Err("properties may be at most 8 KB".into());
            }
            Ok(s)
        }
        Some(_) => Err("properties must be a JSON object".into()),
    }
}

/// A thing as a product sends it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct In {
    /// In a sync list only; the URL names it otherwise.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub geometry: Option<Value>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub status_detail: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub status_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub properties: Option<Value>,
}

/// A thing as kept.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub geom: String,
    pub name: String,
    pub kind: String,
    pub props: String,
    pub status: String,
    pub detail: String,
    pub status_at: Option<OffsetDateTime>,
    pub updated_at: Option<OffsetDateTime>,
    pub deleted: bool,
    /// The live value as kept, "" for none; never part of a diff.
    pub live: String,
}

pub struct Item {
    pub id: String,
    pub row: Row,
    pub has_status: bool,
}

/// Microseconds, as Postgres keeps them, so a time read back equals the one written.
pub fn micros(t: OffsetDateTime) -> OffsetDateTime {
    t.replace_nanosecond(t.nanosecond() / 1000 * 1000)
        .unwrap_or(t)
}

pub fn normalise(l: &Layer, id: &str, input: &In, now: OffsetDateTime) -> Result<Item, String> {
    if !valid_external_id(id) {
        return Err(format!(
            "{id:?} is not a usable id: letters, digits and . _ : - only, up to 128"
        ));
    }
    let geom = canonical_geometry(input.geometry.as_ref(), &l.geometry_type)?;
    let props = canonical_properties(input.properties.as_ref())?;
    let name = input.name.trim();
    if name.chars().count() > 200 {
        return Err("a name may be at most 200 characters".into());
    }
    let kind = input.kind.trim();
    if kind.len() > 64 {
        return Err("a kind may be at most 64 characters".into());
    }
    let mut it = Item {
        id: id.to_owned(),
        row: Row {
            geom,
            name: name.to_owned(),
            kind: kind.to_owned(),
            props,
            ..Row::default()
        },
        has_status: false,
    };
    if !input.status.is_empty() {
        if !valid_status(&input.status) {
            return Err("a status is one lower-case word, such as online".into());
        }
        if input.status_detail.chars().count() > 200 {
            return Err("a status detail may be at most 200 characters".into());
        }
        it.has_status = true;
        it.row.status = input.status.clone();
        it.row.detail = input.status_detail.trim().to_owned();
        it.row.status_at = Some(micros(
            input
                .status_at
                .map(|t| t.to_offset(time::UtcOffset::UTC))
                .unwrap_or(now),
        ));
    }
    Ok(it)
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum State {
    Added,
    Changed,
    Unchanged,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Changed => "changed",
            Self::Unchanged => "unchanged",
        }
    }
}

pub struct Change {
    pub state: State,
    pub write: Row,
    pub events: Vec<String>,
    pub status_only: bool,
}

/// What writing `it` over `old` changes. A status older than the one kept is ignored, as is a
/// missing one (the old stays).
pub fn diff(l: &Layer, old: Option<&Row>, it: &Item) -> Change {
    let mut w = it.row.clone();
    if let Some(old) = old {
        let stale = matches!((old.status_at, w.status_at), (Some(o), Some(n)) if n < o);
        if !it.has_status || stale {
            w.status = old.status.clone();
            w.detail = old.detail.clone();
            w.status_at = old.status_at;
        }
    }
    let Some(old) = old.filter(|o| !o.deleted) else {
        let mut events = vec!["Added".to_owned()];
        if !w.status.is_empty() {
            events.push(status_text(l, &w.status, &w.detail));
        }
        return Change {
            state: State::Added,
            write: w,
            events,
            status_only: false,
        };
    };
    let mut events = Vec::new();
    let moved = old.geom != w.geom;
    if moved {
        events.push(move_text(&old.geom, &w.geom));
    }
    let renamed = old.name != w.name;
    if renamed {
        events.push(format!("Renamed to {}", quote_or_none(&w.name)));
    }
    let status_changed = old.status != w.status || old.detail != w.detail;
    if status_changed {
        events.push(status_text(l, &w.status, &w.detail));
    }
    let other = old.kind != w.kind || old.props != w.props;
    if other && !moved && !renamed {
        events.push("Details changed".into());
    }
    if !moved && !renamed && !status_changed && !other {
        return Change {
            state: State::Unchanged,
            write: w,
            events: vec![],
            status_only: false,
        };
    }
    Change {
        state: State::Changed,
        write: w,
        events,
        status_only: status_changed && !moved && !renamed && !other,
    }
}

pub fn status_text(l: &Layer, status: &str, detail: &str) -> String {
    let word = l
        .style
        .status_words
        .get(status)
        .filter(|w| !w.is_empty())
        .map(String::as_str)
        .unwrap_or(if status.is_empty() { "none" } else { status });
    if detail.is_empty() {
        format!("Now {word}")
    } else {
        format!("Now {word}: {detail}")
    }
}

fn move_text(from: &str, to: &str) -> String {
    match (first_position(from), first_position(to)) {
        (Some((a, b)), Some((c, d)))
            if from.contains(r#""Point""#) && to.contains(r#""Point""#) =>
        {
            let m = metres(a, b, c, d);
            if m < 1.0 {
                "Moved less than a metre".into()
            } else if m < 1000.0 {
                format!("Moved {m:.0} m")
            } else {
                format!("Moved {:.1} km", m / 1000.0)
            }
        }
        _ => "Shape changed".into(),
    }
}

fn quote_or_none(s: &str) -> String {
    if s.is_empty() {
        "no name".into()
    } else {
        format!("\"{s}\"")
    }
}

/// A thing as GeoJSON.
#[derive(Debug, Clone, Serialize)]
pub struct Feature {
    #[serde(rename = "type")]
    pub kind: &'static str,
    /// `<layer>/<id>`.
    pub id: String,
    pub geometry: Value,
    pub properties: Props,
}

#[derive(Debug, Clone, Serialize)]
pub struct Props {
    pub layer: String,
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub status_detail: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub status_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
    pub properties: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<Value>,
}

pub fn feature(l: &Layer, id: &str, r: &Row, public_only: bool) -> Feature {
    let mut props: Value = serde_json::from_str(&r.props).unwrap_or(Value::Object(Map::new()));
    let mut detail = r.detail.clone();
    if public_only {
        let allowed = |k: &str| l.public_fields.iter().any(|f| f == k);
        if !allowed("status_detail") {
            detail.clear();
        }
        if let Value::Object(m) = &mut props {
            // A thing's heading and label are drawn on the map anyway.
            m.retain(|k, _| allowed(k) || k == "heading" || k == "label");
        }
    }
    if !props.is_object() {
        props = Value::Object(Map::new());
    }
    let live = (!r.live.is_empty() && r.live != "null")
        .then(|| serde_json::from_str(&r.live).ok())
        .flatten();
    Feature {
        kind: "Feature",
        id: format!("{}/{id}", l.id),
        geometry: serde_json::from_str(&r.geom).unwrap_or(Value::Null),
        properties: Props {
            layer: l.id.clone(),
            id: id.to_owned(),
            name: r.name.clone(),
            kind: r.kind.clone(),
            status: r.status.clone(),
            status_detail: detail,
            status_at: r.status_at,
            updated_at: r.updated_at,
            properties: props,
            live,
        },
    }
}

/// A feature already made for every key, cut down for a public key.
pub fn public_feature(l: &Layer, f: &Value) -> Value {
    let mut f = f.clone();
    let allowed = |k: &str| l.public_fields.iter().any(|x| x == k);
    if let Some(p) = f.get_mut("properties").and_then(Value::as_object_mut) {
        if !allowed("status_detail") {
            p.remove("status_detail");
        }
        if let Some(Value::Object(m)) = p.get_mut("properties") {
            m.retain(|k, _| allowed(k) || k == "heading" || k == "label");
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::access::Visibility;
    use crate::layers::Style;

    fn layer() -> Layer {
        Layer {
            id: "traffic.junctions".into(),
            owner: "traffic".into(),
            owner_name: "Smart Traffic".into(),
            name: "Junctions".into(),
            geometry_type: "point".into(),
            visibility: Visibility::Shared,
            public_fields: vec!["phase".into()],
            style: Style::default_for("point"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            last_sync_at: None,
        }
    }

    fn point(lng: f64, lat: f64) -> In {
        In {
            geometry: Some(json!({"type": "Point", "coordinates": [lng, lat]})),
            ..In::default()
        }
    }

    #[test]
    fn geometry_is_kept_one_way() {
        let g = canonical_geometry(
            Some(&json!({"type": "Point", "coordinates": [73.04791234567, 33.6844]})),
            "point",
        )
        .unwrap();
        assert_eq!(g, r#"{"type":"Point","coordinates":[73.0479123,33.6844]}"#);
        assert!(
            canonical_geometry(
                Some(&json!({"type": "LineString", "coordinates": [[1, 2], [3, 4]]})),
                "point"
            )
            .unwrap_err()
            .contains("holds point things")
        );
        assert!(
            canonical_geometry(
                Some(&json!({"type": "Point", "coordinates": [200, 1]})),
                "point"
            )
            .is_err()
        );
        assert!(canonical_geometry(None, "point").is_err());
        let line = canonical_geometry(
            Some(&json!({"type": "MultiLineString", "coordinates": [[[1, 2], [3, 4]], [[5, 6], [7, 8.5]]]})),
            "line",
        )
        .unwrap();
        assert_eq!(
            line,
            r#"{"type":"MultiLineString","coordinates":[[[1,2],[3,4]],[[5,6],[7,8.5]]]}"#
        );
    }

    #[test]
    fn properties_sort_their_keys() {
        assert_eq!(
            canonical_properties(Some(&json!({"b": 1, "a": {"y": true, "x": null}}))).unwrap(),
            r#"{"a":{"x":null,"y":true},"b":1}"#
        );
        assert!(canonical_properties(Some(&json!([1]))).is_err());
    }

    #[test]
    fn diffs_put_changes_into_words() {
        let l = layer();
        let now = OffsetDateTime::now_utc();
        let a = normalise(&l, "J1", &point(73.0, 33.0), now).unwrap();
        let c = diff(&l, None, &a);
        assert_eq!(c.state, State::Added);
        assert_eq!(c.events, ["Added"]);

        let same = diff(&l, Some(&c.write), &a);
        assert_eq!(same.state, State::Unchanged);

        let mut moved = point(73.0001, 33.0);
        moved.name = "Zero Point".into();
        let b = normalise(&l, "J1", &moved, now).unwrap();
        let c2 = diff(&l, Some(&c.write), &b);
        assert_eq!(c2.state, State::Changed);
        assert_eq!(c2.events, ["Moved 9 m", "Renamed to \"Zero Point\""]);

        let mut st = moved.clone();
        st.status = "offline".into();
        st.status_detail = "no heartbeat".into();
        let s = normalise(&l, "J1", &st, now).unwrap();
        let c3 = diff(&l, Some(&c2.write), &s);
        assert!(c3.status_only);
        assert_eq!(c3.events, ["Now Offline: no heartbeat"]);

        // An older status than the one kept is ignored.
        let mut old = st.clone();
        old.status = "online".into();
        old.status_at = Some(now - time::Duration::minutes(5));
        let o = normalise(&l, "J1", &old, now).unwrap();
        assert_eq!(diff(&l, Some(&c3.write), &o).state, State::Unchanged);
    }

    #[test]
    fn public_keys_see_only_public_fields() {
        let l = layer();
        let mut input = point(73.0, 33.0);
        input.properties = Some(json!({"phase": 2, "secret": "x", "heading": 90}));
        input.status = "online".into();
        input.status_detail = "fine".into();
        let it = normalise(&l, "J1", &input, OffsetDateTime::now_utc()).unwrap();
        let f = feature(&l, "J1", &it.row, true);
        assert_eq!(f.properties.properties, json!({"phase": 2, "heading": 90}));
        assert_eq!(f.properties.status_detail, "");
        let full = serde_json::to_value(feature(&l, "J1", &it.row, false)).unwrap();
        let cut = public_feature(&l, &full);
        assert_eq!(
            cut["properties"]["properties"],
            json!({"phase": 2, "heading": 90})
        );
        assert!(cut["properties"].get("status_detail").is_none());
    }
}
