// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Drawing helpers shared by every plugin: boxes, text grids, frames, photos.

use image::RgbImage;
use serde_json::Value;

use crate::font;
use crate::panels::Panel;
use crate::quirks::{round, round_half_up};

/// Text sizes: (cell width, cell height, font size). Every character gets one cell.
pub const TEXT_SIZES: [(&str, (i32, i32, u32)); 3] =
    [("small", (10, 20, 16)), ("medium", (12, 24, 20)), ("large", (14, 28, 23))];
pub const DEFAULT_TEXT: &str = "medium";
pub const MARGIN: i32 = 14; // where the outer line sits; labels on it need about half a cell above it
pub const GAP: i32 = 6; // space between a pane's lines and a photo inside it
// How a screen looks, chosen per screen in the dashboard.
pub const BORDERS: [&str; 5] = ["line", "double", "dashed", "ascii", "none"];
pub const INKS: [&str; 6] = ["white", "yellow", "red", "green", "blue", "orange"];
const ASCII_BORDER: (i32, i32, u32) = (11, 22, 18); // the + - | border's cell width, height and font size

pub fn text_size(name: &str) -> Option<(&'static str, (i32, i32, u32))> {
    TEXT_SIZES.iter().find(|(n, _)| *n == name).copied()
}

/// Pixel art (TextGrid::art): each character is one pixel, inked in a color and a shade:
/// how many of its dots are inked, from 1 (a quarter) to 4 (all of them).
pub fn art_legend(c: char) -> Option<(&'static str, u8)> {
    Some(match c {
        '#' => ("white", 4),
        '%' => ("white", 3),
        ':' => ("white", 2),
        '.' => ("white", 1),
        '@' => ("accent", 4),
        '&' => ("accent", 3),
        '+' => ("accent", 2),
        ',' => ("accent", 1),
        _ => return None,
    })
}

/// Block digits, 5 rows tall, for big numbers.
pub fn big_digit(c: char) -> Option<[&'static str; 5]> {
    Some(match c {
        '0' => ["████", "█  █", "█  █", "█  █", "████"],
        '1' => [" █ ", "██ ", " █ ", " █ ", "███"],
        '2' => ["████", "   █", "████", "█   ", "████"],
        '3' => ["████", "   █", " ███", "   █", "████"],
        '4' => ["█  █", "█  █", "████", "   █", "   █"],
        '5' => ["████", "█   ", "████", "   █", "████"],
        '6' => ["████", "█   ", "████", "█  █", "████"],
        '7' => ["████", "   █", "   █", "   █", "   █"],
        '8' => ["████", "█  █", "████", "█  █", "████"],
        '9' => ["████", "█  █", "████", "   █", "████"],
        '-' => ["   ", "   ", "███", "   ", "   "],
        _ => return None,
    })
}

pub fn big_width(text: &str) -> i32 {
    text.chars().filter_map(big_digit).map(|d| d[0].chars().count() as i32 + 1).sum()
}

/// A pixel font, 5 pixels tall, for lettering drawn with `TextGrid::art`. Three pixels wide,
/// except M, N and W, which refuse.
fn pixel_glyph(c: char) -> Option<[&'static str; 5]> {
    Some(match c.to_ascii_uppercase() {
        'A' => [" # ", "# #", "###", "# #", "# #"],
        'B' => ["## ", "# #", "## ", "# #", "## "],
        'C' => [" ##", "#  ", "#  ", "#  ", " ##"],
        'D' => ["## ", "# #", "# #", "# #", "## "],
        'E' => ["###", "#  ", "## ", "#  ", "###"],
        'F' => ["###", "#  ", "## ", "#  ", "#  "],
        'G' => [" ##", "#  ", "# #", "# #", " ##"],
        'H' => ["# #", "# #", "###", "# #", "# #"],
        'I' => ["###", " # ", " # ", " # ", "###"],
        'J' => ["  #", "  #", "  #", "# #", " # "],
        'K' => ["# #", "# #", "## ", "# #", "# #"],
        'L' => ["#  ", "#  ", "#  ", "#  ", "###"],
        'M' => ["#   #", "## ##", "# # #", "#   #", "#   #"],
        'N' => ["#  #", "## #", "# ##", "#  #", "#  #"],
        'O' => [" # ", "# #", "# #", "# #", " # "],
        'P' => ["## ", "# #", "## ", "#  ", "#  "],
        'Q' => [" # ", "# #", "# #", "## ", " ##"],
        'R' => ["## ", "# #", "## ", "# #", "# #"],
        'S' => [" ##", "#  ", " # ", "  #", "## "],
        'T' => ["###", " # ", " # ", " # ", " # "],
        'U' => ["# #", "# #", "# #", "# #", "###"],
        'V' => ["# #", "# #", "# #", "# #", " # "],
        'W' => ["#   #", "#   #", "# # #", "## ##", "#   #"],
        'X' => ["# #", "# #", " # ", "# #", "# #"],
        'Y' => ["# #", "# #", " # ", " # ", " # "],
        'Z' => ["###", "  #", " # ", "#  ", "###"],
        '0' => ["###", "# #", "# #", "# #", "###"],
        '1' => [" # ", "## ", " # ", " # ", "###"],
        '2' => ["## ", "  #", " # ", "#  ", "###"],
        '3' => ["## ", "  #", " # ", "  #", "## "],
        '4' => ["# #", "# #", "###", "  #", "  #"],
        '5' => ["###", "#  ", "## ", "  #", "## "],
        '6' => [" ##", "#  ", "###", "# #", "###"],
        '7' => ["###", "  #", " # ", " # ", " # "],
        '8' => ["###", "# #", "###", "# #", "###"],
        '9' => ["###", "# #", "###", "  #", "## "],
        ' ' => ["  ", "  ", "  ", "  ", "  "],
        _ => return None,
    })
}

/// How many styles `pixel_text` knows.
pub const PIXEL_STYLES: usize = 6;

/// Width in pixels of a line of pixel lettering: glyphs one pixel apart.
fn pixel_line_width(line: &str) -> usize {
    let widths: Vec<usize> = line.chars().filter_map(pixel_glyph).map(|g| g[0].len()).collect();
    widths.iter().sum::<usize>() + widths.len().saturating_sub(1)
}

/// Columns of a `TextGrid` that `pixel_text(lines, ..)` takes up, effects included.
pub fn pixel_cols(lines: &[&str]) -> f64 {
    (lines.iter().map(|l| pixel_line_width(l)).max().unwrap_or(0) + 1) as f64 / 2.0
}

/// Lines of text as pixel lettering for `TextGrid::art`, one blank pixel between lines, in
/// one of `PIXEL_STYLES` looks: 0 solid, 1 drop shadow, 2 italic, 3 scanlines, 4 lit from
/// the top, 5 an LCD with its unlit segments showing. Every style stays inside one extra
/// pixel to the right and below. Letters are in the highlight color.
pub fn pixel_text(lines: &[&str], style: usize) -> Vec<String> {
    let w = lines.iter().map(|l| pixel_line_width(l)).max().unwrap_or(0) + 1;
    let h = lines.len() * 6;
    // 0 nothing, 1 lit, 2 inside a glyph but unlit
    let mut cells = vec![vec![0u8; w]; h];
    for (n, line) in lines.iter().enumerate() {
        let mut x0 = 0;
        for glyph in line.chars().filter_map(pixel_glyph) {
            for (gy, row) in glyph.iter().enumerate() {
                let lean = usize::from(style % PIXEL_STYLES == 2 && gy < 2); // italic: the top leans right
                for (gx, bit) in row.chars().enumerate() {
                    let cell = &mut cells[n * 6 + gy][x0 + gx + lean];
                    *cell = if bit == '#' { 1 } else if glyph[0].trim().is_empty() { 0 } else { 2 };
                }
            }
            x0 += glyph[0].len() + 1;
        }
    }
    let mut out = vec![vec![' '; w]; h];
    for y in 0..h {
        let gy = y % 6; // the row inside the glyph
        for x in 0..w {
            if cells[y][x] == 1 {
                out[y][x] = match style % PIXEL_STYLES {
                    3 if gy % 2 == 1 => '&',
                    4 if gy >= 4 => '+',
                    4 if gy >= 2 => '&',
                    _ => '@',
                };
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            let shadow = x > 0 && y > 0 && cells[y - 1][x - 1] == 1 && cells[y][x] != 1;
            match style % PIXEL_STYLES {
                1 if shadow => out[y][x] = '.',
                5 if cells[y][x] == 2 && (x + y) % 2 == 0 => out[y][x] = '.', // faint, like a cheap watch
                _ => {}
            }
        }
    }
    out.into_iter().map(|row| row.into_iter().collect::<String>().trim_end().to_string()).collect()
}

/// A screen's look: its border style, line color and highlight color.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub border: String,
    pub lines: String,
    pub accent: String,
}

impl Default for Style {
    fn default() -> Self {
        Style { border: "line".into(), lines: "white".into(), accent: "white".into() }
    }
}

/// A rectangle in screen pixels. x1 and y1 are just outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    pub fn w(&self) -> i32 {
        self.x1 - self.x0
    }

    pub fn h(&self) -> i32 {
        self.y1 - self.y0
    }

    pub fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x0 + d, self.y0 + d, self.x1 - d, self.y1 - d)
    }

    /// Divide side by side ("row") or top to bottom ("column") by weight.
    pub fn split(&self, direction: &str, weights: &[f64]) -> Vec<Rect> {
        let row = direction == "row";
        let length = if row { self.w() } else { self.h() };
        let mut total: f64 = weights.iter().sum();
        if total == 0.0 {
            total = 1.0;
        }
        let (mut boxes, mut start, mut used) = (vec![], 0, 0.0);
        for (i, weight) in weights.iter().enumerate() {
            used += weight;
            let end = if i == weights.len() - 1 { length } else { round(length as f64 * used / total) as i32 };
            boxes.push(if row {
                Rect::new(self.x0 + start, self.y0, self.x0 + end, self.y1)
            } else {
                Rect::new(self.x0, self.y0 + start, self.x1, self.y0 + end)
            });
            start = end;
        }
        boxes
    }
}

/// A picture for one screen. Each pixel holds a color code for that screen.
///
/// Besides ink names, colors can be "accent" (the screen's highlight color) or "line"
/// (the color of the lines between widgets), both chosen in the dashboard.
#[derive(Clone)]
pub struct Canvas {
    pub panel: &'static Panel,
    pub style: Style,
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(panel: &'static Panel, style: Style) -> Canvas {
        let (width, height) = panel.size;
        Canvas { panel, style, width, height, pixels: vec![panel.code("black"); (width * height) as usize] }
    }

    pub fn color(&self, name: &str) -> u8 {
        let name = match name {
            "accent" => self.style.accent.as_str(),
            "line" => self.style.lines.as_str(),
            other => other,
        };
        self.panel.code(name) // inks the screen lacks fall back, e.g. orange to red
    }

    #[cfg(test)]
    pub fn get(&self, x: i32, y: i32) -> Option<u8> {
        (x >= 0 && y >= 0 && x < self.width && y < self.height).then(|| self.pixels[(y * self.width + x) as usize])
    }

    pub fn set(&mut self, x: i32, y: i32, code: u8) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            self.pixels[(y * self.width + x) as usize] = code;
        }
    }

    /// Fill from x0 to x1 on row y, both included.
    pub fn span(&mut self, x0: i32, x1: i32, y: i32, code: u8) {
        if y < 0 || y >= self.height {
            return;
        }
        let (a, b) = (x0.min(x1).max(0), x0.max(x1).min(self.width - 1));
        if a <= b {
            let row = (y * self.width) as usize;
            self.pixels[row + a as usize..=row + b as usize].fill(code);
        }
    }

    /// A filled rectangle; both corners are included.
    pub fn fill_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, code: u8) {
        for y in y0.min(y1)..=y0.max(y1) {
            self.span(x0, x1, y, code);
        }
    }

    pub fn outline_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, code: u8) {
        self.span(x0, x1, y0, code);
        self.span(x0, x1, y1, code);
        for y in y0.min(y1)..=y0.max(y1) {
            self.set(x0, y, code);
            self.set(x1, y, code);
        }
    }

    /// A one-pixel line between two points, both included.
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, code: u8) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.set(x, y, code);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Text with its top left at (x, y): the top of the font's ascent, not of the letters.
    pub fn text(&mut self, x: i32, y: i32, text: &str, size: u32, code: u8) {
        let baseline = y + font::metrics(size).ascent;
        self.text_at_baseline(x, baseline, text, size, code);
    }

    /// Text centered on (x, y), across and down.
    pub fn text_centered(&mut self, x: i32, y: i32, text: &str, size: u32, code: u8) {
        let m = font::metrics(size);
        let width = font::text_width(size, text);
        let left = x - round_half_up(width as f64 / 2.0) as i32;
        let middle = round_half_up((m.ascent + m.descent) as f64 / 2.0) as i32;
        self.text_at_baseline(left, y + middle, text, size, code);
    }

    fn text_at_baseline(&mut self, x: i32, baseline: i32, text: &str, size: u32, code: u8) {
        let mut pen = x;
        for c in text.chars() {
            let g = font::glyph(size, c);
            for &(dx, dy) in &g.pixels {
                self.set(pen + dx, baseline + dy, code);
            }
            pen += g.advance;
        }
    }

    /// An ellipse in the box from (x0, y0) to (x1, y1), both included: filled, and/or a
    /// ring `width` pixels thick.
    #[allow(clippy::too_many_arguments)]
    pub fn ellipse(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, fill: Option<u8>, outline: Option<u8>, width: i32) {
        if let Some(code) = fill {
            ellipse_spans(x0, y0, x1, y1, None, |a, b, y| self.span(a, b, y, code));
        }
        if let Some(code) = outline.filter(|o| Some(*o) != fill) {
            ellipse_spans(x0, y0, x1, y1, Some(width), |a, b, y| self.span(a, b, y, code));
        }
    }

    pub fn polygon(&mut self, points: &[(i32, i32)], code: u8) {
        fill_polygon(points, |x0, x1, y| self.span(x0, x1, y, code));
    }

    /// A filled rectangle with round corners; both corners of the box are included.
    pub fn rounded_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, radius: i32, code: u8) {
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        let mask = rounded_fill(w, h, radius);
        for y in 0..h {
            for x in 0..w {
                if mask[(y * w + x) as usize] {
                    self.set(x0 + x, y0 + y, code);
                }
            }
        }
    }

    /// Paste color codes (`w` wide) at (x, y), only where `mask` is set, if there is one.
    pub fn paste(&mut self, codes: &[u8], w: i32, x: i32, y: i32, mask: Option<&[bool]>) {
        let h = if w > 0 { codes.len() as i32 / w } else { 0 };
        for j in 0..h {
            for i in 0..w {
                let k = (j * w + i) as usize;
                if mask.is_none_or(|m| m[k]) {
                    self.set(x + i, y + j, codes[k]);
                }
            }
        }
    }

    pub fn paste_photo(&mut self, photo: &RgbImage, x: i32, y: i32, mask: Option<&[bool]>) {
        let codes = dither(photo, self.panel);
        self.paste(&codes, photo.width() as i32, x, y, mask);
    }

    /// Copy a box from another canvas of the same size.
    pub fn copy_from(&mut self, other: &Canvas, b: Rect) {
        let (x0, x1) = (b.x0.max(0), b.x1.min(self.width));
        for y in b.y0.max(0)..b.y1.min(self.height) {
            if x0 < x1 {
                let row = (y * self.width) as usize;
                self.pixels[row + x0 as usize..row + x1 as usize]
                    .copy_from_slice(&other.pixels[row + x0 as usize..row + x1 as usize]);
            }
        }
    }

    /// An RGB picture of roughly what the screen will show.
    pub fn preview(&self) -> RgbImage {
        let mut palette = [[0u8; 3]; 256];
        for name in &self.panel.order {
            palette[self.panel.code(name) as usize] = self.panel.shown(name);
        }
        let mut out = RgbImage::new(self.width as u32, self.height as u32);
        for (pixel, &code) in out.pixels_mut().zip(&self.pixels) {
            pixel.0 = palette[code as usize];
        }
        out
    }
}

// ---------- shapes ----------
//
// Every shape here works the same way: a pixel is in if its center is in. Pixel (x, y)
// covers the square from (x, y) to (x + 1, y + 1), so its center is at (x + 0.5, y + 0.5).

/// The pixels on one row whose centers fall between `left` and `right`, as (first, last).
fn centers_between(left: f64, right: f64) -> Option<(i32, i32)> {
    let (first, last) = ((left - 0.5).ceil() as i32, (right - 0.5).floor() as i32);
    (first <= last).then_some((first, last))
}

/// How far an ellipse reaches left and right of its center on the row through `y`
/// (`y` measured from the center), or None when the row misses it.
fn ellipse_reach(rx: f64, ry: f64, y: f64) -> Option<f64> {
    if rx <= 0.0 || ry <= 0.0 || y.abs() > ry {
        return None;
    }
    Some(rx * (1.0 - (y / ry).powi(2)).sqrt())
}

/// Rows of an ellipse filling the box from (x0, y0) to (x1, y1), both included, passed
/// to `span` as (first x, last x, y). Filled when `width` is None, otherwise a ring that
/// many pixels thick.
pub fn ellipse_spans(x0: i32, y0: i32, x1: i32, y1: i32, width: Option<i32>, mut span: impl FnMut(i32, i32, i32)) {
    if x1 < x0 || y1 < y0 {
        return;
    }
    let (rx, ry) = ((x1 - x0 + 1) as f64 / 2.0, (y1 - y0 + 1) as f64 / 2.0);
    let (cx, cy) = (x0 as f64 + rx, y0 as f64 + ry);
    let ring = width.map(|w| w.max(1) as f64);
    for y in y0..=y1 {
        let dy = y as f64 + 0.5 - cy;
        let Some(outer) = ellipse_reach(rx, ry, dy).and_then(|r| centers_between(cx - r, cx + r)) else {
            continue;
        };
        let hole = ring.and_then(|w| ellipse_reach(rx - w, ry - w, dy)).and_then(|r| centers_between(cx - r, cx + r));
        match (ring, hole) {
            (Some(_), Some((a, b))) => {
                if a > outer.0 {
                    span(outer.0, a - 1, y);
                }
                if b < outer.1 {
                    span(b + 1, outer.1, y);
                }
            }
            _ => span(outer.0, outer.1, y),
        }
    }
}

/// Rows of a filled polygon whose corners are pixel centers, passed to `span` as
/// (first x, last x, y). The edges themselves are included, so thin tips don't vanish.
pub fn fill_polygon(points: &[(i32, i32)], mut span: impl FnMut(i32, i32, i32)) {
    let n = points.len();
    if n == 0 {
        return;
    }
    let low = points.iter().map(|p| p.1).min().unwrap_or(0);
    let high = points.iter().map(|p| p.1).max().unwrap_or(0);
    let edges: Vec<((i32, i32), (i32, i32))> = (0..n).map(|i| (points[i], points[(i + 1) % n])).collect();
    for y in low..=high {
        // Inside: between pairs of crossings, counting an edge for the rows from its
        // top end down to just before its bottom end, so shared corners count once.
        let mut crossings: Vec<f64> = edges
            .iter()
            .filter(|(a, b)| a.1 != b.1 && (a.1.min(b.1)..a.1.max(b.1)).contains(&y))
            .map(|(a, b)| a.0 as f64 + (y - a.1) as f64 * (b.0 - a.0) as f64 / (b.1 - a.1) as f64)
            .collect();
        crossings.sort_by(f64::total_cmp);
        for pair in crossings.chunks_exact(2) {
            let (first, last) = (pair[0].ceil() as i32, pair[1].floor() as i32);
            if first <= last {
                span(first, last, y);
            }
        }
        // On an edge: the pixels each edge passes through on this row.
        for &(a, b) in &edges {
            if y < a.1.min(b.1) || y > a.1.max(b.1) {
                continue;
            }
            if a.1 == b.1 {
                span(a.0.min(b.0), a.0.max(b.0), y);
                continue;
            }
            let at = |y: f64| a.0 as f64 + (y - a.1 as f64) * (b.0 - a.0) as f64 / (b.1 - a.1) as f64;
            let (top, bottom) = ((y as f64 - 0.5).max(a.1.min(b.1) as f64), (y as f64 + 0.5).min(a.1.max(b.1) as f64));
            let (p, q) = (at(top), at(bottom));
            // Pixel x runs from x - 0.5 to x + 0.5 here, since the corners are pixel centers.
            let first = (p.min(q) + 0.5).floor() as i32;
            span(first, ((p.max(q) + 0.5).ceil() as i32 - 1).max(first), y);
        }
    }
}

/// A `w` x `h` mask that's true inside a rectangle with corners rounded to `radius`.
fn rounded_fill(w: i32, h: i32, radius: i32) -> Vec<bool> {
    let (w, h) = (w.max(0), h.max(0));
    let r = (radius.max(0) as f64).min(w as f64 / 2.0).min(h as f64 / 2.0);
    let mut mask = vec![true; (w * h) as usize];
    for y in 0..h {
        // Distance from the pixel center into the nearest corner's square, per axis.
        let py = y as f64 + 0.5;
        let dy = (r - py).max(py - (h as f64 - r)).max(0.0);
        if dy == 0.0 {
            continue;
        }
        for x in 0..w {
            let px = x as f64 + 0.5;
            let dx = (r - px).max(px - (w as f64 - r)).max(0.0);
            if dx * dx + dy * dy > r * r {
                mask[(y * w + x) as usize] = false;
            }
        }
    }
    mask
}

/// The mask photos get: rounded corners, the radius kept to half the short side.
pub fn rounded_mask(w: i32, h: i32, radius: i32) -> Vec<bool> {
    rounded_fill(w, h, radius.min(w.min(h) / 2))
}

// ---------- photos ----------

/// How bright a pixel looks, 0 to 255: green counts most, blue least.
fn brightness(p: &[f32]) -> f32 {
    0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2]
}

/// RGB picture -> color codes, mixing the screen's few inks into dots.
///
/// First the picture is made to suit the inks: its tones are stretched so the darkest
/// and lightest bits become black and white, then its colors and contrast are pushed a
/// little, because e-paper inks are dull next to a monitor. Then error diffusion: each
/// pixel gets the nearest ink, and what that got wrong is handed on to the neighbors
/// still to come (Floyd and Steinberg's 7/16, 3/16, 5/16 and 1/16), going left to right
/// on one row and right to left on the next so the dots don't all lean one way.
pub fn dither(photo: &RgbImage, panel: &Panel) -> Vec<u8> {
    let (w, h) = (photo.width() as usize, photo.height() as usize);
    let mut pixels: Vec<f32> = photo.as_raw().iter().map(|&v| v as f32).collect();
    if w == 0 || h == 0 {
        return vec![];
    }
    // Tones: the darkest and lightest 0.5% of pixels end up at black and white.
    let mut levels: Vec<f32> = pixels.chunks_exact(3).map(brightness).collect();
    let skip = levels.len() / 200;
    let (_, dark, _) = levels.select_nth_unstable_by(skip, f32::total_cmp);
    let dark = *dark;
    let top = levels.len() - 1 - skip;
    let (_, light, _) = levels.select_nth_unstable_by(top, f32::total_cmp);
    let light = *light;
    let stretch = if light - dark > 8.0 { 255.0 / (light - dark) } else { 1.0 };
    let shift = if light - dark > 8.0 { dark } else { 0.0 };
    let mut total = 0.0;
    for p in pixels.chunks_exact_mut(3) {
        for v in p.iter_mut() {
            *v = ((*v - shift) * stretch).clamp(0.0, 255.0);
        }
        // Colors: a third further from the gray of the same brightness.
        let gray = brightness(p);
        for v in p.iter_mut() {
            *v = (gray + (*v - gray) * 1.35).clamp(0.0, 255.0);
        }
        total += brightness(p);
    }
    // Contrast: a little further from the picture's average brightness.
    let mean = total / (w * h) as f32;
    for v in pixels.iter_mut() {
        *v = (mean + (*v - mean) * 1.08).clamp(0.0, 255.0);
    }

    let inks: Vec<[f32; 3]> = panel.order.iter().map(|name| panel.mixed(name).map(f32::from)).collect();
    let codes: Vec<u8> = panel.order.iter().map(|name| panel.code(name)).collect();
    let nearest = |c: [f32; 3]| -> usize {
        let distance = |ink: &[f32; 3]| (0..3).map(|i| (c[i] - ink[i]).powi(2)).sum::<f32>();
        (0..inks.len()).min_by(|&a, &b| distance(&inks[a]).total_cmp(&distance(&inks[b]))).unwrap_or(0)
    };
    let mut out = vec![0u8; w * h];
    // Errors waiting for this row and the next, with a spare column at each end.
    let mut here = vec![[0f32; 3]; w + 2];
    let mut next = vec![[0f32; 3]; w + 2];
    for y in 0..h {
        let backwards = y % 2 == 1;
        for i in 0..w {
            let x = if backwards { w - 1 - i } else { i };
            let k = y * w + x;
            let mut want = [0f32; 3];
            for c in 0..3 {
                want[c] = (pixels[k * 3 + c] + here[x + 1][c]).clamp(0.0, 255.0);
            }
            let ink = nearest(want);
            out[k] = codes[ink];
            let (ahead, behind) = if backwards { (x, x + 2) } else { (x + 2, x) };
            for c in 0..3 {
                let e = want[c] - inks[ink][c];
                here[ahead][c] += e * 7.0 / 16.0;
                next[behind][c] += e * 3.0 / 16.0;
                next[x + 1][c] += e * 5.0 / 16.0;
                next[ahead][c] += e / 16.0;
            }
        }
        std::mem::swap(&mut here, &mut next);
        next.iter_mut().for_each(|e| *e = [0.0; 3]);
    }
    out
}

/// The Catmull-Rom cubic: 1 at 0, 0 at the other whole numbers, smooth in between, and
/// nothing past 2. Sharper than a straight blend, without much of a halo.
fn cubic(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

/// For each of `count` new pixels along one side, which old pixels it's made of and how
/// much of each: (first old pixel, weights). The new pixels span `from` to `to` in old
/// pixels. Shrinking widens the cubic so every old pixel counts.
fn taps(old: usize, from: f64, to: f64, count: usize) -> Vec<(usize, Vec<f32>)> {
    let step = (to - from) / count as f64;
    let widen = step.abs().max(1.0);
    (0..count)
        .map(|i| {
            let center = from + (i as f64 + 0.5) * step;
            let first = ((center - 2.0 * widen).floor().max(0.0) as usize).min(old - 1);
            let end = ((center + 2.0 * widen).ceil().max(0.0) as usize).clamp(first + 1, old);
            let mut weights: Vec<f32> =
                (first..end).map(|j| cubic((j as f64 + 0.5 - center) / widen) as f32).collect();
            let sum: f32 = weights.iter().sum();
            if sum.abs() > 1e-6 {
                weights.iter_mut().for_each(|v| *v /= sum);
            } else {
                // Too far outside the photo to weigh anything: copy the nearest edge pixel.
                weights.iter_mut().for_each(|v| *v = 0.0);
                weights[0] = 1.0;
            }
            (first, weights)
        })
        .collect()
}

/// Resize the part of `photo` inside `area` (left, top, right, bottom, in pixels;
/// fractions allowed) to `w` x `h`. Across first, then down.
pub fn resize(photo: &RgbImage, w: u32, h: u32, area: (f64, f64, f64, f64)) -> RgbImage {
    let (old_w, old_h) = (photo.width() as usize, photo.height() as usize);
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    if old_w == 0 || old_h == 0 {
        return RgbImage::new(w as u32, h as u32);
    }
    let across = taps(old_w, area.0, area.2, w);
    let down = taps(old_h, area.1, area.3, h);
    // Only the rows going down will read need going across.
    let top = down.iter().map(|t| t.0).min().unwrap_or(0);
    let bottom = down.iter().map(|t| t.0 + t.1.len()).max().unwrap_or(old_h);
    let src = photo.as_raw();
    let mut middle = vec![0f32; w * (bottom - top) * 3];
    for y in top..bottom {
        for (x, (first, weights)) in across.iter().enumerate() {
            for c in 0..3 {
                let sum: f32 = weights.iter().enumerate().map(|(j, wt)| src[(y * old_w + first + j) * 3 + c] as f32 * wt).sum();
                middle[((y - top) * w + x) * 3 + c] = sum;
            }
        }
    }
    let mut out = RgbImage::new(w as u32, h as u32);
    for (y, (first, weights)) in down.iter().enumerate() {
        for x in 0..w {
            let mut rgb = [0u8; 3];
            for (c, v) in rgb.iter_mut().enumerate() {
                let sum: f32 =
                    weights.iter().enumerate().map(|(j, wt)| middle[((first - top + j) * w + x) * 3 + c] * wt).sum();
                *v = sum.round().clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(x as u32, y as u32, image::Rgb(rgb));
        }
    }
    out
}

/// Scale a photo to cover `w` x `h` completely, cutting off what doesn't fit. `focus`
/// says which part to keep: (0.5, 0.5) keeps the middle, (0.5, 0.0) the top.
pub fn cover(photo: &RgbImage, w: i32, h: i32, focus: (f64, f64)) -> RgbImage {
    let (pw, ph) = (photo.width() as f64, photo.height() as f64);
    let (w, h) = (w.max(1), h.max(1));
    // The biggest piece of the photo that has the box's shape.
    let scale = (pw / w as f64).min(ph / h as f64);
    let (cut_w, cut_h) = (w as f64 * scale, h as f64 * scale);
    let (left, top) = ((pw - cut_w) * focus.0, (ph - cut_h) * focus.1);
    resize(photo, w as u32, h as u32, (left, top, left + cut_w, top + cut_h))
}

/// Scale a photo to fit inside a box without cropping. Returns (photo, x, y, mask).
pub fn contain(photo: &RgbImage, b: Rect, radius: i32) -> (RgbImage, i32, i32, Vec<bool>) {
    let (pw, ph) = (photo.width() as f64, photo.height() as f64);
    let scale = (b.w() as f64 / pw).min(b.h() as f64 / ph);
    let (w, h) = ((round(pw * scale) as i32).max(1), (round(ph * scale) as i32).max(1));
    let fitted = resize(photo, w as u32, h as u32, (0.0, 0.0, pw, ph));
    let (x, y) = (b.x0 + (b.w() - w).div_euclid(2), b.y0 + (b.h() - h).div_euclid(2));
    (fitted, x, y, rounded_mask(w, h, radius))
}

// ---------- text on a grid ----------

/// Monospaced text on a grid of cells, like a 1980s terminal but slower to refresh.
/// Columns and rows can be fractions.
///
/// The grid lines up with the lines around the widget, which run along the edges of its
/// box: the left line through column 1.5, the right one through column `right_line`, the
/// top one through the middle of row 0 and the bottom one through row `bottom`.
/// Write inside columns 3 .. `right()`, and rows from about 1.2 to `bottom` - 1.
#[derive(Clone, Copy, Debug)]
pub struct TextGrid {
    pub size: &'static str,
    pub cw: f64,
    pub ch: f64,
    pub font_size: u32,
    pub x: f64,
    pub y: f64,
    pub span_x: f64,
    pub span_y: f64,
    pub cols: i64,
    pub rows: i64,
    pub right_line: f64,
    pub bottom: f64,
}

impl TextGrid {
    pub fn new(rect: Rect, size: &str) -> TextGrid {
        let (size, (cw, ch, font_size)) = text_size(size).unwrap_or(TEXT_SIZES[0]);
        let (cw, ch) = (cw as f64, ch as f64);
        let (left, top, right, bottom) = (rect.x0 as f64, rect.y0 as f64, (rect.x1 - 1) as f64, (rect.y1 - 1) as f64);
        let span_x = ((right - left) / cw + 3.0).max(0.0);
        let span_y = ((bottom - top) / ch + 1.0).max(0.0);
        TextGrid {
            size,
            cw,
            ch,
            font_size,
            x: left - 1.5 * cw,
            y: top - ch / 2.0,
            span_x,
            span_y,
            cols: span_x as i64,
            rows: span_y as i64,
            right_line: span_x - 1.5,
            bottom: span_y - 1.0,
        }
    }

    /// Where text should end on the right (a column, maybe a fraction).
    pub fn right(&self) -> f64 {
        self.span_x - 3.0
    }

    pub fn at(&self, col: f64, row: f64) -> (i32, i32) {
        (round(self.x + col * self.cw) as i32, round(self.y + row * self.ch) as i32)
    }

    /// The column where something `width` columns wide starts, to be centered.
    pub fn center_col(&self, width: f64) -> f64 {
        (self.span_x - width) / 2.0
    }

    pub fn put(&self, canvas: &mut Canvas, col: f64, row: f64, text: &str, color: &str) {
        let (x, y) = self.at(col, row);
        let code = canvas.color(color);
        let (cw, ch) = (self.cw as i32, self.ch as i32);
        for (i, c) in text.chars().enumerate() {
            let left = x + i as i32 * cw;
            if c == '█' {
                // solid cells, so big digits have no seams
                canvas.fill_rect(left, y, left + cw - 1, y + ch - 1, code);
            } else if c != ' ' {
                canvas.text(left, y - 1, &c.to_string(), self.font_size, code);
            }
        }
    }

    /// Write text so it ends just before end_col.
    pub fn put_right(&self, canvas: &mut Canvas, end_col: f64, row: f64, text: &str, color: &str) {
        self.put(canvas, end_col - text.chars().count() as f64, row, text, color);
    }

    pub fn put_center(&self, canvas: &mut Canvas, row: f64, text: &str, color: &str) {
        self.put(canvas, self.center_col(text.chars().count() as f64), row, text, color);
    }

    pub fn hline(&self, canvas: &mut Canvas, row: f64, col0: f64, col1: Option<f64>, color: &str) {
        let (x0, y) = self.at(col0, row);
        let (x1, _) = self.at(col1.unwrap_or(self.right()), row);
        let code = canvas.color(color);
        canvas.span(x0, x1, y, code);
    }

    pub fn label(&self, canvas: &mut Canvas, col: f64, row: f64, text: &str, color: &str, bracket: &str) {
        let (x, y) = self.at(col, row);
        let len = text.chars().count() as f64;
        let black = canvas.color("black");
        canvas.fill_rect(x, y, x + ((len + 4.0) * self.cw) as i32, y + self.ch as i32 - 1, black);
        self.put(canvas, col, row, "[", bracket);
        self.put(canvas, col + 2.0, row, text, color);
        self.put(canvas, col + 3.0 + len, row, "]", bracket);
    }

    /// Pixel art written in characters, with its top left corner at (col, row).
    ///
    /// Each character is a square pixel half a cell wide and a quarter of a cell tall, so
    /// art 24 characters wide and 20 lines tall covers 12 columns and 5 rows. Shades are
    /// drawn as even patterns of dots, which e-paper shows as lighter tones.
    pub fn art(&self, canvas: &mut Canvas, col: f64, row: f64, lines: &[&str]) {
        let (x0, y0) = self.at(col, row);
        let (w, h) = (self.cw / 2.0, self.ch / 4.0);
        let mut dots: Vec<(u8, i32, i32)> = vec![];
        for (j, line) in lines.iter().enumerate() {
            for (i, c) in line.chars().enumerate() {
                let Some((color, shade)) = art_legend(c) else { continue };
                let code = canvas.color(color);
                let (left, right) = (round(x0 as f64 + i as f64 * w) as i32, round(x0 as f64 + (i + 1) as f64 * w) as i32);
                let (top, bottom) = (round(y0 as f64 + j as f64 * h) as i32, round(y0 as f64 + (j + 1) as f64 * h) as i32);
                if shade >= 4 {
                    canvas.fill_rect(left, top, right - 1, bottom - 1, code);
                    continue;
                }
                for y in top..bottom {
                    for x in left..right {
                        if inked(shade, x, y) {
                            dots.push((code, x, y));
                        }
                    }
                }
            }
        }
        for (code, x, y) in dots {
            canvas.set(x, y, code);
        }
    }

    /// Block digits, 5 rows tall. Returns the column just after them.
    pub fn big(&self, canvas: &mut Canvas, mut col: f64, row: f64, text: &str, color: &str) -> f64 {
        for c in text.chars() {
            let Some(pattern) = big_digit(c) else { continue };
            for (i, line) in pattern.iter().enumerate() {
                self.put(canvas, col, row + i as f64, line, color);
            }
            col += pattern[0].chars().count() as f64 + 1.0;
        }
        col
    }
}

/// Whether the dot at screen pixel (x, y) is inked in a shade from 1 to 3. E-paper has no
/// gray, so dots fake it, the way newspapers have since the 1880s. The patterns line up
/// across the whole screen, so neighboring pixels of one shade join seamlessly.
pub fn inked(shade: u8, x: i32, y: i32) -> bool {
    match shade {
        3 => x % 2 == 0 || y % 2 == 0,
        2 => (x + y) % 2 == 0,
        _ => x % 2 == 0 && y % 2 == 0,
    }
}

/// Split text into lines no wider than width, keeping the writer's line breaks.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = vec![];
    let paragraphs = crate::quirks::splitlines(text);
    let paragraphs = if paragraphs.is_empty() { vec![String::new()] } else { paragraphs };
    for paragraph in paragraphs {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let mut word: Vec<char> = word.chars().collect();
            while word.len() > width {
                // very long words get broken
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                lines.push(word[..width].iter().collect());
                word.drain(..width);
            }
            let word: String = word.into_iter().collect();
            if line.is_empty() {
                line = word;
            } else if line.chars().count() + 1 + word.chars().count() <= width {
                line.push(' ');
                line.push_str(&word);
            } else {
                lines.push(std::mem::replace(&mut line, word));
            }
        }
        lines.push(line);
    }
    lines
}

// ---------- lines and labels ----------

/// A line of a layout: "h" lines run across at y = at, from x = start to x = end; "v"
/// lines run down. All are boundaries between pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub across: bool,
    pub at: i32,
    pub start: i32,
    pub end: i32,
}

/// The lines around and between the widgets of a layout: one line wherever two meet.
pub fn pane_lines(canvas: &mut Canvas, node: &Value, b: Rect, border: &str) {
    if !BORDERS.contains(&border) || border == "none" {
        return;
    }
    let (code, black) = (canvas.color("line"), canvas.color("black"));
    let lines = line_segments(node, b);
    // a line `at` a boundary covers pixels at-1 and at
    let rect = |canvas: &mut Canvas, s: &Segment, start: i32, end: i32, grow: i32, color: u8| {
        if s.across {
            canvas.fill_rect(start - 1 - grow, s.at - 1 - grow, end + grow, s.at + grow, color);
        } else {
            canvas.fill_rect(s.at - 1 - grow, start - 1 - grow, s.at + grow, end + grow, color);
        }
    };
    match border {
        "line" => lines.iter().for_each(|s| rect(canvas, s, s.start, s.end, 0, code)),
        "double" => {
            // thick lines with their middles taken out, so the joins come out right
            lines.iter().for_each(|s| rect(canvas, s, s.start, s.end, 1, code));
            lines.iter().for_each(|s| rect(canvas, s, s.start, s.end, 0, black));
        }
        "dashed" => {
            for s in &lines {
                let length = (s.end - s.start) as f64;
                let count = (round(length / 10.0) as i32).max(1);
                for i in 0..count {
                    let a = s.start + round(i as f64 * length / count as f64) as i32;
                    let b = s.start + round((i as f64 + 0.6) * length / count as f64) as i32;
                    rect(canvas, s, a, b, 0, code);
                }
                rect(canvas, s, s.end - 1, s.end, 0, code);
            }
        }
        _ => {
            // ascii: + at the corners, - and | along the lines
            let (cw, ch, size) = ASCII_BORDER;
            let mut corners = vec![];
            for s in &lines {
                let step = if s.across { cw } else { ch - 2 } as f64;
                let count = (round((s.end - s.start) as f64 / step) as i32).max(1);
                for i in 1..count {
                    let along = s.start as f64 + (s.end - s.start) as f64 * i as f64 / count as f64;
                    if s.across {
                        glyph(canvas, '-', along, s.at as f64, size, code);
                    } else {
                        glyph(canvas, '|', s.at as f64, along, size, code);
                    }
                }
                let ends = if s.across { [(s.start, s.at), (s.end, s.at)] } else { [(s.at, s.start), (s.at, s.end)] };
                for corner in ends {
                    if !corners.contains(&corner) {
                        corners.push(corner);
                    }
                }
            }
            for (x, y) in corners {
                glyph(canvas, '+', x as f64, y as f64, size, code);
            }
        }
    }
}

pub fn line_segments(node: &Value, b: Rect) -> Vec<Segment> {
    let (left, top, right, bottom) = (b.x0 + 1, b.y0 + 1, b.x1 - 1, b.y1 - 1);
    let mut found = vec![
        Segment { across: true, at: top, start: left, end: right },
        Segment { across: true, at: bottom, start: left, end: right },
        Segment { across: false, at: left, start: top, end: bottom },
        Segment { across: false, at: right, start: top, end: bottom },
    ];
    fn walk(node: &Value, b: Rect, edges: (i32, i32, i32, i32), found: &mut Vec<Segment>) {
        let Some(split) = node.get("split").and_then(Value::as_str) else { return };
        let (left, top, right, bottom) = edges;
        let parts = b.split(split, &sizes(node));
        let across = split == "row";
        let children = node.get("children").and_then(Value::as_array).cloned().unwrap_or_default();
        for (i, (child, part)) in children.iter().zip(&parts).enumerate() {
            let last = i == parts.len() - 1;
            if across {
                let start = if i == 0 { left } else { parts[i - 1].x1 };
                let end = if last { right } else { part.x1 };
                if !last {
                    found.push(Segment { across: false, at: part.x1, start: top, end: bottom });
                }
                walk(child, *part, (start, top, end, bottom), found);
            } else {
                let start = if i == 0 { top } else { parts[i - 1].y1 };
                let end = if last { bottom } else { part.y1 };
                if !last {
                    found.push(Segment { across: true, at: part.y1, start: left, end: right });
                }
                walk(child, *part, (left, start, right, end), found);
            }
        }
    }
    walk(node, b, (left, top, right, bottom), &mut found);
    found
}

/// The weights of a split node.
pub fn sizes(node: &Value) -> Vec<f64> {
    node.get("sizes").and_then(Value::as_array).map(|s| s.iter().map(|v| v.as_f64().unwrap_or(1.0)).collect()).unwrap_or_default()
}

/// Draw one character with the middle of its ink at (x, y).
fn glyph(canvas: &mut Canvas, c: char, x: f64, y: f64, size: u32, code: u8) {
    let g = font::glyph(size, c);
    let ascent = font::metrics(size).ascent;
    let Some((l, t, r, b)) = g.ink_box() else { return };
    let (dx, dy) = ((l + r) as f64 / 2.0, (t + ascent + b + ascent) as f64 / 2.0);
    canvas.text(round(x - dx) as i32, round(y - dy) as i32, &c.to_string(), size, code);
}

/// [ LABELS ] sitting on the lines. Ones that would overlap an earlier label are left out.
#[derive(Default)]
pub struct Labels {
    taken: Vec<(i32, i32, i32, i32)>,
}

impl Labels {
    #[allow(clippy::too_many_arguments)]
    fn add(&mut self, canvas: &mut Canvas, grid: &TextGrid, col: f64, row: f64, text: &str, color: &str, bracket: &str) {
        let (x0, y0) = grid.at(col, row);
        let x1 = x0 + (text.chars().count() as i32 + 4) * grid.cw as i32;
        let ch = grid.ch as i32;
        if self.taken.iter().any(|b| x0 < b.2 + 8 && b.0 < x1 + 8 && y0 < b.3 && b.1 < y0 + ch) {
            return;
        }
        self.taken.push((x0, y0, x1, y0 + ch));
        grid.label(canvas, col, row, text, color, bracket);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        b: Rect,
        size: &str,
        title: &str,
        right: &str,
        color: &str,
        footer: &str,
        parts: &[&str],
    ) {
        let grid = TextGrid::new(b, size);
        if grid.cols < 9 || grid.rows < 3 {
            return;
        }
        let title: String = title.to_uppercase().chars().take((grid.cols - 9).max(0) as usize).collect();
        let tlen = title.chars().count() as f64;
        if !title.is_empty() && parts.contains(&"title") {
            self.add(canvas, &grid, 3.0, 0.0, &title, "accent", color);
        }
        let right = right.to_uppercase();
        let rlen = right.chars().count() as f64;
        if !right.is_empty() && parts.contains(&"right") && tlen + rlen + 15.0 <= grid.span_x {
            self.add(canvas, &grid, grid.right() - 4.0 - rlen, 0.0, &right, "white", color);
        }
        let footer = footer.to_uppercase();
        let flen = footer.chars().count() as f64;
        if !footer.is_empty() && parts.contains(&"footer") && flen + 9.0 <= grid.span_x {
            self.add(canvas, &grid, grid.center_col(flen + 4.0), grid.bottom, &footer, "white", color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every style stays inside the room `pixel_cols` and the six rows per line promise,
    /// because the weather widget puts text right below and next to it.
    #[test]
    fn pixel_lettering_stays_in_its_box() {
        for lines in [vec!["WED NOV 25"], vec!["SAT", "DEC 5"], vec!["MON 31"]] {
            let cols = pixel_cols(&lines);
            for style in 0..PIXEL_STYLES {
                let art = pixel_text(&lines, style);
                assert_eq!(art.len(), lines.len() * 6);
                assert!(art.iter().all(|row| row.chars().count() as f64 <= cols * 2.0), "{lines:?} style {style}");
                assert!(art.iter().flat_map(|row| row.chars()).all(|c| c == ' ' || art_legend(c).is_some()));
            }
        }
        assert_eq!(pixel_text(&["HI"], 0)[0], "@ @ @@@"); // the top row of H and I, a pixel apart
    }

    fn pixels(draw: impl FnOnce(&mut dyn FnMut(i32, i32, i32))) -> std::collections::BTreeSet<(i32, i32)> {
        let mut on = std::collections::BTreeSet::new();
        draw(&mut |x0, x1, y| on.extend((x0..=x1).map(|x| (x, y))));
        on
    }

    #[test]
    fn ellipses_fill_their_box_evenly() {
        let disc = pixels(|s| ellipse_spans(10, 20, 19, 29, None, s));
        assert!(disc.iter().all(|&(x, y)| (10..=19).contains(&x) && (20..=29).contains(&y)));
        for &(x, y) in &disc {
            assert!(disc.contains(&(29 - x, y)) && disc.contains(&(x, 49 - y)), "mirrored both ways");
        }
        assert!(disc.contains(&(10, 24)) && disc.contains(&(14, 20)), "it reaches every side");
        assert!(!disc.contains(&(10, 20)), "but not the corners");
        let ring = pixels(|s| ellipse_spans(0, 0, 39, 39, Some(3), s));
        assert!(ring.contains(&(0, 19)) && ring.contains(&(2, 19)) && !ring.contains(&(3, 19)) && !ring.contains(&(19, 19)));
        assert_eq!(pixels(|s| ellipse_spans(5, 5, 5, 5, None, s)).len(), 1, "a 1 x 1 ellipse is a dot");
    }

    #[test]
    fn polygons_include_their_corners_and_edges() {
        // the markets arrow: a triangle 9 wide and 5 tall
        let up = pixels(|s| fill_polygon(&[(0, 4), (8, 4), (4, 0)], s));
        assert!(up.contains(&(4, 0)) && up.contains(&(0, 4)) && up.contains(&(8, 4)) && up.contains(&(4, 2)));
        assert!(!up.contains(&(0, 0)) && !up.contains(&(8, 0)) && !up.contains(&(4, 5)));
        let rows: Vec<usize> = (0..=4).map(|y| up.iter().filter(|p| p.1 == y).count()).collect();
        assert!(rows.windows(2).all(|w| w[0] <= w[1]), "wider toward the base: {rows:?}");
        assert_eq!(pixels(|s| fill_polygon(&[(3, 3)], s)).len(), 1);
    }

    #[test]
    fn rounded_corners_cut_only_the_corners() {
        let (w, h) = (40, 30);
        let mask = rounded_mask(w, h, 8);
        let at = |x: i32, y: i32| mask[(y * w + x) as usize];
        assert!(!at(0, 0) && !at(w - 1, 0) && !at(0, h - 1) && !at(w - 1, h - 1));
        assert!(at(8, 0) && at(0, 8) && at(w / 2, h / 2) && at(w - 9, h - 1));
        assert!(rounded_mask(5, 5, 0).iter().all(|&m| m));
    }

    #[test]
    fn resizing_keeps_flat_colors_flat_and_lands_edges_in_place() {
        let mut photo = RgbImage::from_pixel(300, 200, image::Rgb([200, 40, 90]));
        assert!(resize(&photo, 37, 23, (0.0, 0.0, 300.0, 200.0)).pixels().all(|p| p.0 == [200, 40, 90]));
        for y in 0..200 {
            for x in 150..300 {
                photo.put_pixel(x, y, image::Rgb([0, 0, 0]));
            }
        }
        let small = resize(&photo, 30, 20, (0.0, 0.0, 300.0, 200.0));
        assert_eq!(small.get_pixel(2, 10).0, [200, 40, 90]);
        assert_eq!(small.get_pixel(27, 10).0, [0, 0, 0]);
        let right_half = cover(&photo, 10, 20, (1.0, 0.5));
        assert!(right_half.pixels().all(|p| p.0 == [0, 0, 0]), "covering a tall box from the right keeps only black");
    }

    #[test]
    fn dithering_uses_the_inks_it_should() {
        let panel = crate::panels::get_panel("waveshare_7in3e");
        let codes = |rgb: [u8; 3]| dither(&RgbImage::from_pixel(60, 40, image::Rgb(rgb)), panel);
        assert!(codes([0, 0, 0]).iter().all(|&c| c == panel.code("black")));
        assert!(codes([255, 255, 255]).iter().all(|&c| c == panel.code("white")));
        // Gray has no ink of its own: it comes out as a mix of dots that averages back to it.
        let gray = codes([128, 128, 128]);
        let ink = |code: u8| panel.order.iter().find(|n| panel.code(n) == code).map(|n| panel.mixed(n)).unwrap();
        let average = (0..3).map(|c| gray.iter().map(|&g| ink(g)[c] as f64).sum::<f64>() / gray.len() as f64);
        assert!(average.clone().all(|v| (v - 128.0).abs() < 16.0), "{:?}", average.collect::<Vec<_>>());
        assert!(gray.iter().any(|&g| g != gray[0]), "more than one ink");
        let mut half = RgbImage::from_pixel(60, 40, image::Rgb([255, 255, 255]));
        for y in 0..40 {
            for x in 0..30 {
                half.put_pixel(x, y, image::Rgb([0, 0, 0]));
            }
        }
        let out = dither(&half, panel);
        assert!(out[..30].iter().all(|&c| c == panel.code("black")) && out[30..60].iter().all(|&c| c == panel.code("white")));
    }
}
