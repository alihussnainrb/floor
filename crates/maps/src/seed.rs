//! Seeding `maps.signals` from the map data's `lights.json`: OpenStreetMap's traffic signals,
//! grouped into junctions (lights within 60 m of each other are one junction).

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

use crate::things::{In, metres};

pub const LINK_M: f64 = 60.0;

#[derive(Debug, Clone, Deserialize)]
pub struct Light {
    pub id: i64,
    pub lng: f64,
    pub lat: f64,
    #[serde(default)]
    pub roads: Vec<Road>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Road {
    #[serde(default)]
    pub names: Vec<String>,
}

#[derive(Deserialize)]
struct LightsFile {
    lights: Vec<Light>,
}

pub fn read_lights(bytes: &[u8]) -> Result<Vec<Light>, String> {
    serde_json::from_slice::<LightsFile>(bytes)
        .map(|f| f.lights)
        .map_err(|e| format!("lights.json: {e}"))
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// One junction per group of lights, at their middle, named after its two busiest roads.
pub fn junctions(lights: &[Light], seeded_at: OffsetDateTime) -> Vec<In> {
    let mut parent: Vec<usize> = (0..lights.len()).collect();
    // Degrees of latitude, about 67 m: neighbours are within one cell.
    const CELL: f64 = 0.0006;
    let cell_of = |l: &Light| {
        (
            (l.lng / CELL * (l.lat.to_radians()).cos()).floor() as i64,
            (l.lat / CELL).floor() as i64,
        )
    };
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, l) in lights.iter().enumerate() {
        grid.entry(cell_of(l)).or_default().push(i);
    }
    for (i, l) in lights.iter().enumerate() {
        let (x, y) = cell_of(l);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &j in grid
                    .get(&(x + dx, y + dy))
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                {
                    if j > i && metres(l.lng, l.lat, lights[j].lng, lights[j].lat) <= LINK_M {
                        let (a, b) = (find(&mut parent, j), find(&mut parent, i));
                        parent[a] = b;
                    }
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..lights.len() {
        let root = find(&mut parent, i);
        groups.entry(root).or_default().push(i);
    }
    let seeded = seeded_at
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default();
    let mut out: Vec<In> = groups
        .into_values()
        .map(|mut members| {
            members.sort_by_key(|&m| lights[m].id);
            let n = members.len() as f64;
            let (lng, lat) = members.iter().fold((0.0, 0.0), |(a, b), &m| {
                (a + lights[m].lng, b + lights[m].lat)
            });
            let nodes: Vec<i64> = members.iter().map(|&m| lights[m].id).collect();
            let pos: Vec<[f64; 2]> = members.iter().map(|&m| [lights[m].lng, lights[m].lat]).collect();
            let mut names: HashMap<&str, usize> = HashMap::new();
            for &m in &members {
                for r in &lights[m].roads {
                    for name in r.names.iter().filter(|s| !s.is_empty()) {
                        *names.entry(name).or_default() += 1;
                    }
                }
            }
            In {
                id: format!("sig-{}", nodes[0]),
                geometry: Some(json!({"type": "Point", "coordinates": [lng / n, lat / n]})),
                name: junction_name(&names),
                kind: "signalised_junction".into(),
                status: "unmanaged".into(),
                status_detail: String::new(),
                status_at: Some(seeded_at),
                properties: Some(json!({
                    "source": "openstreetmap", "osm_nodes": nodes, "lights": pos, "seeded_at": seeded,
                })),
            }
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn junction_name(names: &HashMap<&str, usize>) -> String {
    let mut list: Vec<(&str, usize)> = names.iter().map(|(n, c)| (*n, *c)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    match list.as_slice() {
        [] => String::new(),
        [(one, _)] => format!("On {one}"),
        [(a, _), (b, _), ..] => {
            let (a, b) = if b < a { (b, a) } else { (a, b) };
            format!("{a} and {b}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(id: i64, lng: f64, lat: f64, roads: &[&str]) -> Light {
        Light {
            id,
            lng,
            lat,
            roads: vec![Road {
                names: roads.iter().map(|s| s.to_string()).collect(),
            }],
        }
    }

    #[test]
    fn near_lights_are_one_junction() {
        let lights = [
            light(3, 73.0600, 33.7000, &["Jinnah Avenue", "7th Avenue"]),
            light(1, 73.0603, 33.7001, &["Jinnah Avenue"]),
            light(9, 73.1000, 33.7000, &["Murree Road"]),
        ];
        let js = junctions(&lights, OffsetDateTime::UNIX_EPOCH);
        assert_eq!(js.len(), 2);
        assert_eq!(js[0].id, "sig-1");
        assert_eq!(js[0].name, "7th Avenue and Jinnah Avenue");
        assert_eq!(
            js[0].properties.as_ref().unwrap()["osm_nodes"],
            json!([1, 3])
        );
        assert_eq!(js[1].id, "sig-9");
        assert_eq!(js[1].name, "On Murree Road");
    }
}
