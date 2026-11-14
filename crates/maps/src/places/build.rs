//! Building the place index from a Photon dump (Nominatim's JSON export: one `Place` object per
//! line, each with its names, address parts, importance and centroid; see Photon's
//! `docs/json-dump-format-0.1.0.md`). The same file Photon itself imports.
//!
//! Written into `<dir>`:
//! - `index/`: the tantivy index (what's searched, and each place as answered);
//! - `records.bin`: per place, what ranking needs (position, importance, kind, bbox);
//! - `lines.bin`: the roads' lines, for reverse lookups;
//! - `meta.json`: the country's names and what was built; written last, so its presence says
//!   the rest is complete.

use std::collections::HashMap;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

use serde_json::{Map, Value, json};
use tantivy::schema::*;
use tantivy::{Index, IndexWriter, TantivyDocument};

use super::text::{clean, indexed_tokens, prefixes, sound, tokens};
use super::{Fields, INDEX_VERSION, Kind, Meta, NAMED, Rec, schema};

/// The name keys searched. Other languages' names (French, Chinese, …) aren't: nobody here types
/// them, and they'd only add noise.
const NAME_KEYS: &[&str] = &[
    "name",
    "name:en",
    "name:ur",
    "name:pnb",
    "name:ar",
    "name:sd",
    "name:ps",
    "alt_name",
    "alt_name:en",
    "alt_name:ur",
    "old_name",
    "loc_name",
    "int_name",
    "short_name",
    "official_name",
    "addr:housename",
];

/// Address parts answered, as Photon names them, and the dump keys they come from.
const ADDRESS: &[(&str, &[&str])] = &[
    ("street", &["street"]),
    ("locality", &["locality", "neighbourhood"]),
    ("district", &["district", "suburb"]),
    ("city", &["city"]),
    ("county", &["county"]),
    ("state", &["state"]),
];

/// Languages kept for answering: the local name, English and Urdu (as Photon was imported).
const LANGS: &[&str] = &["", "en", "ur"];

/// What a dump `address` value is: a string, or a list whose first entry is the display name.
fn first(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) => Some(s),
        Value::Array(a) => a.iter().find_map(Value::as_str),
        _ => None,
    }
}

fn all(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}

/// `{"": local, "en": …, "ur": …}` from keys `base`, `base:en`, `base:ur`.
fn localised(obj: &Map<String, Value>, base: &str) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for lang in LANGS {
        let key = if lang.is_empty() {
            base.to_owned()
        } else {
            format!("{base}:{lang}")
        };
        if let Some(v) = obj
            .get(&key)
            .and_then(first)
            .map(clean)
            .filter(|s| !s.is_empty())
        {
            out.insert((*lang).to_owned(), Value::String(v));
        }
    }
    (!out.is_empty()).then_some(out)
}

pub(super) struct Built {
    pub places: usize,
}

/// Build everything into `dir` from the dump at `dump` (`.jsonl` or `.jsonl.zst`).
/// Every frame of a zstd file, one after the other (parallel compressors write several).
struct Frames<R: BufRead>(
    Option<ruzstd::decoding::StreamingDecoder<R, ruzstd::decoding::FrameDecoder>>,
);

impl<R: BufRead> Read for Frames<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let Some(d) = self.0.as_mut() else {
                return Ok(0);
            };
            let n = d.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            let mut inner = self.0.take().expect("decoder").into_inner();
            if inner.fill_buf()?.is_empty() {
                return Ok(0);
            }
            self.0 = Some(
                ruzstd::decoding::StreamingDecoder::new(inner).map_err(std::io::Error::other)?,
            );
        }
    }
}

pub(super) fn build(dump: &Path, dir: &Path) -> anyhow::Result<Built> {
    use anyhow::Context;
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("index"))?;
    let file = File::open(dump).with_context(|| format!("opening {}", dump.display()))?;
    let reader: Box<dyn Read> = if dump.extension().is_some_and(|e| e == "zst") {
        Box::new(Frames(Some(ruzstd::decoding::StreamingDecoder::new(
            BufReader::new(file),
        )?)))
    } else {
        Box::new(file)
    };
    let lines = BufReader::with_capacity(1 << 20, reader).lines();

    let (schema, f) = schema();
    let index = Index::create_in_dir(dir.join("index"), schema)?;
    // One thread and a modest budget: the build runs beside a serving floord.
    let mut writer: IndexWriter = index.writer_with_num_threads(1, 120_000_000)?;

    let mut recs: Vec<Rec> = Vec::new();
    let mut lines_out = BufWriter::new(File::create(dir.join("lines.bin"))?);
    let mut country: Map<String, Value> = Map::new();
    let mut data_date = String::new();
    let mut bad = 0u64;
    for (n, line) in lines.enumerate() {
        let line = line.with_context(|| format!("reading the dump at line {}", n + 1))?;
        if line.trim().is_empty() {
            continue;
        }
        // One damaged line costs its places, not the whole index.
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            bad += 1;
            if bad <= 3 {
                tracing::warn!(line = n + 1, "a place dump line isn't JSON; skipping it");
            }
            if bad > 1000 {
                anyhow::bail!("over 1000 of the dump's lines aren't JSON: is it a place dump?");
            }
            continue;
        };
        match v["type"].as_str() {
            Some("NominatimDumpFile") => {
                data_date = v["content"]["data_timestamp"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
            }
            Some("CountryInfo") => {
                for c in v["content"].as_array().into_iter().flatten() {
                    if c["country_code"] == "pk"
                        && let Some(names) = c["name"].as_object()
                        && let Some(l) = localised(names, "name")
                    {
                        country = l;
                    }
                }
            }
            Some("Place") => {
                for p in v["content"].as_array().into_iter().flatten() {
                    let Some(p) = p.as_object() else { continue };
                    if let Some((doc, rec, line)) = place(&f, p, recs.len() as u64) {
                        if let Some(points) = line {
                            write_line(&mut lines_out, recs.len() as u32, &points)?;
                        }
                        writer.add_document(doc)?;
                        recs.push(rec);
                    }
                }
            }
            _ => {}
        }
    }
    writer.commit()?;
    writer.wait_merging_threads()?;
    lines_out.flush()?;

    let mut out = BufWriter::new(File::create(dir.join("records.bin"))?);
    out.write_all(&(recs.len() as u64).to_le_bytes())?;
    for r in &recs {
        r.write(&mut out)?;
    }
    out.flush()?;

    let meta = Meta {
        index_version: INDEX_VERSION,
        places: recs.len(),
        country,
        data_date,
    };
    std::fs::write(dir.join("meta.json"), serde_json::to_vec(&meta)?)?;
    Ok(Built { places: recs.len() })
}

fn write_line(out: &mut impl Write, rid: u32, points: &[[f32; 2]]) -> std::io::Result<()> {
    out.write_all(&rid.to_le_bytes())?;
    out.write_all(&(points.len() as u32).to_le_bytes())?;
    for p in points {
        out.write_all(&p[0].to_le_bytes())?;
        out.write_all(&p[1].to_le_bytes())?;
    }
    Ok(())
}

/// A road's line as points, (the longest part of a multi-line).
fn line_points(geometry: &Value) -> Option<Vec<[f32; 2]>> {
    let coords = |v: &Value| -> Vec<[f32; 2]> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let c = c.as_array()?;
                Some([c.first()?.as_f64()? as f32, c.get(1)?.as_f64()? as f32])
            })
            .collect()
    };
    match geometry["type"].as_str()? {
        "LineString" => Some(coords(&geometry["coordinates"])),
        "MultiLineString" => geometry["coordinates"]
            .as_array()?
            .iter()
            .map(coords)
            .max_by_key(Vec::len),
        _ => None,
    }
    .filter(|p| p.len() >= 2)
}

/// One place's index document, ranking record and, for a road, its line.
type Indexed = (TantivyDocument, Rec, Option<Vec<[f32; 2]>>);

/// One place: its index document, its ranking record and, for a road, its line.
fn place(f: &Fields, p: &Map<String, Value>, rid: u64) -> Option<Indexed> {
    let centroid = p.get("centroid")?.as_array()?;
    let lon = centroid.first()?.as_f64()?;
    let lat = centroid.get(1)?.as_f64()?;
    let kind = Kind::parse(
        p.get("address_type")
            .and_then(Value::as_str)
            .unwrap_or("other"),
    );
    let empty = Map::new();
    let names = p.get("name").and_then(Value::as_object).unwrap_or(&empty);
    let address = p
        .get("address")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let housenumber = p.get("housenumber").and_then(Value::as_str).unwrap_or("");
    let postcode = p.get("postcode").and_then(Value::as_str).unwrap_or("");
    // A place with neither a name nor a house number can't be searched for.
    if names.is_empty() && housenumber.is_empty() {
        return None;
    }

    let mut doc = TantivyDocument::default();
    fn add(doc: &mut TantivyDocument, field: Field, words: &[String]) {
        if !words.is_empty() {
            doc.add_text(field, words.join(" "));
        }
    }

    // Names: words (with canonical forms), their prefixes, the whole name, sound keys.
    let mut name_words = Vec::new();
    let mut name_prefixes = Vec::new();
    let mut fulls = Vec::new();
    let mut sounds = Vec::new();
    let mut sound_prefixes = Vec::new();
    for key in NAME_KEYS {
        let Some(v) = names.get(*key).and_then(Value::as_str) else {
            continue;
        };
        // `alt_name` may hold several, `;`-separated.
        for one in v.split(';') {
            let words = indexed_tokens(one);
            if words.is_empty() {
                continue;
            }
            for w in &words {
                name_prefixes.extend(prefixes(w));
                let k = sound(w);
                if k.chars().count() >= 2 {
                    sounds.push(k);
                }
            }
            let whole = sound(one);
            if whole.chars().count() >= 2 {
                sound_prefixes.extend(prefixes(&whole));
                doc.add_text(f.sfull, &whole);
                sounds.push(whole);
            }
            fulls.push(tokens(one).join(" "));
            name_words.extend(words);
        }
    }
    add(&mut doc, f.name, &name_words);
    add(&mut doc, f.pre, &name_prefixes);
    add(&mut doc, f.snd, &sounds);
    add(&mut doc, f.spre, &sound_prefixes);
    for full in &fulls {
        doc.add_text(f.full, full);
    }

    // Where it is: every address part (all its languages), the house number, the postcode.
    let mut ctx = Vec::new();
    for (k, v) in address {
        let base = k.split(':').next().unwrap_or(k);
        let lang = k.split_once(':').map_or("", |(_, l)| l);
        if !["", "en", "ur"].contains(&lang) {
            continue;
        }
        if matches!(
            base,
            "street"
                | "locality"
                | "neighbourhood"
                | "district"
                | "suburb"
                | "city"
                | "county"
                | "state"
                | "other"
        ) {
            for s in all(v) {
                ctx.extend(indexed_tokens(s));
            }
        }
    }
    ctx.extend(tokens(housenumber));
    ctx.extend(tokens(postcode));
    let ctx_prefixes: Vec<String> = ctx.iter().flat_map(|w| prefixes(w)).collect();
    add(&mut doc, f.ctx, &ctx);
    add(&mut doc, f.cpre, &ctx_prefixes);

    let osm_key = p.get("osm_key").and_then(Value::as_str).unwrap_or("");
    let osm_value = p.get("osm_value").and_then(Value::as_str).unwrap_or("");
    doc.add_text(f.layer, kind.as_str());
    doc.add_text(f.tag, format!("k={osm_key}"));
    doc.add_text(f.tag, format!("v={osm_value}"));
    doc.add_text(f.tag, format!("kv={osm_key}:{osm_value}"));
    doc.add_f64(f.lat, lat);
    doc.add_f64(f.lon, lon);
    doc.add_u64(f.rid, rid);

    // What's answered, per language.
    let mut a = Map::new();
    for (out_key, sources) in ADDRESS {
        if let Some(l) = sources.iter().find_map(|s| localised(address, s)) {
            a.insert((*out_key).to_owned(), Value::Object(l));
        }
    }
    let bbox: Option<[f64; 4]> = p.get("bbox").and_then(Value::as_array).and_then(|b| {
        let v: Vec<f64> = b.iter().filter_map(Value::as_f64).collect();
        (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
    });
    let mut stored = json!({
        "c": [lon, lat],
        "t": kind.as_str(),
        "ok": osm_key,
        "ov": osm_value,
        "a": a,
    });
    if let Some(n) = localised(names, "name") {
        stored["n"] = Value::Object(n);
    }
    if !housenumber.is_empty() {
        stored["hn"] = json!(housenumber);
    }
    if !postcode.is_empty() {
        stored["pc"] = json!(postcode);
    }
    if let Some(t) = p.get("object_type").and_then(Value::as_str) {
        stored["ot"] = json!(t);
    }
    if let Some(id) = p.get("object_id").and_then(Value::as_i64) {
        stored["oi"] = json!(id);
    }
    // The dump's bbox is already in Photon's `extent` order: [minLon, maxLat, maxLon, minLat].
    if let Some(b) = bbox
        && (b[0] - b[2]).abs() + (b[1] - b[3]).abs() > 1e-7
    {
        stored["x"] = json!(b);
    }
    doc.add_text(f.doc, stored.to_string());

    // One result per name and kind in a town: a road comes as many segments. Anything else is
    // one thing only where it also shares its district, postcode and neighbourhood (a building
    // and its point), so two villages of one name stay two.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    fulls
        .first()
        .map(String::as_str)
        .unwrap_or(housenumber)
        .hash(&mut h);
    osm_value.hash(&mut h);
    address
        .get("city")
        .and_then(first)
        .unwrap_or("")
        .hash(&mut h);
    if kind == Kind::House {
        housenumber.hash(&mut h);
        address
            .get("street")
            .and_then(first)
            .unwrap_or("")
            .hash(&mut h);
    }
    if kind != Kind::Street {
        for k in ["district", "suburb", "county", "state"] {
            address.get(k).and_then(first).unwrap_or("").hash(&mut h);
        }
        postcode.hash(&mut h);
        // About 5 km cells.
        ((lat * 20.0).floor() as i64, (lon * 20.0).floor() as i64).hash(&mut h);
    }
    let bb = bbox.map_or([lon, lat, lon, lat], |b| {
        [
            b[0].min(b[2]),
            b[1].min(b[3]),
            b[0].max(b[2]),
            b[1].max(b[3]),
        ]
    });
    let rec = Rec {
        lon: lon as f32,
        lat: lat as f32,
        importance: p
            .get("importance")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0) as f32,
        // The top bit marks a named place, so "house" (Photon's type for any addressed thing)
        // ranks lower only when it's a bare address.
        kind: kind as u8 | if fulls.is_empty() { 0 } else { NAMED },
        dedupe: h.finish(),
        bbox: bb.map(|x| x as f32),
    };
    let line = (kind == Kind::Street)
        .then(|| p.get("geometry").and_then(line_points))
        .flatten();
    Some((doc, rec, line))
}

/// Read `records.bin`.
pub(super) fn read_records(path: &Path) -> std::io::Result<Vec<Rec>> {
    let mut r = BufReader::new(File::open(path)?);
    let mut n = [0u8; 8];
    r.read_exact(&mut n)?;
    let n = u64::from_le_bytes(n) as usize;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        out.push(Rec::read(&mut r)?);
    }
    Ok(out)
}

/// Read `lines.bin`.
pub(super) fn read_lines(path: &Path) -> std::io::Result<HashMap<u32, Vec<[f32; 2]>>> {
    let mut r = BufReader::new(File::open(path)?);
    let mut out = HashMap::new();
    let mut b4 = [0u8; 4];
    loop {
        match r.read_exact(&mut b4) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        let rid = u32::from_le_bytes(b4);
        r.read_exact(&mut b4)?;
        let n = u32::from_le_bytes(b4) as usize;
        let mut pts = Vec::with_capacity(n);
        for _ in 0..n {
            r.read_exact(&mut b4)?;
            let x = f32::from_le_bytes(b4);
            r.read_exact(&mut b4)?;
            pts.push([x, f32::from_le_bytes(b4)]);
        }
        out.insert(rid, pts);
    }
    Ok(out)
}
