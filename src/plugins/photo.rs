// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! A photo from your folders, shown whole on a card. New photos come first.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbImage};
use serde_json::{Map, Value, json};

use super::Context;
use crate::Error;
use crate::quirks;
use crate::render::{GAP, contain, cover, ellipse_spans, fill_polygon, rounded_mask};

pub const NAME: &str = "Photo";
pub const DESCRIPTION: &str = "Your photos, one per update. New ones appear first.";
const RADIUS: i32 = 6; // rounded corners on photos and cards
const TYPES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "bmp", "heic"];
pub const MAX_FILES: usize = 20_000; // stop looking after this many, so a folder set to / doesn't spend all afternoon in /usr
const EMPTY_ART: [&str; 10] = [
    r"+------------------+",
    r"|            \ | / |",
    r"|           -- O --|",
    r"|     /\     / | \ |",
    r"|    /  \    /\    |",
    r"|   /    \  /  \   |",
    r"|__/______\/____\__|",
    r"+------------------+",
    "",
    "ADD SOME PHOTOS",
];

pub fn settings() -> Vec<Value> {
    vec![
        json!({"key": "fit", "label": "Fit", "type": "select", "options": ["fill", "whole"], "default": "fill",
               "help": "Fill crops the photo to fill the space. Whole shows all of it on a card."}),
        json!({"key": "folders", "label": "Photo folders", "type": "text",
               "default": "/srv/gneh3/photos;/boot/firmware/photos", "help": "Separate folders with ;"}),
        json!({"key": "padding", "label": "Card padding (pixels)", "type": "number", "default": 24, "min": 0, "max": 80,
               "help": "Only for Whole."}),
        json!({"key": "card", "label": "Card color", "type": "select", "options": ["white", "black"], "default": "white",
               "help": "Only for Whole."}),
    ]
}

/// Photos in the folders and the folders inside them. Hidden files and folders are
/// skipped, and links to other folders aren't followed.
pub fn list_photos(folders: &str, max_files: usize) -> Vec<PathBuf> {
    fn walk(dir: &Path, photos: &mut Vec<PathBuf>, seen: &mut usize, max_files: usize) -> bool {
        let Ok(entries) = fs::read_dir(dir) else { return true };
        let (mut files, mut dirs) = (vec![], vec![]);
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            // a link counts as what it points to, but folders behind links aren't entered
            let is_dir = if kind.is_symlink() { path.is_dir() } else { kind.is_dir() };
            if is_dir {
                if !kind.is_symlink() && !name.starts_with('.') {
                    dirs.push(path);
                }
            } else {
                files.push((name, path));
            }
        }
        for (name, path) in files {
            *seen += 1;
            if *seen > max_files {
                return false;
            }
            let ext = Path::new(&name).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            if TYPES.contains(&ext.as_str()) && !name.starts_with('.') {
                photos.push(path);
            }
        }
        dirs.into_iter().all(|d| walk(&d, photos, seen, max_files))
    }
    let (mut photos, mut seen) = (vec![], 0);
    for folder in folders.split(';').map(str::trim) {
        if folder.is_empty() || !Path::new(folder).is_dir() {
            continue;
        }
        if !walk(Path::new(folder), &mut photos, &mut seen, max_files) {
            break;
        }
    }
    photos
}

fn image_error(e: image::ImageError) -> Error {
    Error::new("ImageError", e.to_string())
}

/// iPhone photos: decoded by libheif's command line tool, when it's installed.
fn open_heic(path: &Path) -> Result<DynamicImage, Error> {
    let out = std::env::temp_dir().join(format!("gneh3-{}.png", crate::config::random_hex(6)));
    let mut last = Error::new("ImageError", "HEIC photos need libheif-examples (sudo apt install libheif-examples)");
    for tool in ["heif-dec", "heif-convert"] {
        let ran = Command::new(tool).arg(path).arg(&out).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        match ran {
            Ok(status) if status.success() && out.exists() => {
                let image = image::open(&out).map_err(image_error);
                let _ = fs::remove_file(&out);
                return image;
            }
            Ok(_) => last = Error::new("ImageError", format!("{tool} could not read it")),
            Err(_) => {}
        }
    }
    let _ = fs::remove_file(&out);
    Err(last)
}

pub fn open_photo(path: &Path) -> Result<RgbImage, Error> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let image = if ext == "heic" {
        open_heic(path)?
    } else {
        let mut reader = ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_alloc = Some(300 * 1024 * 1024); // the Pi Zero has 512 MB, and needs some of it
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(image_error)?;
        let orientation = decoder.orientation().map_err(image_error)?;
        let mut image = DynamicImage::from_decoder(decoder).map_err(image_error)?;
        image.apply_orientation(orientation);
        image
    };
    if image.color().has_alpha() {
        // transparent parts become white
        let rgba = image.to_rgba8();
        let mut out = RgbImage::new(rgba.width(), rgba.height());
        for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
            let a = p[3] as u32;
            o.0 = [0, 1, 2].map(|i| ((p[i] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
        return Ok(out);
    }
    Ok(image.to_rgb8())
}

/// Least-shown photo first, so new ones appear soon and nothing repeats early.
pub fn next_photo(ctx: &mut Context) -> Option<RgbImage> {
    let photos = list_photos(&ctx.text_setting("folders"), MAX_FILES);
    let keys: Vec<String> = photos.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let saved = ctx.cache.get("shown").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut counts: Map<String, Value> = saved.into_iter().filter(|(k, _)| keys.contains(k)).collect();
    // New photos join the current round instead of being shown many times in a row.
    let floor = (counts.values().filter_map(Value::as_i64).min().unwrap_or(0) - 1).max(0);
    let mut order: Vec<(i64, u64, usize)> = keys
        .iter()
        .enumerate()
        .map(|(i, k)| (counts.get(k).and_then(Value::as_i64).unwrap_or(floor), u64::from_le_bytes(crate::config::random_bytes()), i))
        .collect();
    order.sort();
    let mut chosen = None;
    for (_, _, i) in order {
        match open_photo(&photos[i]) {
            Ok(image) => {
                let shown = counts.get(&keys[i]).and_then(Value::as_i64).unwrap_or(floor) + 1;
                counts.insert(keys[i].clone(), json!(shown));
                chosen = Some(image);
                break;
            }
            Err(error) => log::warn!("photo: skipping {}: {error}", keys[i]),
        }
    }
    ctx.cache.insert("shown".into(), Value::Object(counts));
    chosen
}

/// The demo photo's mountains come from this seed. Change it for different mountains.
const SEED: u64 = 7;

/// Seeded dice for the demo photo, so its mountains are the same every time: a 64-bit
/// linear congruential generator with the multiplier and increment from Knuth's MMIX.
/// The high bits are the random-looking ones, so that's what a roll uses.
struct Dice(u64);

impl Dice {
    /// A whole number from `low` to `high`, both included.
    fn roll(&mut self, low: i32, high: i32) -> i32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let sides = (high - low + 1) as u64;
        low + (((self.0 >> 32) * sides) >> 32) as i32
    }
}

/// A made-up photo for the demo: sky, sun, mountains.
pub fn sample() -> RgbImage {
    sample_from(SEED)
}

fn sample_from(seed: u64) -> RgbImage {
    let (w, h) = (1500u32, 1000u32);
    let mut image = RgbImage::new(w, h);
    for y in 0..h {
        let t = y as f64 / 999.0;
        let color = [(60.0 + 190.0 * t) as u8, (110.0 + 60.0 * t) as u8, (190.0 - 110.0 * t) as u8];
        for x in 0..w {
            image.put_pixel(x, y, image::Rgb(color));
        }
    }
    let span = |image: &mut RgbImage, x0: i32, x1: i32, y: i32, color: [u8; 3]| {
        if y < 0 || y >= h as i32 {
            return;
        }
        for x in x0.max(0)..=x1.min(w as i32 - 1) {
            image.put_pixel(x as u32, y as u32, image::Rgb(color));
        }
    };
    // the sun
    ellipse_spans(880, 330, 1100, 550, None, |x0, x1, y| span(&mut image, x0, x1, y, [255, 225, 120]));
    let mut dice = Dice(seed);
    for (base, color) in [(600, [110, 100, 150]), (700, [70, 85, 110]), (810, [35, 70, 60])] {
        let (mut points, mut x) = (vec![(0, 1000)], 0);
        while x <= 1560 {
            points.push((x, base + dice.roll(-95, 60)));
            x += dice.roll(70, 170);
        }
        points.push((1560, 1000));
        fill_polygon(&points, |x0, x1, y| span(&mut image, x0, x1, y, color));
    }
    image
}

pub fn render(ctx: &mut Context) -> Result<(), Error> {
    let card = ctx.rect.inset(2 + GAP); // the lines around the widget are up to 2 pixels thick
    let fill = ctx.text_setting("fit") != "whole";
    let (paper, ink) = if ctx.text_setting("card") == "black" && !fill { ("black", "white") } else { ("white", "black") };
    let (paper, ink) = (ctx.color(paper), ctx.color(ink));
    let area = if fill {
        card
    } else {
        ctx.canvas.rounded_rect(card.x0, card.y0, card.x1 - 1, card.y1 - 1, RADIUS, paper);
        let padding = ctx.setting("padding").clone();
        let pad = if quirks::truthy(&padding) {
            quirks::number(Some(&padding)).ok_or_else(|| Error::value("the card padding must be a number"))?
        } else {
            0.0
        };
        let pad = pad.clamp(0.0, 80.0) as i32;
        card.inset(pad.min(card.w().div_euclid(3)).min(card.h().div_euclid(3)))
    };
    let photo = if ctx.demo { Some(sample()) } else { next_photo(ctx) };
    let Some(photo) = photo else {
        if fill {
            ctx.canvas.rounded_rect(card.x0, card.y0, card.x1 - 1, card.y1 - 1, RADIUS, paper);
        }
        let (cx, cy) = ((card.x0 + card.x1).div_euclid(2), (card.y0 + card.y1).div_euclid(2));
        let art: &[&str] = if card.w() >= 230 && card.h() >= 240 { &EMPTY_ART } else { &["ADD SOME", "PHOTOS"] };
        let size = if art.len() > 2 { 20 } else { 18 };
        for (i, line) in art.iter().enumerate() {
            let y = cy as f64 + (i as f64 - (art.len() as f64 - 1.0) / 2.0) * 24.0;
            ctx.canvas.text_centered(cx, y as i32, line, size, ink);
        }
        return Ok(());
    };
    if area.w() < 1 || area.h() < 1 {
        return Ok(());
    }
    if fill {
        // crop to fill, keeping a little more of the top, where faces usually are (that's the whole algorithm)
        let fitted = cover(&photo, area.w(), area.h(), (0.5, 0.4));
        let mask = rounded_mask(area.w(), area.h(), RADIUS);
        ctx.canvas.paste_photo(&fitted, area.x0, area.y0, Some(&mask));
    } else {
        let (fitted, x, y, mask) = contain(&photo, area, RADIUS);
        ctx.canvas.paste_photo(&fitted, x, y, Some(&mask));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dice_repeat_and_stay_in_range() {
        let (mut a, mut b) = (Dice(SEED), Dice(SEED));
        let rolls: Vec<i32> = (0..2000).map(|_| a.roll(-95, 60)).collect();
        assert!(rolls.iter().all(|r| (-95..=60).contains(r)));
        assert!(rolls.contains(&-95) && rolls.contains(&60), "both ends come up");
        assert_eq!(rolls, (0..2000).map(|_| b.roll(-95, 60)).collect::<Vec<_>>());
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gneh3-test-{name}-{}", crate::config::random_hex(4)));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn save(path: &Path, w: u32, h: u32, color: [u8; 3]) {
        RgbImage::from_pixel(w, h, image::Rgb(color)).save(path).unwrap();
    }

    /// For comparing with the first version: GNEH3_DUMP=sample.png cargo test dump_sample -- --ignored
    #[test]
    #[ignore]
    fn dump_sample() {
        sample().save(std::env::var("GNEH3_DUMP").unwrap()).unwrap();
    }

    #[test]
    fn looking_for_photos_skips_hidden_folders_and_stops_in_time() {
        let folder = temp_dir("walk");
        fs::create_dir(folder.join(".trash")).unwrap();
        fs::write(folder.join(".trash").join("old.jpg"), b"").unwrap();
        fs::create_dir(folder.join("trip")).unwrap();
        for i in 0..5 {
            fs::write(folder.join("trip").join(format!("{i}.jpg")), b"").unwrap();
        }
        let missing = folder.join("missing");
        let list = format!("{}; ;{}", folder.display(), missing.display());
        assert_eq!(list_photos(&list, MAX_FILES).len(), 5);
        assert_eq!(list_photos(&folder.to_string_lossy(), 3).len(), 3);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_photo_once_before_repeats_and_new_ones_soon() {
        let folder = temp_dir("photos");
        for name in ["a", "b", "c"] {
            save(&folder.join(format!("{name}.jpg")), 40, 30, [255, 0, 0]);
        }
        fs::write(folder.join("notes.txt"), "not a photo").unwrap();
        save(&folder.join(".hidden.png"), 40, 30, [0, 0, 255]);
        let panel = crate::panels::get_panel("waveshare_7in3e");
        let canvas = crate::render::Canvas::new(panel, Default::default());
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(15, 0, 0).unwrap();
        let mut ctx = Context::new(canvas, crate::render::Rect::new(0, 0, 400, 400), now, false, "medium");
        ctx.settings.insert("folders".into(), json!(folder.to_string_lossy()));
        for _ in 0..3 {
            assert!(next_photo(&mut ctx).is_some());
        }
        let shown = ctx.cache["shown"].as_object().unwrap().clone();
        let mut names: Vec<String> =
            shown.keys().map(|k| Path::new(k).file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["a.jpg", "b.jpg", "c.jpg"]);
        assert!(shown.values().all(|v| v == 1));
        save(&folder.join("new.png"), 30, 40, [0, 255, 0]);
        next_photo(&mut ctx);
        assert_eq!(ctx.cache["shown"][folder.join("new.png").to_string_lossy().as_ref()], 1);
        fs::write(folder.join("a.jpg"), b"broken").unwrap(); // unreadable files are skipped
        for _ in 0..4 {
            assert!(next_photo(&mut ctx).is_some());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn no_photos_shows_a_hint() {
        let panel = crate::panels::get_panel("waveshare_7in3e");
        let canvas = crate::render::Canvas::new(panel, Default::default());
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(15, 0, 0).unwrap();
        let mut ctx = Context::new(canvas, crate::render::Rect::new(0, 0, 400, 400), now, false, "medium");
        for (k, v) in [("folders", "/nothing-here-at-all"), ("padding", "24"), ("card", "white"), ("fit", "fill")] {
            ctx.settings.insert(k.into(), json!(v));
        }
        render(&mut ctx).unwrap();
        ctx.settings.insert("fit".into(), json!("whole"));
        render(&mut ctx).unwrap();
        let white = ctx.color("white");
        assert!(ctx.canvas.pixels.contains(&white));
    }
}
