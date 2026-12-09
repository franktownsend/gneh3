// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Text: IBM Plex Mono Bold, run through the font's own hinting for black-and-white
//! pixels, then drawn with a pixel in wherever its center lands inside a letter. E-paper has
//! no grays to smooth edges with, so every pixel has to pick a side.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, HintingInstance, OutlinePen, Target};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider};

pub static FONT_FILE: &[u8] = include_bytes!("../fonts/IBMPlexMono-Bold.ttf");

/// One character at one size: its inked pixels, relative to the pen on the baseline
/// (x to the right, y down), and how far the pen moves after it.
pub struct Glyph {
    pub advance: i32,
    pub pixels: Vec<(i32, i32)>,
}

impl Glyph {
    /// The inked area as (left, top, right, bottom), right and bottom just outside it.
    pub fn ink_box(&self) -> Option<(i32, i32, i32, i32)> {
        let mut pixels = self.pixels.iter();
        let &(x, y) = pixels.next()?;
        let mut b = (x, y, x + 1, y + 1);
        for &(x, y) in pixels {
            b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
        }
        Some(b)
    }
}

/// Line metrics in whole pixels, rounded outward so nothing gets clipped.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub ascent: i32,
    pub descent: i32, // below the baseline, so usually negative
}

struct Face {
    metrics: Metrics,
    hinting: Option<HintingInstance>,
    glyphs: HashMap<char, Arc<Glyph>>,
}

fn font() -> FontRef<'static> {
    FontRef::new(FONT_FILE).expect("the built-in font is broken")
}

fn faces() -> &'static Mutex<HashMap<u32, Face>> {
    static FACES: OnceLock<Mutex<HashMap<u32, Face>>> = OnceLock::new();
    FACES.get_or_init(Default::default)
}

fn with_face<T>(size: u32, f: impl FnOnce(&mut Face) -> T) -> T {
    let mut faces = faces().lock().unwrap_or_else(|e| e.into_inner());
    let face = faces.entry(size).or_insert_with(|| {
        let font = font();
        let upem = font.head().map(|h| h.units_per_em()).unwrap_or(1000) as f64;
        let (asc, desc) = font
            .hhea()
            .map(|h| (h.ascender().to_i16() as f64, h.descender().to_i16() as f64))
            .unwrap_or((1025.0, -275.0));
        let scale = size as f64 / upem;
        let hinting = HintingInstance::new(
            &font.outline_glyphs(),
            Size::new(size as f32),
            LocationRef::default(),
            Target::Mono,
        )
        .ok();
        Face {
            metrics: Metrics {
                ascent: (asc * scale - 1e-9).ceil() as i32,
                descent: (desc * scale + 1e-9).floor() as i32,
            },
            hinting,
            glyphs: HashMap::new(),
        }
    });
    f(face)
}

pub fn metrics(size: u32) -> Metrics {
    with_face(size, |face| face.metrics)
}

pub fn glyph(size: u32, ch: char) -> Arc<Glyph> {
    with_face(size, |face| {
        if let Some(found) = face.glyphs.get(&ch) {
            return found.clone();
        }
        let made = Arc::new(render(size, ch, face.hinting.as_ref()));
        face.glyphs.insert(ch, made.clone());
        made
    })
}

/// The pen's total travel for a line of text, in pixels.
pub fn text_width(size: u32, text: &str) -> i32 {
    text.chars().map(|c| glyph(size, c).advance).sum()
}

fn render(size: u32, ch: char, hinting: Option<&HintingInstance>) -> Glyph {
    let font = font();
    let id = font.charmap().map(ch).unwrap_or(GlyphId::NOTDEF);
    let outlines = font.outline_glyphs();
    let fallback = font
        .glyph_metrics(Size::new(size as f32), LocationRef::default())
        .advance_width(id)
        .unwrap_or(0.0);
    let Some(outline) = outlines.get(id) else {
        return Glyph { advance: fallback.round() as i32, pixels: vec![] };
    };
    let mut pen = Flattener::default();
    let drawn = match hinting {
        Some(h) => outline.draw(DrawSettings::hinted(h, false), &mut pen),
        None => outline.draw(DrawSettings::unhinted(Size::new(size as f32), LocationRef::default()), &mut pen),
    };
    let advance = drawn.ok().and_then(|m| m.advance_width).unwrap_or(fallback).round() as i32;
    pen.finish();
    Glyph { advance, pixels: fill(&pen.contours) }
}

/// Turns curves into short straight lines.
#[derive(Default)]
struct Flattener {
    contours: Vec<Vec<(f32, f32)>>,
    current: Vec<(f32, f32)>,
}

impl Flattener {
    fn last(&self) -> (f32, f32) {
        *self.current.last().unwrap_or(&(0.0, 0.0))
    }

    fn finish(&mut self) {
        if self.current.len() > 1 {
            self.contours.push(std::mem::take(&mut self.current));
        }
        self.current.clear();
    }
}

const STEPS: usize = 16;

impl OutlinePen for Flattener {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish();
        self.current.push((x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.current.push((x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (x0, y0) = self.last();
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            self.current.push((u * u * x0 + 2.0 * u * t * cx + t * t * x, u * u * y0 + 2.0 * u * t * cy + t * t * y));
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (x0, y0) = self.last();
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.current.push((a * x0 + b * cx0 + c * cx1 + d * x, a * y0 + b * cy0 + c * cy1 + d * y));
        }
    }

    fn close(&mut self) {}
}

/// Pixels whose centers are inside the outline (nonzero winding), as offsets from the
/// pen on the baseline with y pointing down. Thin parts that slip between pixel centers
/// still get a pixel, so nothing disappears at small sizes.
fn fill(contours: &[Vec<(f32, f32)>]) -> Vec<(i32, i32)> {
    let mut edges = vec![];
    for contour in contours {
        for i in 0..contour.len() {
            let a = contour[i];
            let b = contour[(i + 1) % contour.len()];
            if a != b {
                edges.push((a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64));
            }
        }
    }
    if edges.is_empty() {
        return vec![];
    }
    let lo_y = edges.iter().map(|e| e.1.min(e.3)).fold(f64::MAX, f64::min).floor() as i32;
    let hi_y = edges.iter().map(|e| e.1.max(e.3)).fold(f64::MIN, f64::max).ceil() as i32;
    let lo_x = edges.iter().map(|e| e.0.min(e.2)).fold(f64::MAX, f64::min).floor() as i32;
    let hi_x = edges.iter().map(|e| e.0.max(e.2)).fold(f64::MIN, f64::max).ceil() as i32;
    let mut on = std::collections::BTreeSet::new();
    // Rows: sample along y through pixel centers; columns: the same along x, to catch
    // thin horizontal strokes (dropouts) the rows miss.
    for pass in 0..2 {
        let (lo, hi) = if pass == 0 { (lo_y, hi_y) } else { (lo_x, hi_x) };
        for line in lo..hi {
            let at = line as f64 + 0.5;
            let mut hits: Vec<(f64, i32)> = vec![];
            for &(x0, y0, x1, y1) in &edges {
                let (a0, b0, a1, b1) = if pass == 0 { (y0, x0, y1, x1) } else { (x0, y0, x1, y1) };
                if a0 == a1 {
                    continue;
                }
                let (lo_a, hi_a) = if a0 < a1 { (a0, a1) } else { (a1, a0) };
                if at >= lo_a && at < hi_a {
                    let cross = b0 + (at - a0) * (b1 - b0) / (a1 - a0);
                    hits.push((cross, if a1 > a0 { 1 } else { -1 }));
                }
            }
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for i in 0..hits.len() {
                let before = winding;
                winding += hits[i].1;
                if before == 0 && winding != 0 {
                    // a span starts here; find where it ends
                    let start = hits[i].0;
                    let mut w = winding;
                    let mut end = start;
                    for hit in &hits[i + 1..] {
                        w += hit.1;
                        if w == 0 {
                            end = hit.0;
                            break;
                        }
                    }
                    let first = (start - 0.5).ceil() as i32;
                    let last = (end - 0.5).floor() as i32;
                    let mut put = |along: i32| {
                        if pass == 0 {
                            on.insert((along, line));
                        } else {
                            on.insert((line, along));
                        }
                    };
                    if first <= last {
                        if pass == 0 {
                            for along in first..=last {
                                put(along);
                            }
                        }
                    } else {
                        // too thin to cover a pixel center: ink the pixel it's mostly in
                        put(((start + end) / 2.0).floor() as i32);
                    }
                }
            }
        }
    }
    on.into_iter().map(|(x, y)| (x, -y - 1)).collect()
}
