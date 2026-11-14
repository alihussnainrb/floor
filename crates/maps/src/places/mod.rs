//! Place search inside floord, in place of Photon: the same API (`/v1/photon/api` and
//! `/v1/photon/reverse`, Photon's parameters and GeoJSON), from an index built from the same
//! data (GraphHopper's Photon dump of Pakistan), on tantivy.
//!
//! How a query is matched (see [`text`] for how words are read):
//! - every word must match a name, the place's address, or (typed last) the start of either;
//! - typos are forgiven by edit distance (one in a medium word, two in a long one);
//! - a word also matches by its sound key, so English spellings find names written only in Urdu;
//! - a whole-name or phrase match ranks highest; a query starting with an alias
//!   (`aliases.json`: `pims`, `cmh`, …) also searches for the full name and puts it first;
//! - if nothing matches every word, one may be missing.
//!
//! Ranking multiplies text relevance (BM25) by prominence. Prominence is the place's importance
//! and, when the caller says where it is (`lat`/`lon`), nearness: `location_bias_scale` weighs
//! the two (Photon's meaning: 0 is nearness only, 1 counts importance as much) and `zoom` sets
//! how far "near" reaches. A road's many segments come back once.
//!
//! The index is about 0.2 GB on disk for Pakistan and needs a few MB of memory (the ranking
//! table); Photon needed 1 GB of Java heap.

mod build;
pub mod text;

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tantivy::collector::TopDocs;
use tantivy::query::{
    BooleanQuery, ConstScoreQuery, DisjunctionMaxQuery, FuzzyTermQuery, Occur, PhraseQuery, Query,
    RangeQuery, TermQuery,
};
use tantivy::schema::Value as _;
use tantivy::schema::*;
use tantivy::{DocAddress, DocId, Index, IndexReader, ReloadPolicy, Score, SegmentReader};

use text::{canonical, sound, tokens, typo_distance};

/// Bumped when the index's layout or contents change: older ones are rebuilt.
pub(crate) const INDEX_VERSION: u32 = 4;

/// In [`Rec::kind`]: the place has a name (the rest is its [`Kind`]).
pub(crate) const NAMED: u8 = 0x80;

// --- the index's parts --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Kind {
    House = 0,
    Street = 1,
    Locality = 2,
    District = 3,
    City = 4,
    County = 5,
    State = 6,
    Country = 7,
    Other = 8,
}

impl Kind {
    pub(crate) fn parse(s: &str) -> Kind {
        match s {
            "house" => Kind::House,
            "street" => Kind::Street,
            "locality" => Kind::Locality,
            "district" => Kind::District,
            "city" => Kind::City,
            "county" => Kind::County,
            "state" => Kind::State,
            "country" => Kind::Country,
            _ => Kind::Other,
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::House => "house",
            Kind::Street => "street",
            Kind::Locality => "locality",
            Kind::District => "district",
            Kind::City => "city",
            Kind::County => "county",
            Kind::State => "state",
            Kind::Country => "country",
            Kind::Other => "other",
        }
    }

    fn from_u8(n: u8) -> Kind {
        match n {
            0 => Kind::House,
            1 => Kind::Street,
            2 => Kind::Locality,
            3 => Kind::District,
            4 => Kind::City,
            5 => Kind::County,
            6 => Kind::State,
            7 => Kind::Country,
            _ => Kind::Other,
        }
    }

    /// An area (a town, a district) rather than a point or a road.
    fn is_area(self) -> bool {
        matches!(
            self,
            Kind::Locality
                | Kind::District
                | Kind::City
                | Kind::County
                | Kind::State
                | Kind::Country
        )
    }
}

/// What ranking needs about one place, kept in memory (24 bytes a place).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rec {
    pub lon: f32,
    pub lat: f32,
    pub importance: f32,
    pub kind: u8,
    /// Equal for the pieces of one thing (a road's segments): only the best is answered.
    pub dedupe: u64,
    /// minLon, minLat, maxLon, maxLat.
    pub bbox: [f32; 4],
}

impl Rec {
    fn write(&self, w: &mut impl Write) -> std::io::Result<()> {
        for x in [self.lon, self.lat, self.importance] {
            w.write_all(&x.to_le_bytes())?;
        }
        w.write_all(&[self.kind])?;
        w.write_all(&self.dedupe.to_le_bytes())?;
        for x in self.bbox {
            w.write_all(&x.to_le_bytes())?;
        }
        Ok(())
    }

    fn read(r: &mut impl Read) -> std::io::Result<Rec> {
        let mut f = [0u8; 4];
        let mut next = |r: &mut dyn Read| -> std::io::Result<f32> {
            r.read_exact(&mut f)?;
            Ok(f32::from_le_bytes(f))
        };
        let (lon, lat, importance) = (next(r)?, next(r)?, next(r)?);
        let mut k = [0u8; 1];
        r.read_exact(&mut k)?;
        let mut d = [0u8; 8];
        r.read_exact(&mut d)?;
        let bbox = [next(r)?, next(r)?, next(r)?, next(r)?];
        Ok(Rec {
            lon,
            lat,
            importance,
            kind: k[0],
            dedupe: u64::from_le_bytes(d),
            bbox,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Meta {
    pub index_version: u32,
    pub places: usize,
    /// The country's name: `{"": local, "en": …, "ur": …}`.
    pub country: Map<String, Value>,
    pub data_date: String,
}

#[derive(Clone, Copy)]
pub(crate) struct Fields {
    /// Name words (and their canonical forms), with positions for phrases.
    name: Field,
    /// Leading parts of name words, for the word being typed.
    pre: Field,
    /// Each whole name, words joined by one space.
    full: Field,
    /// Sound keys: of each name word and of each whole name.
    snd: Field,
    /// Leading parts of whole-name sound keys.
    spre: Field,
    /// Each whole name's sound key, as one term: a whole name typed in the other script.
    sfull: Field,
    /// Address words (street, area, town, district, province), house number, postcode.
    ctx: Field,
    cpre: Field,
    layer: Field,
    /// `k=<osm_key>`, `v=<osm_value>`, `kv=<key>:<value>`.
    tag: Field,
    lat: Field,
    lon: Field,
    /// The place's row in the ranking table.
    rid: Field,
    /// The place as answered (JSON).
    doc: Field,
}

pub(crate) fn schema() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let words = |positions: bool| {
        TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer("whitespace")
                .set_index_option(if positions {
                    IndexRecordOption::WithFreqsAndPositions
                } else {
                    IndexRecordOption::Basic
                }),
        )
    };
    let f = Fields {
        name: b.add_text_field("name", words(true)),
        pre: b.add_text_field("pre", words(false)),
        full: b.add_text_field("full", STRING),
        snd: b.add_text_field("snd", words(false)),
        spre: b.add_text_field("spre", words(false)),
        sfull: b.add_text_field("sfull", STRING),
        ctx: b.add_text_field(
            "ctx",
            TextOptions::default().set_indexing_options(
                TextFieldIndexing::default()
                    .set_tokenizer("whitespace")
                    .set_index_option(IndexRecordOption::WithFreqs),
            ),
        ),
        cpre: b.add_text_field("cpre", words(false)),
        layer: b.add_text_field("layer", STRING),
        tag: b.add_text_field("tag", STRING),
        lat: b.add_f64_field("lat", INDEXED | FAST),
        lon: b.add_f64_field("lon", INDEXED | FAST),
        rid: b.add_u64_field("rid", INDEXED | FAST),
        doc: b.add_text_field("doc", STORED),
    };
    (b.build(), f)
}

// --- one loaded index --------------------------------------------------------------------------

pub struct Places {
    reader: IndexReader,
    f: Fields,
    recs: Arc<Vec<Rec>>,
    lines: HashMap<u32, Vec<[f32; 2]>>,
    meta: Meta,
    /// Normalised alias → the full name it stands for.
    aliases: Vec<(String, String)>,
}

/// What a search asks (Photon's parameters).
#[derive(Debug, Clone)]
pub struct Params {
    pub q: String,
    pub focus: Option<(f64, f64)>,
    pub lang: String,
    pub limit: usize,
    /// minLon, minLat, maxLon, maxLat.
    pub bbox: Option<[f64; 4]>,
    pub layers: Vec<String>,
    pub osm_tags: Vec<String>,
    pub location_bias_scale: f64,
    pub zoom: f64,
    /// Reverse only: how far to look, in km.
    pub radius_km: f64,
}

impl Params {
    /// From the query string; `limit` already clamped by the caller.
    pub fn parse(q: &[(String, String)]) -> Params {
        let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let num = |k: &str| {
            get(k)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|n| n.is_finite())
        };
        let focus = match (num("lat"), num("lon")) {
            (Some(lat), Some(lon))
                if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
            {
                Some((lat, lon))
            }
            _ => None,
        };
        let bbox = get("bbox").and_then(|b| {
            let v: Vec<f64> = b.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            (v.len() == 4 && v[0] < v[2] && v[1] < v[3]).then(|| [v[0], v[1], v[2], v[3]])
        });
        Params {
            q: get("q").unwrap_or("").chars().take(200).collect(),
            focus,
            lang: get("lang").unwrap_or("").to_ascii_lowercase(),
            limit: get("limit")
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|n| (1..=50).contains(n))
                .unwrap_or(10),
            bbox,
            layers: q
                .iter()
                .filter(|(k, _)| k == "layer")
                .flat_map(|(_, v)| v.split(','))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect(),
            osm_tags: q
                .iter()
                .filter(|(k, _)| k == "osm_tag")
                .map(|(_, v)| v.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect(),
            location_bias_scale: num("location_bias_scale").map_or(0.4, |v| v.clamp(0.0, 1.0)),
            zoom: num("zoom").map_or(12.0, |v| v.clamp(1.0, 22.0)),
            // Photon allows up to 5,000 km; anything past a city's size is a scan for nothing.
            radius_km: num("radius").map_or(1.0, |v| v.clamp(0.0, 100.0)),
        }
    }
}

fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * 6371.0 * a.sqrt().asin()
}

/// Distance from a point to a line, in km (flat-earth within a road's extent).
fn line_km(lat: f64, lon: f64, pts: &[[f32; 2]]) -> f64 {
    let kx = 111.32 * lat.to_radians().cos();
    let ky = 110.57;
    let (px, py) = (lon * kx, lat * ky);
    let mut best = f64::MAX;
    for w in pts.windows(2) {
        let (ax, ay) = (f64::from(w[0][0]) * kx, f64::from(w[0][1]) * ky);
        let (bx, by) = (f64::from(w[1][0]) * kx, f64::from(w[1][1]) * ky);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (cx, cy) = (ax + t * dx, ay + t * dy);
        best = best.min(((px - cx).powi(2) + (py - cy).powi(2)).sqrt());
    }
    best
}

/// What an `osm_tag` filter asks, as Photon reads it.
enum TagFilter {
    /// Any of these (several filters are alternatives).
    Include(Box<dyn Query>),
    /// None of these.
    Exclude(Term),
}

/// An `osm_tag` filter: `key:value`, `key`, `:value`, `!` before any of them for "not", and
/// `key:!value` (that key, but not that value).
fn tag_filter(f: &Fields, filter: &str) -> Option<TagFilter> {
    let term = |t: String| Term::from_field_text(f.tag, &t);
    let tq = |t: Term| -> Box<dyn Query> { Box::new(TermQuery::new(t, IndexRecordOption::Basic)) };
    if let Some(rest) = filter.strip_prefix('!') {
        let t = match rest.split_once(':') {
            Some(("", v)) if !v.is_empty() => format!("v={v}"),
            Some((k, "")) if !k.is_empty() => format!("k={k}"),
            Some((k, v)) if !k.is_empty() => format!("kv={k}:{v}"),
            None if !rest.is_empty() => format!("k={rest}"),
            _ => return None,
        };
        return Some(TagFilter::Exclude(term(t)));
    }
    Some(match filter.split_once(':') {
        Some(("", v)) if v.starts_with('!') && v.len() > 1 => {
            TagFilter::Exclude(term(format!("v={}", &v[1..])))
        }
        Some((k, v)) if !k.is_empty() && v.starts_with('!') && v.len() > 1 => {
            TagFilter::Include(Box::new(BooleanQuery::new(vec![
                (Occur::Must, tq(term(format!("k={k}")))),
                (Occur::MustNot, tq(term(format!("kv={k}:{}", &v[1..])))),
            ])))
        }
        Some(("", v)) if !v.is_empty() => TagFilter::Include(tq(term(format!("v={v}")))),
        Some((k, "")) if !k.is_empty() => TagFilter::Include(tq(term(format!("k={k}")))),
        Some((k, v)) if !k.is_empty() => TagFilter::Include(tq(term(format!("kv={k}:{v}")))),
        None if !filter.is_empty() => TagFilter::Include(tq(term(format!("k={filter}")))),
        _ => return None,
    })
}

/// A match of a given kind scores the same for every place (unlike BM25, which favours places
/// with fewer names: the big ones carry names in many languages): importance then decides.
fn konst(q: Box<dyn Query>, score: f32) -> Box<dyn Query> {
    Box::new(ConstScoreQuery::new(q, score))
}

fn term_q(field: Field, s: &str, score: f32) -> Box<dyn Query> {
    konst(
        Box::new(TermQuery::new(
            Term::from_field_text(field, s),
            IndexRecordOption::Basic,
        )),
        score,
    )
}

fn term(field: Field, s: &str, _opt: IndexRecordOption, score: f32) -> (Occur, Box<dyn Query>) {
    (Occur::Should, term_q(field, s, score))
}

/// How much each kind of match counts, for one word of the query.
mod weight {
    pub const NAME: f32 = 1.0;
    pub const PREFIX: f32 = 0.7;
    pub const TYPO: f32 = 0.6;
    pub const TYPO_PREFIX: f32 = 0.5;
    pub const SOUND: f32 = 0.45;
    pub const SOUND_PREFIX: f32 = 0.35;
    pub const ADDRESS: f32 = 0.3;
    pub const ADDRESS_PREFIX: f32 = 0.25;
    /// For the whole query.
    pub const FULL: f32 = 3.0;
    pub const SOUND_FULL: f32 = 2.5;
    pub const PHRASE: f32 = 1.5;
}

impl Places {
    fn open(dir: &Path, aliases_json: Option<&Path>) -> anyhow::Result<Places> {
        let meta: Meta = serde_json::from_slice(&std::fs::read(dir.join("meta.json"))?)?;
        if meta.index_version != INDEX_VERSION {
            anyhow::bail!(
                "index version {} is older than {INDEX_VERSION}",
                meta.index_version
            );
        }
        let index = Index::open_in_dir(dir.join("index"))?;
        let (_, f) = schema();
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        let recs = build::read_records(&dir.join("records.bin"))?;
        let lines = build::read_lines(&dir.join("lines.bin"))?;
        let aliases = aliases_json
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["aliases"].as_object().cloned())
            .map(|m| {
                let mut a: Vec<(String, String)> = m
                    .into_iter()
                    .filter_map(|(k, v)| Some((tokens(&k).join(" "), v.as_str()?.to_owned())))
                    // An empty name would match every place.
                    .filter(|(k, v)| !k.is_empty() && !tokens(v).is_empty())
                    .collect();
                // Longest first, so "civil hospital karachi" wins over a shorter alias.
                a.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
                a
            })
            .unwrap_or_default();
        Ok(Places {
            reader,
            f,
            recs: Arc::new(recs),
            lines,
            meta,
            aliases,
        })
    }

    pub fn places(&self) -> usize {
        self.meta.places
    }

    /// The clauses every word of `words` must satisfy, and the whole-query boosts.
    fn text_query(
        &self,
        words: &[String],
        typing: bool,
        loose: bool,
    ) -> Vec<(Occur, Box<dyn Query>)> {
        use weight::*;
        // A long query costs more without finding better: its first words decide, and only so
        // many get typo-tolerant terms (each one walks the dictionary).
        const MAX_WORDS: usize = 10;
        const MAX_FUZZY: usize = 5;
        let words = &words[..words.len().min(MAX_WORDS)];
        let f = &self.f;
        let mut per_word: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let mut fuzzy = 0;
        for (i, w) in words.iter().enumerate() {
            let last = typing && i + 1 == words.len();
            let mut alts: Vec<Box<dyn Query>> =
                vec![term_q(f.name, w, NAME), term_q(f.ctx, w, ADDRESS)];
            if let Some(c) = canonical(w).filter(|c| c != w) {
                alts.push(term_q(f.name, c, NAME));
                alts.push(term_q(f.ctx, c, ADDRESS));
            }
            let d = typo_distance(w);
            if d > 0 && fuzzy < MAX_FUZZY {
                fuzzy += 1;
                alts.push(konst(
                    Box::new(FuzzyTermQuery::new(
                        Term::from_field_text(f.name, w),
                        d,
                        true,
                    )),
                    TYPO,
                ));
            }
            if last && w.chars().count() >= text::MIN_PREFIX {
                alts.push(term_q(f.pre, w, PREFIX));
                alts.push(term_q(f.cpre, w, ADDRESS_PREFIX));
                if w.chars().count() >= 4 && fuzzy < MAX_FUZZY {
                    fuzzy += 1;
                    alts.push(konst(
                        Box::new(FuzzyTermQuery::new_prefix(
                            Term::from_field_text(f.name, w),
                            1,
                            true,
                        )),
                        TYPO_PREFIX,
                    ));
                }
            }
            let key = sound(w);
            let key_len = key.chars().count();
            // A two-consonant key is too common to trust from a short (likely unfinished) word.
            if key_len >= 3 || (key_len == 2 && w.chars().count() >= 5) {
                alts.push(term_q(f.snd, &key, SOUND));
                // Two consonants start too many names to match as a prefix.
                if last && key_len >= 3 {
                    alts.push(term_q(f.spre, &key, SOUND_PREFIX));
                }
            }
            // A word counts by its best match.
            per_word.push((Occur::Should, Box::new(DisjunctionMaxQuery::new(alts))));
        }
        let n = per_word.len();
        let mut out: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        if loose && n > 1 {
            // All but one word must match.
            out.push((
                Occur::Must,
                Box::new(BooleanQuery::with_minimum_required_clauses(per_word, n - 1)),
            ));
        } else {
            out.extend(per_word.into_iter().map(|(_, q)| (Occur::Must, q)));
        }
        // The whole name, in either script, or the words in order: the best matches rise.
        let whole = words.join(" ");
        out.push(term(f.full, &whole, IndexRecordOption::Basic, FULL));
        let key = sound(&whole);
        match key.chars().count() {
            0 | 1 => {}
            // A two-consonant key (`lr`) is shared by many names: it counts for less.
            2 if whole.chars().count() >= 5 => {
                out.push(term(
                    f.sfull,
                    &key,
                    IndexRecordOption::Basic,
                    SOUND_FULL * 0.6,
                ));
            }
            2 => {}
            _ => out.push(term(f.sfull, &key, IndexRecordOption::Basic, SOUND_FULL)),
        }
        if n > 1 {
            // The words in order, as typed or in their canonical forms ("st" for "street").
            let phrase = |ws: &[&str]| -> Box<dyn Query> {
                Box::new(PhraseQuery::new(
                    ws.iter()
                        .map(|w| Term::from_field_text(f.name, w))
                        .collect(),
                ))
            };
            let typed: Vec<&str> = words.iter().map(String::as_str).collect();
            let canon: Vec<&str> = words
                .iter()
                .map(|w| canonical(w).unwrap_or(w.as_str()))
                .collect();
            let q: Box<dyn Query> = if canon != typed {
                Box::new(DisjunctionMaxQuery::new(vec![
                    phrase(&typed),
                    phrase(&canon),
                ]))
            } else {
                phrase(&typed)
            };
            out.push((Occur::Should, konst(q, PHRASE)));
        }
        out
    }

    /// The filters: bbox, layers, osm tags.
    fn filters(&self, p: &Params) -> Vec<(Occur, Box<dyn Query>)> {
        let f = &self.f;
        let mut out: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        if let Some([w, s, e, n]) = p.bbox {
            out.push((
                Occur::Must,
                Box::new(RangeQuery::new(
                    Bound::Included(Term::from_field_f64(f.lon, w)),
                    Bound::Included(Term::from_field_f64(f.lon, e)),
                )),
            ));
            out.push((
                Occur::Must,
                Box::new(RangeQuery::new(
                    Bound::Included(Term::from_field_f64(f.lat, s)),
                    Bound::Included(Term::from_field_f64(f.lat, n)),
                )),
            ));
        }
        if !p.layers.is_empty() {
            let layers: Vec<(Occur, Box<dyn Query>)> = p
                .layers
                .iter()
                .map(|l| {
                    term(
                        f.layer,
                        Kind::parse(l).as_str(),
                        IndexRecordOption::Basic,
                        1.0,
                    )
                })
                .collect();
            out.push((Occur::Must, Box::new(BooleanQuery::new(layers))));
        }
        let mut include: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        for t in &p.osm_tags {
            match tag_filter(f, t) {
                Some(TagFilter::Include(q)) => include.push((Occur::Should, q)),
                Some(TagFilter::Exclude(t)) => out.push((
                    Occur::MustNot,
                    Box::new(TermQuery::new(t, IndexRecordOption::Basic)),
                )),
                None => {}
            }
        }
        if !include.is_empty() {
            out.push((Occur::Must, Box::new(BooleanQuery::new(include))));
        }
        out
    }

    /// Run one query; candidates ranked by text × prominence.
    fn run(
        &self,
        clauses: Vec<(Occur, Box<dyn Query>)>,
        p: &Params,
        numbered: bool,
        want: usize,
    ) -> anyhow::Result<Vec<(f32, DocAddress, usize)>> {
        let query = BooleanQuery::new(clauses);
        let recs = self.recs.clone();
        let (focus, lbs) = (p.focus, p.location_bias_scale);
        // How far "near" reaches: half the pull at this distance (zoom 12 ≈ 6 km).
        let reach_km = 2f64.powf(18.0 - p.zoom) * 0.1;
        let collector = TopDocs::with_limit(want).tweak_score(move |seg: &SegmentReader| {
            let rid = seg
                .fast_fields()
                .u64("rid")
                .map(|c| c.first_or_default_col(0))
                .ok();
            let recs = recs.clone();
            move |doc: DocId, score: Score| -> (f32, u64) {
                let Some(rid) = rid.as_ref().map(|c| c.get_val(doc)) else {
                    return (score, u64::MAX);
                };
                let Some(r) = recs.get(rid as usize) else {
                    return (score, rid);
                };
                let importance = f64::from(r.importance);
                let prominence = match focus {
                    Some((lat, lon)) => {
                        let d = haversine_km(lat, lon, f64::from(r.lat), f64::from(r.lon));
                        let near = (-std::f64::consts::LN_2 * d / reach_km).exp();
                        lbs * importance + (1.0 - lbs) * near
                    }
                    None => importance,
                };
                // A house is what's wanted only when a number was typed.
                let kind = Kind::from_u8(r.kind & !NAMED);
                let kind_factor = if kind == Kind::House && r.kind & NAMED == 0 && !numbered {
                    0.6
                } else {
                    1.0
                };
                (
                    (f64::from(score) * (1.0 + 3.0 * prominence) * kind_factor) as f32,
                    rid,
                )
            }
        });
        let searcher = self.reader.searcher();
        let hits = searcher.search(&query, &collector)?;
        Ok(hits
            .into_iter()
            .map(|((score, rid), addr)| (score, addr, rid as usize))
            .collect())
    }

    /// Forward search: Photon's `/api`.
    pub fn search(&self, p: &Params) -> anyhow::Result<Value> {
        let typing = !p.q.ends_with(' ');
        let words = tokens(&p.q);
        if words.is_empty() {
            return Ok(collection(vec![]));
        }
        let numbered = words.iter().any(|w| w.chars().all(|c| c.is_ascii_digit()));
        let want = (p.limit * 8).max(60);
        let filters = self.filters(p);
        let mut ranked: Vec<(f32, DocAddress, usize)> = Vec::new();
        let push = |hits: Vec<(f32, DocAddress, usize)>, ranked: &mut Vec<_>, bonus: f32| {
            for (s, a, r) in hits {
                ranked.push((s * bonus, a, r));
            }
        };
        // An alias at the start: its full name, first.
        let joined = words.join(" ");
        if let Some((alias, full)) = self
            .aliases
            .iter()
            .find(|(a, _)| joined == *a || joined.starts_with(&format!("{a} ")))
        {
            let mut expanded = tokens(full);
            expanded.extend(tokens(&joined[alias.len()..]));
            let mut clauses =
                self.text_query(&expanded, typing && joined.len() > alias.len(), false);
            clauses.extend(self.filters(p));
            push(self.run(clauses, p, numbered, want)?, &mut ranked, 1000.0);
        }
        let mut clauses = self.text_query(&words, typing, false);
        clauses.extend(filters);
        push(self.run(clauses, p, numbered, want)?, &mut ranked, 1.0);
        if ranked.len() < p.limit && words.len() > 1 {
            let mut clauses = self.text_query(&words, typing, true);
            clauses.extend(self.filters(p));
            push(self.run(clauses, p, numbered, want)?, &mut ranked, 0.5);
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen_docs = HashSet::new();
        let mut seen_things = HashSet::new();
        let mut out = Vec::new();
        for (_, addr, rid) in ranked {
            if out.len() >= p.limit {
                break;
            }
            let dedupe = self.recs.get(rid).map_or(rid as u64, |r| r.dedupe);
            if !seen_docs.insert(rid) || !seen_things.insert(dedupe) {
                continue;
            }
            if let Some(feature) = self.feature(addr, &p.lang)? {
                out.push(feature);
            }
        }
        Ok(collection(out))
    }

    /// Reverse: Photon's `/reverse`. The nearest houses, places and roads (a road by its line);
    /// where none is within `radius`, the smallest area around the point.
    pub fn reverse(&self, p: &Params) -> anyhow::Result<Value> {
        let Some((lat, lon)) = p.focus else {
            return Ok(collection(vec![]));
        };
        let layers: HashSet<u8> = p.layers.iter().map(|l| Kind::parse(l) as u8).collect();
        let radius = if p.radius_km > 0.0 { p.radius_km } else { 1.0 };
        // A cheap box first, then real distances.
        let dlat = radius / 110.57;
        let dlon = radius / (111.32 * lat.to_radians().cos().max(0.01));
        let mut near: Vec<(f64, usize)> = Vec::new();
        let mut around: Vec<(f64, usize)> = Vec::new();
        for (i, r) in self.recs.iter().enumerate() {
            if !layers.is_empty() && !layers.contains(&(r.kind & !NAMED)) {
                continue;
            }
            let kind = Kind::from_u8(r.kind & !NAMED);
            // Most towns and cities are only a point in the dump: those count as points.
            if kind.is_area() && r.bbox[0] < r.bbox[2] && r.bbox[1] < r.bbox[3] {
                let [w, s, e, n] = r.bbox.map(f64::from);
                if lon >= w && lon <= e && lat >= s && lat <= n {
                    around.push(((e - w) * (n - s), i));
                }
                continue;
            }
            let (rlat, rlon) = (f64::from(r.lat), f64::from(r.lon));
            let [w, s, e, n] = r.bbox.map(f64::from);
            // Neither its box nor its point is near: skip it.
            if (lat + dlat < s || lat - dlat > n || lon + dlon < w || lon - dlon > e)
                && ((rlat - lat).abs() > dlat || (rlon - lon).abs() > dlon)
            {
                continue;
            }
            let d = match self.lines.get(&(i as u32)) {
                Some(pts) => line_km(lat, lon, pts),
                None => haversine_km(lat, lon, rlat, rlon),
            };
            if d <= radius {
                near.push((d, i));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let searcher = self.reader.searcher();
        // `osm_tag` filters, checked on each candidate in turn (a few hundred at most).
        let mut checks = 0;
        let mut tags_ok = |i: usize| -> bool {
            if p.osm_tags.is_empty() {
                return true;
            }
            checks += 1;
            if checks > 300 {
                return false;
            }
            let mut clauses = self.filters(&Params {
                bbox: None,
                layers: vec![],
                ..p.clone()
            });
            clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_u64(self.f.rid, i as u64),
                    IndexRecordOption::Basic,
                )),
            ));
            searcher
                .search(&BooleanQuery::new(clauses), &tantivy::collector::Count)
                .is_ok_and(|n| n > 0)
        };
        let mut picked: Vec<usize> = Vec::new();
        let mut seen = HashSet::new();
        for (_, i) in &near {
            if picked.len() >= p.limit {
                break;
            }
            if seen.insert(self.recs[*i].dedupe) && tags_ok(*i) {
                picked.push(*i);
            }
        }
        if picked.is_empty() {
            around.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, i) in &around {
                if picked.len() >= p.limit {
                    break;
                }
                if tags_ok(*i) {
                    picked.push(*i);
                }
            }
        }
        let mut out = Vec::new();
        // The records' rows are the documents' rid: find each by its rid.
        for rid in picked {
            let q = TermQuery::new(
                Term::from_field_u64(self.f.rid, rid as u64),
                IndexRecordOption::Basic,
            );
            if let Some((_, addr)) = searcher
                .search(&q, &TopDocs::with_limit(1).order_by_score())?
                .into_iter()
                .next()
                && let Some(feature) = self.feature(addr, &p.lang)?
            {
                out.push(feature);
            }
        }
        Ok(collection(out))
    }

    /// One place as Photon answers it, in `lang` where there's a name in it.
    fn feature(&self, addr: DocAddress, lang: &str) -> anyhow::Result<Option<Value>> {
        let doc: TantivyDocument = self.reader.searcher().doc(addr)?;
        let Some(stored) = doc.get_first(self.f.doc).and_then(|v| v.as_str()) else {
            return Ok(None);
        };
        let s: Value = serde_json::from_str(stored)?;
        let lang = if ["en", "ur"].contains(&lang) {
            lang
        } else {
            ""
        };
        let pick = |m: &Value| -> Option<Value> {
            m.get(lang)
                .or_else(|| m.get(""))
                .or_else(|| m.get("en"))
                .cloned()
        };
        let mut props = Map::new();
        if let Some(t) = s.get("ot").and_then(Value::as_str) {
            props.insert("osm_type".into(), json!(t));
        }
        if let Some(id) = s.get("oi") {
            props.insert("osm_id".into(), id.clone());
        }
        props.insert("osm_key".into(), s["ok"].clone());
        props.insert("osm_value".into(), s["ov"].clone());
        props.insert("type".into(), s["t"].clone());
        props.insert("countrycode".into(), json!("PK"));
        if let Some(n) = s.get("n").and_then(pick) {
            props.insert("name".into(), n);
        }
        if let Some(h) = s.get("hn") {
            props.insert("housenumber".into(), h.clone());
        }
        for key in ["street", "locality", "district", "city", "county", "state"] {
            if let Some(v) = s["a"].get(key).and_then(pick) {
                props.insert(key.into(), v);
            }
        }
        // The country: in the language asked for, else in English (its local name is in
        // Urdu script, which most callers don't want on every result).
        let country = &self.meta.country;
        let country = country
            .get(lang)
            .filter(|_| !lang.is_empty())
            .or_else(|| country.get("en"))
            .or_else(|| country.get(""))
            .cloned()
            .unwrap_or_else(|| json!("Pakistan"));
        props.insert("country".into(), country);
        if let Some(pc) = s.get("pc") {
            props.insert("postcode".into(), pc.clone());
        }
        if let Some(x) = s.get("x") {
            props.insert("extent".into(), x.clone());
        }
        Ok(Some(json!({
            "type": "Feature",
            "geometry": { "type": "Point", "coordinates": s["c"] },
            "properties": props,
        })))
    }
}

fn collection(features: Vec<Value>) -> Value {
    json!({ "type": "FeatureCollection", "features": features })
}

// --- building and loading, per map data version ----------------------------------------------

/// Where a version keeps its place index.
pub fn index_dir(version_dir: &Path) -> PathBuf {
    version_dir.join("places-index")
}

/// Whether a version's index is built (and current).
pub fn is_built(version_dir: &Path) -> bool {
    std::fs::read(index_dir(version_dir).join("meta.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Meta>(&b).ok())
        .is_some_and(|m| m.index_version == INDEX_VERSION)
}

pub enum Ready {
    Yes(Arc<Places>),
    /// Building now; ask again shortly.
    Building,
    Failed(String),
}

#[derive(Default)]
pub struct Manager {
    loaded: Mutex<Option<(PathBuf, Arc<Places>)>>,
    /// Version directories being built, and the last failure per directory.
    building: Mutex<HashSet<PathBuf>>,
    failed: Mutex<HashMap<PathBuf, Failure>>,
    /// One open at a time: requests arriving together wait for it rather than open it too.
    opening: tokio::sync::Mutex<()>,
}

/// A failed build: why, when, and how many in a row (each waits longer before the next try).
struct Failure {
    error: String,
    at: std::time::Instant,
    attempts: u32,
}

impl Failure {
    /// 5 minutes after the first failure, doubling, at most 6 hours.
    fn wait(&self) -> std::time::Duration {
        let mins = 5u64
            .saturating_mul(1 << self.attempts.saturating_sub(1).min(7))
            .min(360);
        std::time::Duration::from_secs(mins * 60)
    }
}

impl Manager {
    /// The index for this version: loaded, opened, or (once) built in the background.
    pub async fn get(self: &Arc<Self>, version_dir: &Path) -> Ready {
        let loaded = |me: &Self| {
            me.loaded
                .lock()
                .expect("places lock")
                .as_ref()
                .filter(|(dir, _)| dir == version_dir)
                .map(|(_, p)| p.clone())
        };
        if let Some(p) = loaded(self) {
            return Ready::Yes(p);
        }
        let _opening = self.opening.lock().await;
        if let Some(p) = loaded(self) {
            return Ready::Yes(p);
        }
        let dir = version_dir.to_owned();
        let opened = tokio::task::spawn_blocking(move || {
            is_built(&dir).then(|| Places::open(&index_dir(&dir), Some(&dir.join("aliases.json"))))
        })
        .await
        .ok()
        .flatten();
        if let Some(opened) = opened {
            match opened {
                Ok(p) => {
                    let p = Arc::new(p);
                    tracing::info!(places = p.places(), dir = %version_dir.display(), "place search loaded");
                    *self.loaded.lock().expect("places lock") =
                        Some((version_dir.to_owned(), p.clone()));
                    return Ready::Yes(p);
                }
                Err(e) => {
                    tracing::warn!(error = %e, "the place index didn't open; rebuilding it");
                    // No longer counted as built, so it is built again (below).
                    let _ = std::fs::remove_file(index_dir(version_dir).join("meta.json"));
                }
            }
        }
        if let Some(f) = self.failed.lock().expect("places lock").get(version_dir)
            && f.at.elapsed() < f.wait()
        {
            return Ready::Failed(f.error.clone());
        }
        if self
            .building
            .lock()
            .expect("places lock")
            .insert(version_dir.to_owned())
        {
            let me = self.clone();
            let dir = version_dir.to_owned();
            tokio::spawn(async move {
                let res = prepare(&dir).await;
                me.building.lock().expect("places lock").remove(&dir);
                let mut failed = me.failed.lock().expect("places lock");
                match res {
                    Ok(()) => {
                        failed.remove(&dir);
                    }
                    Err(e) => {
                        let attempts = failed.get(&dir).map_or(0, |f| f.attempts) + 1;
                        tracing::warn!(error = %e, dir = %dir.display(), attempts, "building place search failed; it will be tried again later");
                        failed.insert(
                            dir,
                            Failure {
                                error: e,
                                at: std::time::Instant::now(),
                                attempts,
                            },
                        );
                    }
                }
            });
        }
        Ready::Building
    }

    /// Whether search answers for this version: Some(true) loaded, Some(false) failed, None
    /// still building or not tried.
    pub fn status(&self, version_dir: &Path) -> Option<bool> {
        if self
            .loaded
            .lock()
            .expect("places lock")
            .as_ref()
            .is_some_and(|(d, _)| d == version_dir)
            || is_built(version_dir)
        {
            return Some(true);
        }
        self.failed
            .lock()
            .expect("places lock")
            .contains_key(version_dir)
            .then_some(false)
    }

    /// Forget a failure, so the next search tries building again.
    pub fn retry(&self, version_dir: &Path) {
        self.failed.lock().expect("places lock").remove(version_dir);
    }
}

/// Build a version's place index if it isn't: from a dump shipped in the version (`places/`),
/// or the one its `area.json` names (`photon_dump`), downloaded once and checked against its
/// published MD5.
pub async fn prepare(version_dir: &Path) -> Result<(), String> {
    // One build at a time in floord (the Manager's and a version switch's), each needing
    // memory and the same work folder.
    static BUILDING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = BUILDING.lock().await;
    if is_built(version_dir) {
        return Ok(());
    }
    let dump = find_dump(version_dir).await?;
    let (d, out) = (dump.clone(), index_dir(version_dir));
    let started = std::time::Instant::now();
    let tmp = version_dir.join(".places-index.partial");
    let tmp2 = tmp.clone();
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    let built = tokio::task::spawn_blocking(move || build::build(&d, &tmp2))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| format!("indexing {}: {e:#}", dump.display())));
    let built = match built {
        Ok(b) => b,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&tmp).await;
            return Err(e);
        }
    };
    let _ = tokio::fs::remove_dir_all(&out).await;
    tokio::fs::rename(&tmp, &out)
        .await
        .map_err(|e| format!("moving the place index in: {e}"))?;
    tracing::info!(
        places = built.places,
        secs = started.elapsed().as_secs(),
        "place search index built"
    );
    Ok(())
}

async fn find_dump(version_dir: &Path) -> Result<PathBuf, String> {
    for dir in [version_dir.join("places"), version_dir.to_owned()] {
        if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
            while let Ok(Some(e)) = rd.next_entry().await {
                let name = e.file_name().to_string_lossy().into_owned();
                if (name.ends_with(".jsonl.zst") || name.ends_with(".jsonl"))
                    && !name.starts_with('.')
                {
                    return Ok(e.path());
                }
            }
        }
    }
    let area: Value = tokio::fs::read(version_dir.join("area.json"))
        .await
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let Some(url) = area["photon_dump"]
        .as_str()
        .filter(|u| u.starts_with("https://"))
    else {
        return Err(
            "this map data has no place dump (places/*.jsonl.zst) and names none to fetch".into(),
        );
    };
    let name = if url.ends_with(".jsonl") {
        "dump.jsonl"
    } else {
        "dump.jsonl.zst"
    };
    let dest = version_dir.join("places").join(name);
    download(url, &dest).await?;
    Ok(dest)
}

/// The largest place dump fetched (all of Pakistan is about 250 MB compressed).
const MAX_DUMP_BYTES: u64 = 4 * 1024 * 1024 * 1024;

async fn download(url: &str, dest: &Path) -> Result<(), String> {
    use md5::{Digest, Md5};
    use tokio::io::AsyncWriteExt;
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(1800))
        // Redirects stay on https, and few.
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.url().scheme() == "https" && a.previous().len() < 5 {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .build()
        .map_err(|e| e.to_string())?;
    // GraphHopper publishes `<file>.md5` beside each dump. Without one, nothing says the file
    // is whole, so it isn't used.
    let want = client
        .get(format!("{url}.md5"))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("{url}.md5: {e} (a dump is used only with its published MD5)"))?
        .text()
        .await
        .map_err(|e| format!("{url}.md5: {e}"))?;
    let want = want
        .split_whitespace()
        .next()
        .filter(|w| w.len() == 32)
        .ok_or_else(|| format!("{url}.md5 holds no MD5"))?
        .to_ascii_lowercase();
    tracing::info!(%url, "downloading the place dump this map data names");
    let mut res = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("downloading {url}: {e}"))?;
    if res.content_length().is_some_and(|n| n > MAX_DUMP_BYTES) {
        return Err(format!("{url} is over {} GiB", MAX_DUMP_BYTES >> 30));
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    // To disk as it arrives (not in memory), hashed on the way.
    let part = dest.with_extension("part");
    let saved = async {
        let mut file = tokio::fs::File::create(&part)
            .await
            .map_err(|e| format!("saving the place dump: {e}"))?;
        let (mut md5, mut total) = (Md5::new(), 0u64);
        while let Some(chunk) = res
            .chunk()
            .await
            .map_err(|e| format!("downloading {url}: {e}"))?
        {
            total += chunk.len() as u64;
            if total > MAX_DUMP_BYTES {
                return Err(format!("{url} is over {} GiB", MAX_DUMP_BYTES >> 30));
            }
            md5.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("saving the place dump: {e}"))?;
        }
        file.flush()
            .await
            .map_err(|e| format!("saving the place dump: {e}"))?;
        let got = hex::encode(md5.finalize());
        if got != want {
            return Err(format!("{url}: MD5 is {got}, not the published {want}"));
        }
        Ok(())
    }
    .await;
    if let Err(e) = saved {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(e);
    }
    tokio::fs::rename(&part, dest)
        .await
        .map_err(|e| format!("saving the place dump: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
