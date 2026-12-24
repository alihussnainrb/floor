//! A picture of the screen, what changed in it, and its JPEGs.

use std::collections::HashMap;

use jpeg_encoder::{Encoder, ImageBuffer, JpegColorType, SamplingFactor, rgb_to_ycbcr};

/// Four bytes a pixel, in this order: blue, green, red, nothing. Rows follow each other.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub px: Vec<u8>,
}

/// How a display server lays out a pixel in memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// Four bytes: blue, green, red, anything.
    Bgrx,
    /// Four bytes: red, green, blue, anything.
    Rgbx,
    /// Ten bits a colour, blue lowest.
    Bgr10,
    /// Ten bits a colour, red lowest.
    Rgb10,
    /// Two bytes: five bits of blue, six of green, five of red.
    Bgr565,
}

impl Format {
    pub fn bytes(self) -> usize {
        match self {
            Self::Bgr565 => 2,
            _ => 4,
        }
    }

    /// Read a row of pixels into a frame's.
    pub fn read(self, from: &[u8], to: &mut [u8]) {
        let wide = |p: &[u8]| u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        let pixels = to
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(from.chunks_exact(self.bytes()));
        match self {
            Self::Bgrx => to.copy_from_slice(&from[..to.len()]),
            Self::Rgbx => pixels.for_each(|(t, p)| t.copy_from_slice(&[p[2], p[1], p[0], 0])),
            Self::Bgr10 => pixels.for_each(|(t, p)| {
                let v = wide(p);
                t.copy_from_slice(&[(v >> 2) as u8, (v >> 12) as u8, (v >> 22) as u8, 0]);
            }),
            Self::Rgb10 => pixels.for_each(|(t, p)| {
                let v = wide(p);
                t.copy_from_slice(&[(v >> 22) as u8, (v >> 12) as u8, (v >> 2) as u8, 0]);
            }),
            Self::Bgr565 => pixels.for_each(|(t, p)| {
                let v = u16::from_le_bytes([p[0], p[1]]);
                let (b, g, r) = (v & 31, v >> 5 & 63, v >> 11);
                t.copy_from_slice(&[
                    (b << 3 | b >> 2) as u8,
                    (g << 2 | g >> 4) as u8,
                    (r << 3 | r >> 2) as u8,
                    0,
                ]);
            }),
        }
    }
}

/// A part of a frame, in pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub fn area(&self) -> usize {
        self.w * self.h
    }
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            px: vec![0; width * height * 4],
        }
    }

    /// `w` pixels of row `y`, from `x`.
    pub fn row(&self, x: usize, y: usize, w: usize) -> &[u8] {
        let at = (y * self.width + x) * 4;
        &self.px[at..at + w * 4]
    }

    pub fn row_mut(&mut self, x: usize, y: usize, w: usize) -> &mut [u8] {
        let at = (y * self.width + x) * 4;
        &mut self.px[at..at + w * 4]
    }

    /// The one colour `r` has, if it has one: red, green, blue.
    fn colour(&self, r: Rect) -> Option<[u8; 3]> {
        let first = self.row(r.x, r.y, 1);
        let [b, g, red] = [first[0], first[1], first[2]];
        (0..r.h)
            .all(|dy| {
                let row = self.row(r.x, r.y + dy, r.w);
                row.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[0] == b && p[1] == g && p[2] == red)
            })
            .then_some([red, g, b])
    }

    /// At most `side` pixels on its longer side. Each pixel is the average of those it stands
    /// for, so thin lines and small text fade rather than vanish.
    pub fn shrunk(self, side: usize) -> Self {
        let long = self.width.max(self.height);
        if side == 0 || long <= side {
            return self;
        }
        let scaled = |n: usize| ((n * side + long / 2) / long).max(1);
        let mut out = Self::new(scaled(self.width), scaled(self.height));
        // Where each new pixel's old ones start; one more tells where the last end.
        let edges =
            |from: usize, to: usize| -> Vec<usize> { (0..=to).map(|i| i * from / to).collect() };
        let (xs, ys) = (edges(self.width, out.width), edges(self.height, out.height));
        let mut sums = vec![[0u32; 3]; out.width];
        for y in 0..out.height {
            sums.fill([0; 3]);
            for sy in ys[y]..ys[y + 1] {
                let row = self.row(0, sy, self.width);
                for (sum, x) in sums.iter_mut().zip(xs.windows(2)) {
                    for p in row[x[0] * 4..x[1] * 4].as_chunks::<4>().0 {
                        for (s, v) in sum.iter_mut().zip(p) {
                            *s += u32::from(*v);
                        }
                    }
                }
            }
            let rows = ys[y + 1] - ys[y];
            let width = out.width;
            let to = out.row_mut(0, y, width).as_chunks_mut::<4>().0;
            for ((p, sum), x) in to.iter_mut().zip(&sums).zip(xs.windows(2)) {
                let n = (rows * (x[1] - x[0])) as u32;
                for (v, s) in p.iter_mut().zip(sum) {
                    *v = ((s + n / 2) / n) as u8;
                }
            }
        }
        out
    }

    pub fn whole(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.width,
            h: self.height,
        }
    }

    /// `r` as a JPEG. `sharp` keeps every pixel's colour, which text needs; otherwise four
    /// share one, for half the bytes.
    pub fn jpeg(&self, r: Rect, quality: u8, sharp: bool) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(r.area() / 8 + 1024);
        let mut encoder = Encoder::new(&mut out, quality);
        encoder.set_sampling_factor(if sharp {
            SamplingFactor::R_4_4_4
        } else {
            SamplingFactor::R_4_2_0
        });
        encoder
            .encode_image(Part { frame: self, r })
            .map_err(|e| format!("couldn't make a JPEG: {e}"))?;
        Ok(out)
    }
}

struct Part<'a> {
    frame: &'a Frame,
    r: Rect,
}

impl ImageBuffer for Part<'_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.r.w as u16
    }

    fn height(&self) -> u16 {
        self.r.h as u16
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let row = self
            .frame
            .row(self.r.x, self.r.y + usize::from(y), self.r.w);
        let [luma, cb, cr, _] = buffers;
        for p in row.as_chunks::<4>().0 {
            let (l, b, r) = rgb_to_ycbcr(p[2], p[1], p[0]);
            luma.push(l);
            cb.push(b);
            cr.push(r);
        }
    }
}

/// The squares a frame is compared in.
pub const TILE: usize = 64;
/// How big one piece that's sent gets, in tiles: several can be made at the same time.
const WIDEST: usize = 16;
const TALLEST: usize = 4;

/// A frame's squares: how many across and down.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Grid {
    pub across: usize,
    pub down: usize,
    width: usize,
    height: usize,
}

impl Grid {
    pub fn of(f: &Frame) -> Self {
        Self {
            across: f.width.div_ceil(TILE),
            down: f.height.div_ceil(TILE),
            width: f.width,
            height: f.height,
        }
    }

    pub fn len(&self) -> usize {
        self.across * self.down
    }

    /// The pixels of `w` by `h` tiles from `(x, y)`.
    fn rect(&self, x: usize, y: usize, w: usize, h: usize) -> Rect {
        let (left, top) = (x * TILE, y * TILE);
        Rect {
            x: left,
            y: top,
            w: (w * TILE).min(self.width - left),
            h: (h * TILE).min(self.height - top),
        }
    }

    /// Which squares differ between two frames of this size.
    pub fn changed(&self, old: &Frame, new: &Frame) -> Vec<bool> {
        let mut changed = vec![false; self.len()];
        for y in 0..self.height {
            // Most rows are the same from end to end.
            if old.row(0, y, self.width) == new.row(0, y, self.width) {
                continue;
            }
            let tiles = &mut changed[y / TILE * self.across..][..self.across];
            for (x, tile) in tiles.iter_mut().enumerate().filter(|(_, t)| !**t) {
                let left = x * TILE;
                let w = TILE.min(self.width - left);
                *tile = old.row(left, y, w) != new.row(left, y, w);
            }
        }
        changed
    }

    /// The marked squares, put together into as few pieces as is easy: each a picture, or one
    /// colour.
    pub fn pieces(&self, f: &Frame, marked: &[bool]) -> Vec<(Rect, Option<[u8; 3]>)> {
        struct Run {
            x: usize,
            y: usize,
            w: usize,
            h: usize,
            colour: Option<[u8; 3]>,
        }
        let mut done = Vec::new();
        // What the row above ended with, by where it starts.
        let mut open: HashMap<usize, Run> = HashMap::new();
        for y in 0..self.down {
            let mut row: Vec<Run> = Vec::new();
            for x in (0..self.across).filter(|x| marked[y * self.across + x]) {
                let colour = f.colour(self.rect(x, y, 1, 1));
                match row.last_mut() {
                    Some(r) if r.x + r.w == x && r.colour == colour && r.w < WIDEST => r.w += 1,
                    _ => row.push(Run {
                        x,
                        y,
                        w: 1,
                        h: 1,
                        colour,
                    }),
                }
            }
            let mut next = HashMap::new();
            for r in row {
                let r = match open.remove(&r.x) {
                    Some(up) if up.w == r.w && up.colour == r.colour && up.h < TALLEST => {
                        Run { h: up.h + 1, ..up }
                    }
                    Some(up) => {
                        done.push(up);
                        r
                    }
                    None => r,
                };
                next.insert(r.x, r);
            }
            done.extend(open.into_values());
            open = next;
        }
        done.extend(open.into_values());
        done.into_iter()
            .map(|r| (self.rect(r.x, r.y, r.w, r.h), r.colour))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(width: usize, height: usize, paint: impl Fn(usize, usize) -> [u8; 4]) -> Frame {
        let mut f = Frame::new(width, height);
        for y in 0..height {
            for x in 0..width {
                f.row_mut(x, y, 1).copy_from_slice(&paint(x, y));
            }
        }
        f
    }

    #[test]
    fn what_changed_is_found_and_put_together() {
        let old = Frame::new(1000, 300);
        let mut new = old.clone();
        let grid = Grid::of(&old);
        assert_eq!((grid.across, grid.down), (16, 5));
        assert!(!grid.changed(&old, &new).contains(&true));

        // A pixel in the last square, which is a small one, and a box over four.
        new.row_mut(999, 299, 1)[0] = 9;
        for y in 60..70 {
            for x in 60..70 {
                new.row_mut(x, y, 1)
                    .copy_from_slice(&[x as u8, y as u8, 3, 0]);
            }
        }
        let changed = grid.changed(&old, &new);
        let at: Vec<usize> = (0..grid.len()).filter(|i| changed[*i]).collect();
        assert_eq!(at, [0, 1, 16, 17, 79]);
        let mut pieces = grid.pieces(&new, &changed);
        pieces.sort_by_key(|p| p.0.x);
        assert_eq!(
            pieces,
            [
                (
                    Rect {
                        x: 0,
                        y: 0,
                        w: 128,
                        h: 128
                    },
                    None
                ),
                (
                    Rect {
                        x: 960,
                        y: 256,
                        w: 40,
                        h: 44
                    },
                    None
                ),
            ]
        );
    }

    #[test]
    fn pieces_cover_every_marked_square_once() {
        let f = painted(700, 500, |x, y| {
            if x < 300 {
                [10, 20, 30, 0]
            } else {
                [x as u8, y as u8, 0, 0]
            }
        });
        let grid = Grid::of(&f);
        let marked: Vec<bool> = (0..grid.len()).map(|i| i % 7 != 3).collect();
        let mut seen = vec![0; f.width * f.height];
        for (r, colour) in grid.pieces(&f, &marked) {
            assert_eq!(colour, f.colour(r));
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    seen[y * f.width + x] += 1;
                }
            }
        }
        for y in 0..f.height {
            for x in 0..f.width {
                let tile = y / TILE * grid.across + x / TILE;
                assert_eq!(seen[y * f.width + x], i32::from(marked[tile]), "{x},{y}");
            }
        }
    }

    #[test]
    fn a_smaller_picture_averages() {
        let f = painted(400, 200, |x, _| if x % 2 == 0 { [0; 4] } else { [200; 4] });
        let small = f.clone().shrunk(200);
        assert_eq!((small.width, small.height), (200, 100));
        assert!(
            small
                .px
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [100; 3])
        );
        assert_eq!(f.clone().shrunk(0), f);
        assert_eq!(f.clone().shrunk(400), f);
        // Not a whole number of pixels to one.
        let odd = f.shrunk(333);
        assert_eq!((odd.width, odd.height), (333, 167));
    }

    #[test]
    fn every_format_reads_the_same_orange() {
        let orange = |f: Format, p: &[u8]| {
            let mut to = [0; 4];
            f.read(p, &mut to);
            to[..3].to_vec()
        };
        assert_eq!(orange(Format::Bgrx, &[0, 130, 255, 9]), [0, 130, 255]);
        assert_eq!(orange(Format::Rgbx, &[255, 130, 0, 9]), [0, 130, 255]);
        let ten = |r: u32, g: u32, b: u32| (3 << 30 | r << 20 | g << 10 | b).to_le_bytes();
        assert_eq!(orange(Format::Bgr10, &ten(1023, 520, 0)), [0, 130, 255]);
        assert_eq!(orange(Format::Rgb10, &ten(0, 520, 1023)), [0, 130, 255]);
        let small = (31u16 << 11 | 32 << 5).to_le_bytes();
        assert_eq!(orange(Format::Bgr565, &small), [0, 130, 255]);
    }

    #[test]
    fn a_jpeg_is_one() {
        let f = painted(130, 70, |x, y| [x as u8, y as u8, 200, 0]);
        let r = Rect {
            x: 64,
            y: 0,
            w: 66,
            h: 70,
        };
        for sharp in [false, true] {
            let jpeg = f.jpeg(r, 80, sharp).unwrap();
            assert_eq!(jpeg[..3], [0xff, 0xd8, 0xff]);
            assert!(jpeg.ends_with(&[0xff, 0xd9]));
        }
    }
}
