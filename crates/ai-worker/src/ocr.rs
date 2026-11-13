//! OCR with PaddleOCR models on ONNX Runtime: a DB text detector finds text regions, a CRNN/SVTR
//! recogniser reads each one (greedy CTC decoding). Boxes are axis-aligned, which suits plates,
//! labels, meters and documents photographed straight on; rotated text isn't straightened.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, anyhow};
use image::{DynamicImage, GenericImageView, RgbImage, imageops::FilterType};

/// The largest image side read, in pixels.
const MAX_SIDE: u32 = 8192;
use ndarray::Array4;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;

pub const DET_MODEL: &str = "ch_PP-OCRv4_det_infer.onnx";
pub const REC_MODEL: &str = "en_PP-OCRv3_rec_infer.onnx";

/// Longest side the detector sees.
const DET_MAX_SIDE: u32 = 960;
/// Pixels above this probability are text.
const DET_THRESH: f32 = 0.3;
/// A region's mean probability must reach this.
const BOX_THRESH: f32 = 0.5;
/// How far the detector's shrunk regions are grown back (PaddleOCR's unclip ratio).
const UNCLIP: f32 = 1.6;
const REC_HEIGHT: u32 = 48;
const REC_MAX_WIDTH: u32 = 1280;
/// Lines read with less confidence than this are dropped.
const MIN_CONFIDENCE: f32 = 0.5;

#[derive(Debug, Clone, Serialize)]
pub struct Line {
    pub text: String,
    pub confidence: f32,
    /// `[x0, y0, x1, y1]` in the original image's pixels.
    #[serde(rename = "box")]
    pub bbox: [u32; 4],
}

/// Sort boxes into reading order and join them: boxes on the same row (overlapping vertically by
/// half the shorter one) with a space, rows with a newline.
pub fn join_rows(lines: &mut [Line]) -> String {
    lines.sort_by_key(|l| (l.bbox[1], l.bbox[0]));
    let same_row = |a: &Line, b: &Line| {
        let overlap = a.bbox[3]
            .min(b.bbox[3])
            .saturating_sub(a.bbox[1].max(b.bbox[1]));
        let shorter = (a.bbox[3] - a.bbox[1]).min(b.bbox[3] - b.bbox[1]);
        overlap * 2 >= shorter
    };
    let mut rows: Vec<Vec<Line>> = Vec::new();
    for l in lines.iter() {
        match rows.iter_mut().find(|r| same_row(&r[0], l)) {
            Some(r) => r.push(l.clone()),
            None => rows.push(vec![l.clone()]),
        }
    }
    let mut out = Vec::new();
    for r in &mut rows {
        r.sort_by_key(|l| l.bbox[0]);
        out.push(
            r.iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    // Keep `lines` in the same order as `text`.
    let ordered: Vec<Line> = rows.into_iter().flatten().collect();
    lines.clone_from_slice(&ordered);
    out.join("\n")
}

#[derive(Debug, Clone, Serialize)]
pub struct Reading {
    pub width: u32,
    pub height: u32,
    pub lines: Vec<Line>,
    /// The lines, top to bottom, joined with newlines.
    pub text: String,
}

pub struct Ocr {
    det: Mutex<Session>,
    rec: Mutex<Session>,
    /// Index 0 is CTC's blank; index i is `chars[i - 1]`.
    chars: Vec<String>,
}

impl Ocr {
    pub fn load(dir: &Path, threads: usize) -> anyhow::Result<Self> {
        let env = ort::init()
            .with_name("floor-ai")
            .with_telemetry(false)
            .build()?;
        let open = |name: &str| -> anyhow::Result<Session> {
            let path = dir.join(name);
            Session::builder(&env)?
                .with_intra_threads(threads.max(1))
                .map_err(|e| anyhow!("{e}"))?
                .commit_from_file(&path)
                .with_context(|| format!("loading {}", path.display()))
        };
        let det = open(DET_MODEL)?;
        let rec = open(REC_MODEL)?;
        // RapidOCR's exports carry the recogniser's alphabet in the model's metadata.
        let mut chars: Vec<String> = match rec.metadata()?.custom("character") {
            Some(c) => c.lines().map(str::to_owned).collect(),
            None => std::fs::read_to_string(dir.join("en_dict.txt"))
                .context(
                    "the recogniser has no alphabet in its metadata and en_dict.txt is missing",
                )?
                .lines()
                .map(str::to_owned)
                .collect(),
        };
        chars.push(" ".into());
        Ok(Self {
            det: Mutex::new(det),
            rec: Mutex::new(rec),
            chars,
        })
    }

    pub fn alphabet_len(&self) -> usize {
        self.chars.len()
    }

    pub fn read(&self, bytes: &[u8]) -> anyhow::Result<Reading> {
        // A small file can claim huge dimensions: cap what decoding may allocate.
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(256 * 1024 * 1024);
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .context("not an image (PNG, JPEG, WebP or BMP)")?;
        reader.limits(limits);
        let img = reader
            .decode()
            .context("not an image (PNG, JPEG, WebP or BMP), or larger than 8192 px a side")?;
        let (width, height) = img.dimensions();
        let rgb = img.to_rgb8();
        let mut lines = Vec::new();
        for bbox in self.detect(&img)? {
            let [x0, y0, x1, y1] = bbox;
            let crop = image::imageops::crop_imm(&rgb, x0, y0, x1 - x0, y1 - y0).to_image();
            if let Some((text, confidence)) = self.recognise(&crop)?
                && confidence >= MIN_CONFIDENCE
                && !text.trim().is_empty()
            {
                lines.push(Line {
                    text: text.trim().to_owned(),
                    confidence,
                    bbox,
                });
            }
        }
        let text = join_rows(&mut lines);
        Ok(Reading {
            width,
            height,
            lines,
            text,
        })
    }

    /// Text regions as boxes in the original image.
    fn detect(&self, img: &DynamicImage) -> anyhow::Result<Vec<[u32; 4]>> {
        let (w, h) = img.dimensions();
        let scale = (DET_MAX_SIDE as f32 / w.max(h) as f32).min(1.0);
        let round32 = |v: f32| (((v / 32.0).round() as u32).max(1)) * 32;
        let (rw, rh) = (round32(w as f32 * scale), round32(h as f32 * scale));
        let resized = img.resize_exact(rw, rh, FilterType::Triangle).to_rgb8();
        // PaddleOCR reads images as BGR and normalises with these (ImageNet) values per position.
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let mut input = Array4::<f32>::zeros((1, 3, rh as usize, rw as usize));
        for (x, y, p) in resized.enumerate_pixels() {
            let bgr = [p[2], p[1], p[0]];
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = (bgr[c] as f32 / 255.0 - MEAN[c]) / STD[c];
            }
        }
        let mut det = self.det.lock().expect("det lock");
        let outputs = det.run(ort::inputs![Tensor::from_array(input)?])?;
        let prob = outputs[0].try_extract_array::<f32>()?;
        let shape = prob.shape().to_vec();
        let (ph, pw) = (shape[shape.len() - 2], shape[shape.len() - 1]);
        let flat: Vec<f32> = prob.iter().copied().collect();
        drop(outputs);
        drop(det);

        let (sx, sy) = (w as f32 / pw as f32, h as f32 / ph as f32);
        let mut seen = vec![false; pw * ph];
        let mut boxes = Vec::new();
        let mut stack = Vec::new();
        for start in 0..pw * ph {
            if seen[start] || flat[start] <= DET_THRESH {
                continue;
            }
            // One connected region (4-neighbours).
            let (mut minx, mut miny, mut maxx, mut maxy) = (usize::MAX, usize::MAX, 0, 0);
            let (mut sum, mut n) = (0f32, 0usize);
            stack.push(start);
            seen[start] = true;
            while let Some(i) = stack.pop() {
                let (x, y) = (i % pw, i / pw);
                minx = minx.min(x);
                maxx = maxx.max(x);
                miny = miny.min(y);
                maxy = maxy.max(y);
                sum += flat[i];
                n += 1;
                let mut push = |j: usize| {
                    if !seen[j] && flat[j] > DET_THRESH {
                        seen[j] = true;
                        stack.push(j);
                    }
                };
                if x > 0 {
                    push(i - 1);
                }
                if x + 1 < pw {
                    push(i + 1);
                }
                if y > 0 {
                    push(i - pw);
                }
                if y + 1 < ph {
                    push(i + pw);
                }
            }
            let (bw, bh) = ((maxx - minx + 1) as f32, (maxy - miny + 1) as f32);
            if n < 4 || bw.min(bh) < 3.0 || sum / (n as f32) < BOX_THRESH {
                continue;
            }
            // Grow the region back out: distance = area × ratio / perimeter.
            let d = bw * bh * UNCLIP / (2.0 * (bw + bh));
            let x0 = ((minx as f32 - d) * sx).max(0.0) as u32;
            let y0 = ((miny as f32 - d) * sy).max(0.0) as u32;
            let x1 = (((maxx + 1) as f32 + d) * sx).min(w as f32) as u32;
            let y1 = (((maxy + 1) as f32 + d) * sy).min(h as f32) as u32;
            if x1 > x0 + 2 && y1 > y0 + 2 {
                boxes.push([x0, y0, x1, y1]);
            }
        }
        Ok(boxes)
    }

    /// Read one text line: (text, mean confidence of its characters).
    fn recognise(&self, crop: &RgbImage) -> anyhow::Result<Option<(String, f32)>> {
        let (w, h) = crop.dimensions();
        if w == 0 || h == 0 {
            return Ok(None);
        }
        let rw = ((REC_HEIGHT as f32 * w as f32 / h as f32).ceil() as u32).clamp(16, REC_MAX_WIDTH);
        let resized = image::imageops::resize(crop, rw, REC_HEIGHT, FilterType::Triangle);
        let mut input = Array4::<f32>::zeros((1, 3, REC_HEIGHT as usize, rw as usize));
        for (x, y, p) in resized.enumerate_pixels() {
            let bgr = [p[2], p[1], p[0]];
            for c in 0..3 {
                input[[0, c, y as usize, x as usize]] = (bgr[c] as f32 / 255.0 - 0.5) / 0.5;
            }
        }
        let mut rec = self.rec.lock().expect("rec lock");
        let outputs = rec.run(ort::inputs![Tensor::from_array(input)?])?;
        let probs = outputs[0].try_extract_array::<f32>()?;
        let shape = probs.shape().to_vec();
        let (steps, classes) = (shape[1], shape[2]);
        let flat: Vec<f32> = probs.iter().copied().collect();
        drop(outputs);
        drop(rec);

        let mut text = String::new();
        let mut confs = Vec::new();
        let mut last = 0usize;
        for t in 0..steps {
            let row = &flat[t * classes..(t + 1) * classes];
            let (idx, p) =
                row.iter().enumerate().fold(
                    (0, f32::MIN),
                    |best, (i, &v)| if v > best.1 { (i, v) } else { best },
                );
            if idx != 0
                && idx != last
                && let Some(ch) = self.chars.get(idx - 1)
            {
                text.push_str(ch);
                confs.push(p);
            }
            last = idx;
        }
        if confs.is_empty() {
            return Ok(None);
        }
        let conf = confs.iter().sum::<f32>() / confs.len() as f32;
        Ok(Some((text, conf)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, bbox: [u32; 4]) -> Line {
        Line {
            text: text.into(),
            confidence: 1.0,
            bbox,
        }
    }

    #[test]
    fn rows_join_with_spaces_and_newlines() {
        let mut lines = vec![
            line("1234", [162, 39, 330, 89]),
            line("Lahore", [30, 120, 200, 150]),
            line("LEB", [41, 41, 174, 91]),
        ];
        assert_eq!(join_rows(&mut lines), "LEB 1234\nLahore");
        assert_eq!(lines[0].text, "LEB");
    }

    /// Real models on the fixtures, when they've been downloaded
    /// (`deploy/models/fetch-ocr.sh`; FLOOR_AI_MODELS points elsewhere).
    #[test]
    fn reads_the_fixtures() {
        let dir = std::env::var("FLOOR_AI_MODELS")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/.data/models/ocr")
            });
        if !dir.join(DET_MODEL).exists() {
            eprintln!("skipped: no OCR models in {}", dir.display());
            return;
        }
        let ocr = Ocr::load(&dir, 2).unwrap();
        let read = |f: &str| {
            let p = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(f);
            ocr.read(&std::fs::read(p).unwrap()).unwrap()
        };
        assert_eq!(read("plate.png").text, "LEB 1234");
        let label = read("label.png");
        assert_eq!(label.lines[0].text, "SL-GW-0142");
        assert!(label.text.contains("Firmware 3.0.11"), "{}", label.text);
        assert_eq!(
            read("notice.jpg").text,
            "Gate 2 closes at 22:00\nVisitors must show ID\nCall 0300-1234567 for help"
        );
        assert!(ocr.read(b"not an image").is_err());
    }
}
