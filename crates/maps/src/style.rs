//! The style a product's map loads: the basemap's own, with every layer the caller can see added
//! on top, each drawn as its style says (inlights-maps docs/layers.md, "How a layer is drawn").
//!
//! Everything live is a paint property reading feature-state first and the tile second, so a map
//! following `/v1/live` recolours at once with no tile reloaded. MapLibre reads feature-state
//! only in paint, never in layout or filters, which is why each pie slice and lens is a layer of
//! its own whose colour or opacity changes.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Value, json};

use crate::layers::{DRAW_HEAD, DRAW_PIE, Layer, SIGNALS_LAYER};

pub const THINGS_SOURCE: &str = "inlights-things";

const LAMP_RED: &str = "#E5484D";
const LAMP_AMBER: &str = "#F5A524";
const LAMP_GREEN: &str = "#30A46C";
const LAMP_GREY: &str = "#9AA4AE";
/// A junction has at most this many phases drawn.
const MAX_SLICES: usize = 6;
const FADED_OPACITY: f64 = 0.45;

fn status_expr() -> Value {
    json!(["coalesce", ["feature-state", "status"], ["get", "status"]])
}
fn aspect_expr() -> Value {
    json!([
        "coalesce",
        ["feature-state", "aspect"],
        ["get", "aspect"],
        "grey"
    ])
}
fn slice_expr() -> Value {
    json!(["coalesce", ["feature-state", "slice"], ["get", "slice"], -1])
}
fn dark_expr() -> Value {
    json!([
        "any",
        ["==", aspect_expr(), "grey"],
        ["==", status_expr(), "offline"]
    ])
}
fn flashing_expr() -> Value {
    json!([
        "all",
        ["==", aspect_expr(), "amber"],
        ["==", slice_expr(), -1]
    ])
}
fn aspect_colour() -> Value {
    json!([
        "match",
        aspect_expr(),
        "green",
        LAMP_GREEN,
        "amber",
        LAMP_AMBER,
        "red",
        LAMP_RED,
        LAMP_GREY
    ])
}

fn zoomed(stops: &[f64]) -> Value {
    let mut v = vec![json!("interpolate"), json!(["linear"]), json!(["zoom"])];
    v.extend(stops.iter().map(|s| json!(s)));
    Value::Array(v)
}

/// What the basemap version offers the drawings.
pub struct Base<'a> {
    pub icons: &'a HashSet<String>,
    /// A font stack the basemap already uses, for labels.
    pub font: &'a [Value],
}

impl Base<'_> {
    fn has_all(&self, names: &[String]) -> bool {
        names.iter().all(|n| self.icons.contains(n))
    }
}

pub fn status_colour(colors: &BTreeMap<String, String>) -> Value {
    if colors.is_empty() {
        return json!("#8B95A1");
    }
    let mut expr = vec![
        json!("match"),
        json!(["coalesce", ["feature-state", "status"], ["get", "status"]]),
    ];
    for (k, v) in colors {
        expr.push(json!(k));
        expr.push(json!(v));
    }
    expr.push(json!("#8B95A1"));
    Value::Array(expr)
}

struct Kit {
    id: String,
    meta: Value,
    filter: Value,
    colour: Value,
    minzoom: f64,
}

impl Kit {
    fn new(l: &Layer) -> Self {
        Self {
            id: format!("things:{}", l.id),
            meta: json!({"inlights:layer": l.id}),
            filter: json!(["==", ["get", "layer"], l.id]),
            colour: status_colour(&l.style.colors),
            minzoom: l.style.minzoom,
        }
    }

    fn layer(&self, kind: &str, typ: &str) -> serde_json::Map<String, Value> {
        let Value::Object(m) = json!({
            "id": format!("{}:{kind}", self.id),
            "type": typ,
            "source": THINGS_SOURCE,
            "source-layer": "things",
            "minzoom": self.minzoom,
            "filter": self.filter,
            "metadata": self.meta,
        }) else {
            unreachable!()
        };
        m
    }
}

fn pie_icon(n: usize, k: usize) -> String {
    format!("inlights-pie-{n}-{k}")
}

fn pie_icons() -> Vec<String> {
    let mut out = vec!["inlights-pie-ring".to_owned()];
    for n in 1..=MAX_SLICES {
        for k in 1..=n {
            out.push(pie_icon(n, k));
        }
    }
    out
}

fn head_icons() -> Vec<String> {
    [
        "inlights-head",
        "inlights-head-lens-red",
        "inlights-head-lens-amber",
        "inlights-head-lens-green",
    ]
    .map(String::from)
    .to_vec()
}

/// The layers drawing `visible`: areas under lines under points.
pub fn thing_layers(visible: &[std::sync::Arc<Layer>], base: &Base) -> Vec<Value> {
    let order = |t: &str| match t {
        "polygon" => 0,
        "line" => 1,
        _ => 2,
    };
    let mut ls: Vec<_> = visible.to_vec();
    ls.sort_by_key(|l| order(&l.geometry_type));
    ls.iter().flat_map(|l| layer_style(l, base)).collect()
}

fn layer_style(l: &Layer, base: &Base) -> Vec<Value> {
    let k = Kit::new(l);
    match l.geometry_type.as_str() {
        "polygon" => {
            let mut fill = k.layer("ring", "fill");
            fill.insert(
                "paint".into(),
                json!({"fill-color": k.colour, "fill-opacity": 0.22}),
            );
            let mut edge = k.layer("icon", "line");
            edge.insert(
                "paint".into(),
                json!({"line-color": k.colour, "line-width": 2}),
            );
            return vec![fill.into(), edge.into()];
        }
        "line" => {
            let mut line = k.layer("ring", "line");
            line.insert(
                "layout".into(),
                json!({"line-cap": "round", "line-join": "round"}),
            );
            line.insert(
                "paint".into(),
                json!({"line-color": k.colour, "line-width": zoomed(&[12.0, 2.0, 18.0, 6.0])}),
            );
            return vec![line.into()];
        }
        _ => {}
    }
    if l.style.draw == DRAW_PIE && base.has_all(&pie_icons()) {
        let mut out = pie_layers(&k);
        out.extend(label_layer(&k, l, base));
        return out;
    }
    if l.style.draw == DRAW_HEAD && base.has_all(&head_icons()) {
        let mut out = head_layers(&k, l);
        out.extend(label_layer(&k, l, base));
        return out;
    }
    let mut icon = format!("inlights-{}", l.style.icon);
    let has_icon = !l.style.icon.is_empty() && l.style.icon != "dot" && base.icons.contains(&icon);
    let faded = l.id == SIGNALS_LAYER;
    let mut kit = k;
    let mut opacity = json!(1);
    if faded {
        // Signals a product already runs are drawn by that product's own layer.
        kit.filter = json!(["all", kit.filter, ["!=", ["get", "status"], "linked"]]);
        opacity = json!(["case", ["==", status_expr(), "linked"], 0, FADED_OPACITY]);
        if icon == "inlights-signal" && base.icons.contains("inlights-signal-grey") {
            icon = "inlights-signal-grey".into();
        }
    }
    let mut ring = kit.layer("ring", "circle");
    let radius = if has_icon {
        zoomed(&[10.0, 5.0, 14.0, 10.0, 18.0, 16.0])
    } else {
        zoomed(&[10.0, 3.0, 14.0, 6.0, 18.0, 10.0])
    };
    ring.insert(
        "paint".into(),
        json!({
            "circle-radius": radius, "circle-color": kit.colour,
            "circle-stroke-color": "#FFFFFF", "circle-stroke-width": 1.5,
            "circle-opacity": opacity, "circle-stroke-opacity": opacity,
        }),
    );
    let mut out: Vec<Value> = vec![ring.into()];
    if has_icon {
        let mut sym = kit.layer("icon", "symbol");
        let mut layout = json!({
            "icon-image": icon, "icon-allow-overlap": true, "icon-ignore-placement": true,
            "icon-size": zoomed(&[10.0, 0.5, 14.0, 0.8, 18.0, 1.1]),
        });
        if l.style.rotates() {
            layout["icon-rotate"] = json!(["coalesce", ["get", "heading"], 0]);
            layout["icon-rotation-alignment"] = json!("map");
        }
        sym.insert("layout".into(), layout);
        if faded {
            sym.insert("paint".into(), json!({"icon-opacity": opacity}));
        }
        out.push(sym.into());
    }
    out.extend(label_layer(&kit, l, base));
    out
}

fn label_layer(k: &Kit, l: &Layer, base: &Base) -> Vec<Value> {
    if !l.style.label || base.font.is_empty() {
        return vec![];
    }
    let mut lab = k.layer("label", "symbol");
    lab.insert("filter".into(), json!(["all", k.filter, ["has", "label"]]));
    lab.insert(
        "layout".into(),
        json!({
            "text-field": ["get", "label"], "text-font": base.font, "text-size": 12,
            "text-anchor": "left", "text-offset": [1.1, 0], "text-optional": true,
        }),
    );
    lab.insert(
        "paint".into(),
        json!({"text-color": "#1A2733", "text-halo-color": "#FFFFFF", "text-halo-width": 1.5}),
    );
    vec![lab.into()]
}

/// A junction as a pie of its phases, each slice lit as the live value says.
fn pie_layers(k: &Kit) -> Vec<Value> {
    let size = zoomed(&[10.0, 0.45, 13.0, 0.7, 15.0, 1.0, 18.0, 1.15]);
    let n = json!([
        "max",
        1,
        ["min", MAX_SLICES, ["coalesce", ["get", "slices"], 1]]
    ]);
    let symbol = |kind: &str, image: Value, filter: Value| {
        let mut l = k.layer(kind, "symbol");
        l.insert("filter".into(), filter);
        l.insert(
            "layout".into(),
            json!({
                "icon-image": image, "icon-size": size,
                "icon-allow-overlap": true, "icon-ignore-placement": true,
            }),
        );
        l
    };
    let mut halo = k.layer("ring", "circle");
    halo.insert(
        "paint".into(),
        json!({
            "circle-radius": zoomed(&[10.0, 10.0, 13.0, 16.0, 15.0, 23.0, 18.0, 26.0]),
            "circle-color": ["case", dark_expr(), LAMP_GREY, flashing_expr(), LAMP_AMBER, k.colour],
            "circle-opacity": ["case", dark_expr(), 0.25, flashing_expr(), 0.35,
                ["==", status_expr(), "online"], 0.1, 0.3],
            "circle-pitch-alignment": "map",
        }),
    );
    let mut out: Vec<Value> = vec![halo.into()];
    for i in 1..=MAX_SLICES {
        let filter = if i > 1 {
            json!(["all", k.filter, [">=", n, i]])
        } else {
            k.filter.clone()
        };
        let image = json!([
            "concat",
            "inlights-pie-",
            ["to-string", n],
            "-",
            i.to_string()
        ]);
        let mut slice = symbol(&format!("slice-{i}"), image, filter);
        slice.insert(
            "paint".into(),
            json!({
                "icon-color": ["case",
                    dark_expr(), LAMP_GREY,
                    ["==", slice_expr(), -1], aspect_colour(),
                    ["==", slice_expr(), i - 1], aspect_colour(),
                    LAMP_RED,
                ],
            }),
        );
        out.push(slice.into());
    }
    out.push(symbol("icon", json!("inlights-pie-ring"), k.filter.clone()).into());
    out
}

/// A traffic light as a signal head, its one lit lens as the live value says.
fn head_layers(k: &Kit, l: &Layer) -> Vec<Value> {
    let size = zoomed(&[15.0, 0.75, 17.0, 1.0, 19.0, 1.25]);
    let layout = |image: &str| {
        let mut m = json!({
            "icon-image": image, "icon-size": size,
            "icon-allow-overlap": true, "icon-ignore-placement": true,
        });
        if l.style.rotates() {
            m["icon-rotate"] = json!(["coalesce", ["get", "heading"], 0]);
            m["icon-rotation-alignment"] = json!("map");
        }
        m
    };
    let mut body = k.layer("icon", "symbol");
    body.insert("layout".into(), layout("inlights-head"));
    let mut out: Vec<Value> = vec![body.into()];
    for lamp in ["red", "amber", "green"] {
        let mut lens = k.layer(&format!("lens-{lamp}"), "symbol");
        lens.insert(
            "layout".into(),
            layout(&format!("inlights-head-lens-{lamp}")),
        );
        lens.insert(
            "paint".into(),
            json!({
                "icon-opacity": ["case",
                    ["all", ["==", aspect_expr(), lamp], ["!=", status_expr(), "offline"]], 1,
                    0,
                ],
            }),
        );
        out.push(lens.into());
    }
    out
}

/// The basemap's style text with its placeholders filled for `base`, the caller's own URL
/// prefix (`https://maps.inlights.ai/v1/k/<key>`), and the things added.
pub fn build(
    template: &str,
    base_url: &str,
    sprite: Option<&str>,
    visible: &[std::sync::Arc<Layer>],
    base: &Base,
) -> Result<Vec<u8>, String> {
    let text = template
        // Data built for the traffic server's own API.
        .replace("__ORIGIN__/api/maps/assets/", &format!("{base_url}/"))
        .replace("__ORIGIN__/tiles/", &format!("{base_url}/tiles/"))
        .replace("__BASE__", base_url);
    let mut style: Value =
        serde_json::from_str(&text).map_err(|e| format!("map data style: {e}"))?;
    let Some(obj) = style.as_object_mut() else {
        return Err("map data style is not an object".into());
    };
    obj.insert("name".into(), json!("Inlights Maps"));
    if let Some(name) = sprite {
        obj.insert(
            "sprite".into(),
            json!(format!("{base_url}/sprites/{name}/light")),
        );
    }
    let sources = obj
        .entry("sources")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("map data style sources is not an object")?;
    sources.insert(
        THINGS_SOURCE.into(),
        json!({
            "type": "vector",
            "tiles": [format!("{base_url}/things/{{z}}/{{x}}/{{y}}")],
            "minzoom": 4,
            "maxzoom": 16,
            "promoteId": "fid",
        }),
    );
    let mut layers = match obj.remove("layers") {
        Some(Value::Array(a)) => a,
        _ => vec![],
    };
    layers.extend(thing_layers(visible, base));
    obj.insert("layers".into(), Value::Array(layers));
    serde_json::to_vec(&style).map_err(|e| e.to_string())
}

/// The first font stack the basemap style uses.
pub fn first_font(style: &str) -> Vec<Value> {
    let Ok(v) = serde_json::from_str::<Value>(style) else {
        return vec![];
    };
    v.get("layers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|l| l.get("layout")?.get("text-font")?.as_array())
        .find(|f| !f.is_empty())
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use time::OffsetDateTime;

    use super::*;
    use crate::access::Visibility;
    use crate::layers::Style;

    fn layer(id: &str, geometry: &str, style: Style) -> Arc<Layer> {
        Arc::new(Layer {
            id: id.into(),
            owner: id.split('.').next().unwrap().into(),
            owner_name: "x".into(),
            name: "x".into(),
            geometry_type: geometry.into(),
            visibility: Visibility::Shared,
            public_fields: vec![],
            style,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            last_sync_at: None,
        })
    }

    #[test]
    fn drawings_need_their_icons() {
        let junctions = layer(
            "traffic.junctions",
            "point",
            Style::first("traffic.junctions", "point"),
        );
        let mut icons: HashSet<String> = HashSet::new();
        let font = vec![json!("Noto Sans Regular")];
        let without = thing_layers(
            std::slice::from_ref(&junctions),
            &Base {
                icons: &icons,
                font: &font,
            },
        );
        // No pie icons: the plain ring (the junction icon is missing too).
        assert_eq!(without.len(), 1);
        assert_eq!(without[0]["id"], "things:traffic.junctions:ring");

        icons.extend(pie_icons());
        let with = thing_layers(
            &[junctions],
            &Base {
                icons: &icons,
                font: &font,
            },
        );
        let ids: Vec<&str> = with.iter().map(|l| l["id"].as_str().unwrap()).collect();
        assert_eq!(ids.first(), Some(&"things:traffic.junctions:ring"));
        assert!(ids.contains(&"things:traffic.junctions:slice-6"));
        assert_eq!(ids.last(), Some(&"things:traffic.junctions:icon"));
    }

    #[test]
    fn the_style_adds_things_to_the_basemap() {
        let template = r#"{"version":8,"sprite":"__BASE__/sprites/v4/light","glyphs":"__BASE__/fonts/{fontstack}/{range}.pbf",
            "sources":{"area":{"type":"vector","tiles":["__ORIGIN__/tiles/area/{z}/{x}/{y}"]}},
            "layers":[{"id":"roads","type":"line","source":"area","layout":{"text-font":["Noto Sans Regular"]}}]}"#;
        let poly = layer("parking.lots", "polygon", Style::default_for("polygon"));
        let pts = layer("street-lights.poles", "point", Style::default_for("point"));
        let icons = HashSet::new();
        let font = first_font(template);
        assert_eq!(font, vec![json!("Noto Sans Regular")]);
        let out = build(
            template,
            "https://maps.test/v1/k/ilm_b_x",
            Some("inlights-abc"),
            &[pts, poly],
            &Base {
                icons: &icons,
                font: &font,
            },
        )
        .unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(
            v["sprite"],
            "https://maps.test/v1/k/ilm_b_x/sprites/inlights-abc/light"
        );
        assert_eq!(
            v["glyphs"],
            "https://maps.test/v1/k/ilm_b_x/fonts/{fontstack}/{range}.pbf"
        );
        assert_eq!(
            v["sources"]["area"]["tiles"][0],
            "https://maps.test/v1/k/ilm_b_x/tiles/area/{z}/{x}/{y}"
        );
        assert_eq!(
            v["sources"][THINGS_SOURCE]["tiles"][0],
            "https://maps.test/v1/k/ilm_b_x/things/{z}/{x}/{y}"
        );
        let ids: Vec<&str> = v["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap())
            .collect();
        // Areas before points.
        assert_eq!(
            ids,
            [
                "roads",
                "things:parking.lots:ring",
                "things:parking.lots:icon",
                "things:street-lights.poles:ring"
            ]
        );
    }
}
