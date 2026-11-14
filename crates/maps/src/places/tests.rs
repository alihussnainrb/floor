#![allow(clippy::too_many_arguments)]

use super::*;

fn place(
    id: u64,
    kind: &str,
    key: &str,
    value: &str,
    names: Value,
    address: Value,
    importance: f64,
    lonlat: [f64; 2],
) -> String {
    json!({"type": "Place", "content": [{
        "place_id": id.to_string(), "object_type": "N", "object_id": id,
        "osm_key": key, "osm_value": value, "address_type": kind, "importance": importance,
        "name": names, "address": address, "country_code": "pk", "centroid": lonlat,
        "bbox": [lonlat[0] - 0.001, lonlat[1] + 0.001, lonlat[0] + 0.001, lonlat[1] - 0.001],
    }]})
    .to_string()
}

fn street(id: u64, name: &str, city: &str, line: &[[f64; 2]]) -> String {
    let mid = line[line.len() / 2];
    json!({"type": "Place", "content": [{
        "place_id": id.to_string(), "object_type": "W", "object_id": id,
        "osm_key": "highway", "osm_value": "primary", "address_type": "street", "importance": 0.05,
        "name": {"name": name}, "address": {"city": city, "state": "Islamabad Capital Territory"},
        "country_code": "pk", "centroid": mid,
        "bbox": [line[0][0], line[0][1], line[line.len() - 1][0], line[line.len() - 1][1]],
        "geometry": {"type": "LineString", "coordinates": line},
    }]})
    .to_string()
}

/// A small Pakistan, built into a fresh index.
fn fixture() -> (tempdir::Dir, Places) {
    let dir = tempdir::Dir::new();
    let ict = json!({"city": "Islamabad", "state": "Islamabad Capital Territory"});
    let lines = [
        json!({"type": "NominatimDumpFile", "content": {"version": "0.1.0", "data_timestamp": "2026-11-08T00:00:00Z"}}).to_string(),
        json!({"type": "CountryInfo", "content": [{"country_code": "pk", "name": {"name": "پاکستان", "name:en": "Pakistan", "name:ur": "پاکستان"}}]}).to_string(),
        // A big city named only in Urdu, and a small place that sounds alike.
        place(1, "city", "place", "city", json!({"name": "لاہور"}), json!({"state": "Punjab"}), 0.75, [74.3436, 31.5497]),
        place(2, "locality", "place", "village", json!({"name": "Lar"}), json!({"state": "Sindh"}), 0.05, [68.0, 25.0]),
        place(3, "city", "place", "city", json!({"name": "Islamabad", "name:ur": "اسلام آباد"}), json!({"state": "Islamabad Capital Territory"}), 0.8, [73.0479, 33.6844]),
        place(4, "district", "place", "suburb", json!({"name": "G-9/4"}), ict.clone(), 0.2, [73.03, 33.69]),
        place(5, "district", "place", "suburb", json!({"name": "G-10/4"}), ict.clone(), 0.2, [73.01, 33.68]),
        place(6, "other", "amenity", "hospital", json!({"name": "Pakistan Institute for Medical Sciences"}), ict.clone(), 0.3, [73.05, 33.70]),
        place(7, "other", "amenity", "hospital", json!({"name": "Rawalpindi General Hospital"}), json!({"city": "Rawalpindi", "state": "Punjab"}), 0.2, [73.07, 33.60]),
        place(8, "city", "place", "city", json!({"name": "Rawalpindi"}), json!({"state": "Punjab"}), 0.7, [73.0551, 33.5651]),
        place(9, "other", "amenity", "school", json!({"name": "Rawalpindi Model School"}), json!({"city": "Lahore", "state": "Punjab"}), 0.01, [74.30, 31.50]),
        // One name in two cities.
        place(13, "district", "place", "suburb", json!({"name": "Saddar"}), json!({"city": "Rawalpindi", "state": "Punjab"}), 0.25, [73.05, 33.59]),
        place(14, "district", "place", "suburb", json!({"name": "Saddar"}), json!({"city": "Karachi", "state": "Sindh"}), 0.2, [67.03, 24.86]),
        // A road in two segments.
        street(10, "Jinnah Avenue", "Islamabad", &[[73.04, 33.71], [73.05, 33.715], [73.06, 33.72]]),
        street(11, "Jinnah Avenue", "Islamabad", &[[73.06, 33.72], [73.07, 33.725]]),
        // A house: wanted only with its number.
        json!({"type": "Place", "content": [{
            "place_id": "12", "object_type": "W", "object_id": 12, "osm_key": "building", "osm_value": "house",
            "address_type": "house", "importance": 0.0001, "housenumber": "72",
            "address": {"street": "Street 5", "city": "Islamabad", "suburb": "G-9/4", "state": "Islamabad Capital Territory"},
            "country_code": "pk", "centroid": [73.031, 33.691],
        }]}).to_string(),
    ];
    let dump = dir.path().join("dump.jsonl");
    std::fs::write(&dump, lines.join("\n")).unwrap();
    std::fs::write(
        dir.path().join("aliases.json"),
        json!({"aliases": {"pims": "Pakistan Institute for Medical Sciences"}}).to_string(),
    )
    .unwrap();
    let out = dir.path().join("places-index");
    build::build(&dump, &out).unwrap();
    let places = Places::open(&out, Some(&dir.path().join("aliases.json"))).unwrap();
    (dir, places)
}

fn names(v: &Value) -> Vec<String> {
    v["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            f["properties"]["name"]
                .as_str()
                .or(f["properties"]["housenumber"].as_str())
                .unwrap_or("")
                .to_owned()
        })
        .collect()
}

fn ask(places: &Places, q: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let mut pairs = vec![("q".to_owned(), q.to_owned())];
    pairs.extend(
        extra
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    );
    names(&places.search(&Params::parse(&pairs)).unwrap())
}

#[test]
fn finds_urdu_names_from_english() {
    let (_d, p) = fixture();
    assert_eq!(
        ask(&p, "lahore", &[]).first().map(String::as_str),
        Some("لاہور")
    );
    // And the Urdu name of a place named in English, in Urdu when asked.
    let r = p
        .search(&Params::parse(&[
            ("q".into(), "اسلام آباد".into()),
            ("lang".into(), "ur".into()),
        ]))
        .unwrap();
    assert_eq!(r["features"][0]["properties"]["name"], "اسلام آباد");
    assert_eq!(r["features"][0]["properties"]["country"], "پاکستان");
}

#[test]
fn sectors_typos_prefixes_aliases() {
    let (_d, p) = fixture();
    assert_eq!(
        ask(&p, "g9 4", &[]).first().map(String::as_str),
        Some("G-9/4")
    );
    assert_eq!(
        ask(&p, "G-9/4", &[]).first().map(String::as_str),
        Some("G-9/4")
    );
    // A typo in a long word, and a word still being typed.
    assert_eq!(
        ask(&p, "rawalpndi", &[]).first().map(String::as_str),
        Some("Rawalpindi")
    );
    assert_eq!(
        ask(&p, "islama", &[]).first().map(String::as_str),
        Some("Islamabad")
    );
    // An alias's full name comes first.
    assert_eq!(
        ask(&p, "pims", &[]).first().map(String::as_str),
        Some("Pakistan Institute for Medical Sciences")
    );
    // "hosp" is "hospital".
    assert!(
        ask(&p, "rawalpindi general hosp", &[]).contains(&"Rawalpindi General Hospital".to_owned())
    );
}

#[test]
fn ranking_dedupe_and_filters() {
    let (_d, p) = fixture();
    // The city before the school named after it, unless the school is near.
    let r = ask(&p, "rawalpindi", &[]);
    assert_eq!(r[0], "Rawalpindi");
    // The same name in two cities: the more important one, unless the caller is near the other.
    let saddar = |extra: &[(&str, &str)]| {
        let mut pairs = vec![("q".to_owned(), "saddar".to_owned())];
        pairs.extend(
            extra
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
        p.search(&Params::parse(&pairs)).unwrap()["features"][0]["properties"]["city"].clone()
    };
    assert_eq!(saddar(&[]), "Rawalpindi");
    assert_eq!(saddar(&[("lat", "24.86"), ("lon", "67.01")]), "Karachi");
    // A road's segments answer once.
    assert_eq!(ask(&p, "jinnah avenue", &[]), ["Jinnah Avenue"]);
    // Words from the address narrow it: road name plus town.
    assert_eq!(
        ask(&p, "jinnah ave islamabad", &[])
            .first()
            .map(String::as_str),
        Some("Jinnah Avenue")
    );
    // A house only with its number.
    assert!(
        ask(&p, "street 5", &[]).is_empty()
            || ask(&p, "72 street 5", &[]).contains(&"72".to_owned())
    );
    assert_eq!(
        ask(&p, "72 street 5 g9", &[]).first().map(String::as_str),
        Some("72")
    );
    // Filters.
    assert_eq!(ask(&p, "rawalpindi", &[("layer", "city")]), ["Rawalpindi"]);
    assert_eq!(
        ask(&p, "rawalpindi", &[("osm_tag", "amenity:school")]),
        ["Rawalpindi Model School"]
    );
    assert!(
        !ask(&p, "rawalpindi", &[("osm_tag", "!amenity")])
            .iter()
            .any(|n| n.contains("School"))
    );
    assert_eq!(
        ask(&p, "rawalpindi", &[("bbox", "74,31,75,32")]),
        ["Rawalpindi Model School"]
    );
    assert!(ask(&p, "", &[]).is_empty());
}

#[test]
fn photon_shape() {
    let (_d, p) = fixture();
    let r = p
        .search(&Params::parse(&[("q".into(), "jinnah avenue".into())]))
        .unwrap();
    assert_eq!(r["type"], "FeatureCollection");
    let f = &r["features"][0];
    assert_eq!(f["geometry"]["type"], "Point");
    let props = &f["properties"];
    for (k, v) in [
        ("osm_type", "W"),
        ("osm_key", "highway"),
        ("type", "street"),
        ("city", "Islamabad"),
        ("countrycode", "PK"),
        ("country", "Pakistan"),
    ] {
        assert_eq!(props[k], v, "{k}");
    }
    assert!(props["osm_id"].is_number());
    assert_eq!(props["extent"].as_array().unwrap().len(), 4);
}

#[test]
fn reverse_finds_the_nearest_road_by_its_line() {
    let (_d, p) = fixture();
    let rev = |lat: &str, lon: &str, extra: &[(&str, &str)]| {
        let mut pairs = vec![
            ("lat".to_owned(), lat.to_owned()),
            ("lon".to_owned(), lon.to_owned()),
        ];
        pairs.extend(
            extra
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
        let mut params = Params::parse(&pairs);
        params.limit = params.limit.min(3);
        names(&p.reverse(&params).unwrap())
    };
    // Beside the middle of a segment, far from its centroid's neighbour points.
    assert_eq!(
        rev("33.7176", "73.0551", &[("limit", "1")]),
        ["Jinnah Avenue"]
    );
    assert_eq!(rev("33.6911", "73.0311", &[("limit", "1")]), ["72"]);
    // Nothing near: the area around (a 1 km radius in the open finds the city's bbox only if inside).
    assert!(rev("30.0", "70.0", &[]).is_empty());
    assert_eq!(
        rev("33.6844", "73.0479", &[("layer", "city"), ("radius", "50")]),
        ["Islamabad"]
    );
}

#[test]
fn rebuilt_when_the_version_changes() {
    let (d, _p) = fixture();
    let out = d.path().join("places-index");
    assert!(is_built(d.path()));
    let mut meta: Meta =
        serde_json::from_slice(&std::fs::read(out.join("meta.json")).unwrap()).unwrap();
    meta.index_version = 0;
    std::fs::write(out.join("meta.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
    assert!(!is_built(d.path()));
}

/// A town that is only a point in the dump (most are) is still found by reverse lookup, and a
/// damaged line costs only itself.
#[test]
fn point_towns_and_damaged_lines() {
    let dir = tempdir::Dir::new();
    let town = json!({"type": "Place", "content": [{
        "place_id": "1", "object_type": "N", "object_id": 1, "osm_key": "place", "osm_value": "town",
        "address_type": "city", "importance": 0.4, "name": {"name": "Murree"},
        "address": {"state": "Punjab"}, "country_code": "pk", "centroid": [73.39, 33.907],
    }]})
    .to_string();
    let dump = dir.path().join("dump.jsonl");
    std::fs::write(&dump, ["{not json", &town].join("\n")).unwrap();
    let out = dir.path().join("places-index");
    assert_eq!(build::build(&dump, &out).unwrap().places, 1);
    let p = Places::open(&out, None).unwrap();
    let pairs = [("lat", "33.9075"), ("lon", "73.3905")].map(|(k, v)| (k.to_owned(), v.to_owned()));
    assert_eq!(
        names(&p.reverse(&Params::parse(&pairs)).unwrap()),
        ["Murree"]
    );
}

/// Two villages of one name in different districts are both answered; a named shop (which
/// Photon types "house") isn't ranked down like a bare address.
#[test]
fn same_named_villages_and_named_houses() {
    let dir = tempdir::Dir::new();
    let village = |id: u64, district: &str, lonlat: [f64; 2]| {
        place(
            id,
            "locality",
            "place",
            "village",
            json!({"name": "Chak 12"}),
            json!({"district": district, "state": "Punjab"}),
            0.1,
            lonlat,
        )
    };
    let shop = json!({"type": "Place", "content": [{
        "place_id": "5", "object_type": "N", "object_id": 5, "osm_key": "shop", "osm_value": "bakery",
        "address_type": "house", "importance": 0.01, "name": {"name": "Chak Bakers"},
        "address": {"city": "Faisalabad", "state": "Punjab"}, "country_code": "pk", "centroid": [73.08, 31.42],
    }]})
    .to_string();
    let dump = dir.path().join("dump.jsonl");
    std::fs::write(
        &dump,
        [
            village(1, "Okara", [73.45, 30.81]),
            village(2, "Sahiwal", [73.1, 30.66]),
            shop,
        ]
        .join("\n"),
    )
    .unwrap();
    let out = dir.path().join("places-index");
    build::build(&dump, &out).unwrap();
    let p = Places::open(&out, None).unwrap();
    assert_eq!(ask(&p, "chak 12", &[])[..2], ["Chak 12", "Chak 12"]);
    let recs: Vec<u8> = p.recs.iter().map(|r| r.kind).collect();
    assert!(recs.iter().all(|k| k & NAMED != 0));
}

/// `osm_tag` as Photon reads it, `key:!value` included, in search and reverse.
#[test]
fn osm_tag_forms() {
    let (_d, p) = fixture();
    let tags = |q: &str, tag: &str| ask(&p, q, &[("osm_tag", tag)]);
    assert_eq!(
        tags("rawalpindi", "amenity:hospital"),
        ["Rawalpindi General Hospital"]
    );
    // amenity, but not a hospital: the school is left.
    assert_eq!(
        tags("rawalpindi", "amenity:!hospital"),
        ["Rawalpindi Model School"]
    );
    assert!(!tags("rawalpindi", ":!hospital").contains(&"Rawalpindi General Hospital".to_owned()));
    assert!(
        !tags("rawalpindi", "!amenity")
            .iter()
            .any(|n| n.contains("School"))
    );
    let pairs = [
        ("lat", "33.60"),
        ("lon", "73.07"),
        ("radius", "20"),
        ("limit", "3"),
        ("osm_tag", "amenity:hospital"),
    ]
    .map(|(k, v)| (k.to_owned(), v.to_owned()));
    let near = names(&p.reverse(&Params::parse(&pairs)).unwrap());
    assert!(!near.is_empty());
    assert!(
        near.iter()
            .all(|n| n.contains("Hospital") || n.contains("Medical")),
        "{near:?}"
    );
}

#[test]
fn urdu_aspirates_sound_like_latin() {
    use super::text::sound;
    assert_eq!(sound("کھاریاں"), sound("Kharian"));
    assert_eq!(sound("گھوٹکی"), sound("Ghotki"));
    assert_eq!(sound("پھول نگر"), sound("Phool Nagar"));
    assert_eq!(sound("خانیوال"), sound("Khanewal"));
}

/// A dump compressed in several zstd frames is read whole; an empty alias is ignored.
#[test]
fn multi_frame_dumps_and_empty_aliases() {
    use ruzstd::encoding::{CompressionLevel, compress_to_vec};
    let dir = tempdir::Dir::new();
    let one = |id: u64, name: &str| {
        place(
            id,
            "city",
            "place",
            "town",
            json!({"name": name}),
            json!({"state": "Punjab"}),
            0.3,
            [73.0 + id as f64, 31.0],
        )
    };
    let mut bytes = compress_to_vec(
        (one(1, "Okara") + "\n").as_bytes(),
        CompressionLevel::Fastest,
    );
    bytes.extend(compress_to_vec(
        one(2, "Sahiwal").as_bytes(),
        CompressionLevel::Fastest,
    ));
    let dump = dir.path().join("dump.jsonl.zst");
    std::fs::write(&dump, bytes).unwrap();
    let out = dir.path().join("places-index");
    assert_eq!(build::build(&dump, &out).unwrap().places, 2);
    std::fs::write(
        dir.path().join("aliases.json"),
        json!({"aliases": {"x": "", "ok": "Okara"}}).to_string(),
    )
    .unwrap();
    let p = Places::open(&out, Some(&dir.path().join("aliases.json"))).unwrap();
    assert_eq!(p.aliases.len(), 1);
    assert_eq!(ask(&p, "sahiwal", &[]), ["Sahiwal"]);
}

/// An index that no longer opens is built again, not left answering "unavailable".
#[tokio::test]
async fn a_broken_index_is_rebuilt() {
    let (d, _p) = fixture();
    let version = d.path();
    std::fs::rename(version.join("dump.jsonl"), version.join("places.jsonl")).unwrap();
    // Break it: its meta says built, its files are gone.
    for e in std::fs::read_dir(index_dir(version).join("index")).unwrap() {
        let _ = std::fs::remove_file(e.unwrap().path());
    }
    let m = std::sync::Arc::new(Manager::default());
    assert!(matches!(m.get(version).await, Ready::Building));
    for _ in 0..100 {
        if let Ready::Yes(p) = m.get(version).await {
            assert!(p.places() > 10);
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("not rebuilt");
}

/// A directory removed when dropped.
mod tempdir {
    pub struct Dir(std::path::PathBuf);
    impl Dir {
        pub fn new() -> Self {
            let p = std::env::temp_dir().join(format!("floor-places-{}", uuid::Uuid::now_v7()));
            std::fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The whole country, from a real dump: `FLOOR_PLACES_DUMP=<file> cargo test --release -p
/// floor-maps --lib places::tests::real_dump -- --ignored --nocapture`.
#[test]
#[ignore = "needs a real Photon dump"]
fn real_dump() {
    let Ok(dump) = std::env::var("FLOOR_PLACES_DUMP") else {
        return;
    };
    let dir = tempdir::Dir::new();
    let out = dir.path().join("places-index");
    let t = std::time::Instant::now();
    let built = build::build(std::path::Path::new(&dump), &out).unwrap();
    println!(
        "built {} places in {:.1} s",
        built.places,
        t.elapsed().as_secs_f64()
    );
    let size: u64 = walk(&out);
    println!("on disk: {:.0} MB", size as f64 / 1e6);
    let aliases = std::env::var("FLOOR_PLACES_ALIASES").ok();
    let p = Places::open(&out, aliases.as_deref().map(std::path::Path::new)).unwrap();
    let queries: &[(&str, &[(&str, &str)])] = &[
        ("lahore", &[]),
        ("lahore", &[("lang", "en")]),
        ("isla", &[("lang", "en")]),
        ("karachi", &[]),
        ("islamabad", &[]),
        ("isla", &[]),
        ("rawalpndi", &[]),
        ("g-9/4", &[]),
        ("g9 markaz", &[]),
        ("f7 markaz", &[]),
        ("dha phase 5 lahore", &[]),
        ("jinnah avenue", &[]),
        ("pims", &[]),
        ("shaukat khanum", &[]),
        ("faisal masjid", &[]),
        ("liberty market", &[]),
        ("mall road", &[("lat", "31.55"), ("lon", "74.34")]),
        ("مینار پاکستان", &[]),
        ("quaid e azam international airport", &[]),
        ("blue area", &[]),
        ("saddar", &[("lat", "24.86"), ("lon", "67.01")]),
        ("peshawar", &[]),
    ];
    for (q, extra) in queries {
        let mut pairs = vec![
            ("q".to_owned(), (*q).to_owned()),
            ("limit".to_owned(), "3".to_owned()),
        ];
        pairs.extend(
            extra
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
        let t = std::time::Instant::now();
        let r = p.search(&Params::parse(&pairs)).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let top: Vec<String> = r["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let pr = &f["properties"];
                format!(
                    "{} [{}{}]",
                    pr["name"]
                        .as_str()
                        .or(pr["housenumber"].as_str())
                        .unwrap_or("?"),
                    pr["osm_value"].as_str().unwrap_or(""),
                    pr["city"]
                        .as_str()
                        .map(|c| format!(", {c}"))
                        .unwrap_or_default()
                )
            })
            .collect();
        println!("{ms:6.1} ms  {q:<36} {}", top.join(" | "));
    }
    let t = std::time::Instant::now();
    let r = p
        .reverse(&Params::parse(&[
            ("lat".into(), "33.7077".into()),
            ("lon".into(), "73.0498".into()),
        ]))
        .unwrap();
    println!(
        "{:6.1} ms  reverse 33.7077,73.0498             {}",
        t.elapsed().as_secs_f64() * 1000.0,
        r["features"][0]["properties"]
    );
}

fn walk(p: &std::path::Path) -> u64 {
    std::fs::read_dir(p)
        .map(|rd| {
            rd.flatten()
                .map(|e| {
                    let m = e.metadata().unwrap();
                    if m.is_dir() { walk(&e.path()) } else { m.len() }
                })
                .sum()
        })
        .unwrap_or(0)
}
