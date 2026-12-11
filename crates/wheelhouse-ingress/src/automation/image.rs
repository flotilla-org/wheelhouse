//! The pixels of `GET /v1/observed/image` (#882;
//! docs/protocol/automation-endpoint.md, "Images"): planning an image's size,
//! mapping bounds between logical and image pixels, scaling, marks and
//! encoding. None of it runs on the UI thread, which only copies the pixels
//! it read back. Nothing is blanked here: the capture walk never draws
//! what a placeholder stands for.
use std::fmt;

use image_webp::{ColorType as WebpColorType, WebPEncoder};
use png::{BitDepth, ColorType, Encoder};
use wheelhouse_core::automation::{Bounds, Node};

use crate::READBACK_BGRA8;

mod font;

/// The largest side an image may have.
pub const MAX_SIDE: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Webp,
}

impl Format {
    pub fn parse(s: &str) -> Option<Format> {
        match s {
            "png" => Some(Format::Png),
            "webp" => Some(Format::Webp),
            _ => None,
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Webp => "image/webp",
        }
    }
}

/// RGBA8, rows packed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Pixels {
    /// `width`×`height` of `fill`, in `data`'s room.
    pub fn filled(width: u32, height: u32, fill: [u8; 4], mut data: Vec<u8>) -> Pixels {
        data.clear();
        data.resize(width as usize * height as usize * 4, 0);
        if fill != [0; 4] {
            data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = fill);
        }
        Pixels { width, height, data }
    }

    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = self.index(x, y);
        [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
    }

    fn index(&self, x: u32, y: u32) -> usize {
        (y as usize * self.width as usize + x as usize) * 4
    }

    fn put(&mut self, x: u32, y: u32, color: [u8; 4]) {
        if x < self.width && y < self.height {
            let i = self.index(x, y);
            self.data[i..i + 4].copy_from_slice(&color);
        }
    }

    /// `color` over the pixels `x0..x1`, `y0..y1`, clipped to the image.
    fn fill(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, color: [u8; 4]) {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        for y in y0.clamp(0, h)..y1.clamp(0, h) {
            for x in x0.clamp(0, w)..x1.clamp(0, w) {
                self.put(x as u32, y as u32, color);
            }
        }
    }

    /// Readback bytes in `format` as RGBA, in place.
    pub fn make_rgba(&mut self, format: u32) {
        if format == READBACK_BGRA8 {
            self.data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        }
    }
}

/// An image's size, and its image pixels per logical pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub scale: f64,
    pub width: u32,
    pub height: u32,
}

/// The image of a node `width`×`height` logical pixels: its longer side at
/// most `max`, and no finer than `finest`, the pixels its source has per
/// logical pixel. Never empty.
pub fn plan(width: i64, height: i64, finest: f64, max: u32) -> Plan {
    let (width, height) = (width.max(1) as f64, height.max(1) as f64);
    let max = max.clamp(1, MAX_SIDE);
    let scale = finest.min(f64::from(max) / width.max(height));
    let side = |v: f64| ((v * scale).round() as u32).clamp(1, max);
    Plan { scale, width: side(width), height: side(height) }
}

/// `bounds`, in logical pixels, in an image whose top left is `origin` and
/// that has `scale` image pixels per logical pixel; edges rounded.
pub fn to_image(bounds: Bounds, origin: (i64, i64), scale: f64) -> Bounds {
    map(bounds, |v, o| (v - o) as f64 * scale, origin)
}

fn map(b: Bounds, f: impl Fn(i64, i64) -> f64, (ox, oy): (i64, i64)) -> Bounds {
    let (x0, y0) = (f(b.x, ox).round() as i64, f(b.y, oy).round() as i64);
    let (x1, y1) = (f(b.x + b.width, ox).round() as i64, f(b.y + b.height, oy).round() as i64);
    Bounds { x: x0, y: y0, width: (x1 - x0).max(0), height: (y1 - y0).max(0) }
}

/// `node` and what is under it, its bounds in the image.
pub fn in_image(node: &Node, origin: (i64, i64), scale: f64) -> Node {
    let mut node = node.clone();
    node.visit_mut(&mut |n| n.bounds = n.bounds.map(|b| to_image(b, origin, scale)));
    node
}

/// `label` at `at`, each font pixel `size` image pixels, drawn only inside
/// `clip`.
fn text(pixels: &mut Pixels, label: &str, (x, y): (i64, i64), size: u32, ink: [u8; 4], clip: Bounds) {
    let size = i64::from(size);
    let inside = |px: i64, py: i64| px >= clip.x && py >= clip.y && px < clip.x + clip.width && py < clip.y + clip.height;
    for (i, c) in label.chars().enumerate() {
        let left = x + i as i64 * i64::from(font::ADVANCE) * size;
        for (col, bits) in font::glyph(c).iter().enumerate() {
            for row in 0..font::HEIGHT as i64 {
                if bits & (1 << row) == 0 {
                    continue;
                }
                for dy in 0..size {
                    for dx in 0..size {
                        let (px, py) = (left + col as i64 * size + dx, y + row * size + dy);
                        if inside(px, py) && px >= 0 && py >= 0 {
                            pixels.put(px as u32, py as u32, ink);
                        }
                    }
                }
            }
        }
    }
}

/// `src` scaled to `width`×`height` into `out`'s room, each pixel the
/// average of the source pixels it covers.
pub fn scale(src: &Pixels, width: u32, height: u32, out: Vec<u8>) -> Pixels {
    let mut out = Pixels::filled(width, height, [0; 4], out);
    let (sw, sh) = (u64::from(src.width), u64::from(src.height));
    let (w, h) = (u64::from(width), u64::from(height));
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh).div_ceil(h).max(y * sh / h + 1).min(sh));
        for x in 0..w {
            let (x0, x1) = (x * sw / w, ((x + 1) * sw).div_ceil(w).max(x * sw / w + 1).min(sw));
            let mut sum = [0_u64; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = src.get(sx as u32, sy as u32);
                    sum.iter_mut().zip(p).for_each(|(s, v)| *s += u64::from(v));
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1);
            out.put(x as u32, y as u32, sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

const OUTLINE: [u8; 4] = [0xff, 0x2d, 0x95, 0xff];
const TAG: [u8; 4] = [0x10, 0x10, 0x10, 0xff];
const TAG_INK: [u8; 4] = [0xff, 0xff, 0xff, 0xff];

/// Set-of-marks: each node of `nodes` and under them that has bounds (in
/// image pixels), outlined 1px, with its short ID, its Automation ID's last
/// segment, at its top left.
pub fn mark(pixels: &mut Pixels, nodes: &[Node]) {
    let placed: Vec<(&Node, Bounds)> = nodes.iter().flat_map(Node::preorder).filter_map(|n| n.bounds.map(|b| (n, b))).collect();
    for (_, b) in &placed {
        let (x1, y1) = (b.x + b.width.max(1), b.y + b.height.max(1));
        pixels.fill(b.x, b.y, x1, b.y + 1, OUTLINE);
        pixels.fill(b.x, y1 - 1, x1, y1, OUTLINE);
        pixels.fill(b.x, b.y, b.x + 1, y1, OUTLINE);
        pixels.fill(x1 - 1, b.y, x1, y1, OUTLINE);
    }
    let all = Bounds { x: 0, y: 0, width: i64::from(pixels.width), height: i64::from(pixels.height) };
    for (node, b) in &placed {
        let short = node.id.rsplit('/').next().unwrap_or(&node.id);
        let (w, h) = (i64::from(font::width(short)) + 2, i64::from(font::HEIGHT) + 2);
        pixels.fill(b.x, b.y, b.x + w, b.y + h, TAG);
        text(pixels, short, (b.x + 1, b.y + 1), 1, TAG_INK, all);
    }
}

#[derive(Debug)]
pub struct EncodeError(String);

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn failed(e: impl fmt::Display) -> EncodeError {
    EncodeError(e.to_string())
}

/// `pixels` as `format`, appended to `out`.
pub fn encode(pixels: &Pixels, format: Format, out: &mut Vec<u8>) -> Result<(), EncodeError> {
    match format {
        Format::Png => {
            let mut encoder = Encoder::new(out, pixels.width, pixels.height);
            encoder.set_color(ColorType::Rgba);
            encoder.set_depth(BitDepth::Eight);
            let mut writer = encoder.write_header().map_err(failed)?;
            writer.write_image_data(&pixels.data).map_err(failed)?;
            writer.finish().map_err(failed)
        }
        Format::Webp => WebPEncoder::new(out).encode(&pixels.data, pixels.width, pixels.height, WebpColorType::Rgba8).map_err(failed),
    }
}

#[cfg(test)]
mod tests;
