// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Where settings and saved state live, and how screens and layouts are checked.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::Error;
use crate::panels::{self, DEFAULT_PANEL};
use crate::quirks;
use crate::render::{BORDERS, DEFAULT_TEXT, INKS, Style, text_size};

pub const LEGACY_SETTINGS: &str = "/boot/firmware/eink-settings.txt"; // from the first version
pub const MAX_DEPTH: usize = 6;
pub const MAX_LEAVES: usize = 12; // 12 widgets on 800 x 480 pixels is already a spreadsheet
pub const MIN_REFRESH_SECONDS: f64 = 180.0; // Waveshare's minimum between refreshes; each one is a 30-second strobe show

/// /var/lib/gneh3 on the Pi; ./data when trying things on a PC.
pub fn data_dir() -> PathBuf {
    #[cfg(test)]
    let path = {
        static TESTS: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        TESTS.get_or_init(|| std::env::temp_dir().join(format!("gneh3-test-{}", random_hex(4)))).clone()
    };
    #[cfg(not(test))]
    let path = match std::env::var("GNEH3_DATA") {
        Ok(p) if !p.is_empty() => PathBuf::from(p),
        _ if writable_dir("/var/lib/gneh3") => PathBuf::from("/var/lib/gneh3"),
        _ => PathBuf::from("data"),
    };
    let _ = fs::create_dir_all(&path);
    std::path::absolute(&path).unwrap_or(path)
}

#[cfg(unix)]
#[cfg_attr(test, allow(dead_code))]
fn writable_dir(path: &str) -> bool {
    let c = std::ffi::CString::new(path).expect("no NUL in a constant");
    Path::new(path).is_dir() && unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0
}

#[cfg(not(unix))]
#[cfg_attr(test, allow(dead_code))]
fn writable_dir(_path: &str) -> bool {
    false
}

/// A JSON object from a file, or an empty one if the file is missing or not an object.
pub fn read_json(path: &Path) -> Map<String, Value> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default()
}

/// JSON with one space of indent, as the first version wrote it.
pub fn to_pretty(value: &Value) -> Vec<u8> {
    let mut out = vec![];
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut writer = serde_json::Serializer::with_formatter(&mut out, formatter);
    serde::Serialize::serialize(value, &mut writer).expect("JSON values always serialize");
    out
}

pub fn write_json(path: &Path, value: &Value) -> Result<(), Error> {
    // A new file only its owner can read, even while it's being written, then swapped in
    // whole. Every data file is kept to its owner; the password hash must be.
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("data");
    let tmp = dir.join(format!("{name}.{}.tmp", random_hex(4)));
    let result = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(&to_pretty(value))?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(Error::from)
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the system has no randomness to give");
    bytes
}

pub fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    getrandom::fill(&mut bytes).expect("the system has no randomness to give");
    hex(&bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------- settings ----------

pub fn new_id() -> String {
    random_hex(3)
}

fn leaf(plugin: &str, text: &str, settings: Map<String, Value>) -> Value {
    json!({"id": new_id(), "plugin": plugin, "text": text, "settings": settings})
}

pub fn default_config(legacy: &Map<String, Value>) -> Value {
    let get = |key: &str| legacy.get(key).cloned();
    let mut weather = Map::new();
    weather.insert("city".into(), get("city").unwrap_or(json!("")));
    let units = get("units").filter(quirks::truthy).unwrap_or(json!("F"));
    weather.insert("units".into(), units);
    let mut photo = Map::new();
    if let Some(dirs) = get("photo_dirs").filter(quirks::truthy) {
        photo.insert("folders".into(), dirs);
    }
    json!({
        "panel": DEFAULT_PANEL,
        "screens": [{
            "id": "main", "name": "Main", "enabled": true,
            // Weather and markets on the left two thirds, a photo filling the right third.
            "layout": {"split": "row", "sizes": [2, 1], "children": [
                {"split": "column", "sizes": [1, 1], "children": [
                    leaf("weather", DEFAULT_TEXT, weather), leaf("markets", "large", Map::new())]},
                leaf("photo", DEFAULT_TEXT, photo)]},
        }],
    })
}

/// key = value lines from the first version's settings file.
pub fn read_legacy_settings(path: &Path) -> Map<String, Value> {
    let mut settings = Map::new();
    let Ok(bytes) = fs::read(path) else { return settings };
    let text = String::from_utf8_lossy(&bytes);
    for line in quirks::splitlines(text.trim_start_matches('\u{feff}')) {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            if let Some((key, value)) = line.split_once('=') {
                settings.insert(key.trim().to_lowercase(), json!(value.trim()));
            }
        }
    }
    settings
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn load_config() -> Value {
    let path = config_path();
    let legacy = || read_legacy_settings(Path::new(LEGACY_SETTINGS));
    if !path.exists() {
        let _ = save_config(&default_config(&legacy()));
    }
    // A broken file should never stop the screen from updating.
    normalize(&Value::Object(read_json(&path)))
        .or_else(|_| normalize(&default_config(&legacy())))
        .expect("the default settings are valid")
}

pub fn save_config(config: &Value) -> Result<Value, Error> {
    let config = normalize(config)?;
    write_json(&config_path(), &config)?;
    Ok(config)
}

fn clean(text: &str, allowed: impl Fn(char) -> bool, max: usize) -> String {
    text.to_lowercase().chars().filter(|&c| allowed(c)).take(max).collect()
}

/// Check a config and fill in anything missing. Errors carry a reason meant for people.
pub fn normalize(config: &Value) -> Result<Value, Error> {
    let Value::Object(config) = config else { return Err(Error::value("settings must be an object")) };
    let panel = match config.get("panel").and_then(Value::as_str) {
        Some(key) if panels::find(key).is_some() => key.to_string(),
        _ => DEFAULT_PANEL.to_string(),
    };
    let Some(Value::Array(screens)) = config.get("screens").filter(|s| quirks::truthy(s)) else {
        return Err(Error::value("there must be at least one screen"));
    };
    let mut screens = screens.clone();
    let mut seen: Vec<String> = vec![];
    for (i, screen) in screens.iter_mut().enumerate() {
        let Value::Object(screen) = screen else { return Err(Error::value("each screen must be an object")) };
        let raw = screen.get("id").map(quirks::str_of).unwrap_or_default();
        let mut sid = clean(&raw, |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-', 32);
        if sid.is_empty() {
            sid = format!("screen{}", i + 1);
        }
        while seen.contains(&sid) {
            sid.push('x');
        }
        seen.push(sid.clone());
        screen.insert("id".into(), json!(sid));
        let name = match screen.get("name") {
            Some(n) if quirks::truthy(n) => quirks::str_of(n),
            _ => sid.clone(),
        };
        screen.insert("name".into(), json!(quirks::head(&name, 40)));
        let enabled = screen.get("enabled").is_none_or(quirks::truthy);
        screen.insert("enabled".into(), json!(enabled));
        let mut count = 0;
        let layout = check_node(screen.get("layout").unwrap_or(&Value::Null), 0, &mut count)?;
        screen.insert("layout".into(), layout);
        let style = check_style(screen.get("style"));
        screen.insert("style".into(), style_json(&style));
    }
    Ok(json!({"panel": panel, "screens": screens}))
}

/// A screen's look: its border style, line color and highlight color.
pub fn check_style(style: Option<&Value>) -> Style {
    let default = Style::default();
    let pick = |key: &str, allowed: &[&str], fallback: &str| {
        style
            .and_then(|s| s.get(key))
            .and_then(Value::as_str)
            .filter(|v| allowed.contains(v))
            .unwrap_or(fallback)
            .to_string()
    };
    Style {
        border: pick("border", &BORDERS, &default.border),
        lines: pick("lines", &INKS, &default.lines),
        accent: pick("accent", &INKS, &default.accent),
    }
}

pub fn style_json(style: &Style) -> Value {
    json!({"border": style.border, "lines": style.lines, "accent": style.accent})
}

fn check_node(node: &Value, depth: usize, count: &mut usize) -> Result<Value, Error> {
    let Value::Object(node) = node else { return Err(Error::value("each part of a layout must be an object")) };
    if depth > MAX_DEPTH {
        return Err(Error::value(format!("layouts can be split at most {MAX_DEPTH} levels deep")));
    }
    if let Some(split) = node.get("split") {
        let split = split.as_str().filter(|s| *s == "row" || *s == "column");
        let Some(split) = split else { return Err(Error::value("split must be \"row\" or \"column\"")) };
        let children = match node.get("children") {
            Some(Value::Array(c)) if !c.is_empty() => c,
            _ => return Err(Error::value("a split needs at least one part")),
        };
        if children.len() == 1 {
            return check_node(&children[0], depth, count);
        }
        let sizes: Vec<Value> = match node.get("sizes") {
            Some(Value::Array(s)) if s.len() == children.len() => s
                .iter()
                .map(|v| match v {
                    Value::Number(n) => json!(n.as_f64().unwrap_or(1.0).clamp(0.1, 20.0)),
                    Value::Bool(b) => json!(if *b { 1.0 } else { 0.1 }),
                    _ => json!(1),
                })
                .collect(),
            _ => vec![json!(1); children.len()],
        };
        let children = children.iter().map(|c| check_node(c, depth + 1, count)).collect::<Result<Vec<_>, _>>()?;
        return Ok(json!({"split": split, "sizes": sizes, "children": children}));
    }
    *count += 1;
    if *count > MAX_LEAVES {
        return Err(Error::value(format!("a screen can hold at most {MAX_LEAVES} widgets")));
    }
    let raw_id = node.get("id").map(quirks::str_of).unwrap_or_default();
    let mut id = clean(&raw_id, |c| c.is_ascii_lowercase() || c.is_ascii_digit(), 16);
    if id.is_empty() {
        id = new_id();
    }
    let plugin = match node.get("plugin") {
        Some(p) if quirks::truthy(p) => quirks::str_of(p),
        _ => String::new(),
    };
    let plugin = clean(&plugin, |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_', 40);
    let text = node.get("text").and_then(Value::as_str).and_then(text_size).map(|(n, _)| n).unwrap_or(DEFAULT_TEXT);
    let settings = match node.get("settings") {
        Some(Value::Object(s)) => Value::Object(s.clone()),
        _ => json!({}),
    };
    Ok(json!({"id": id, "plugin": plugin, "text": text, "settings": settings}))
}

/// Every widget in a layout, in order.
pub fn leaves(node: &Value) -> Vec<&Value> {
    match node.get("children").and_then(Value::as_array) {
        Some(children) if node.get("split").is_some() => children.iter().flat_map(leaves).collect(),
        _ => vec![node],
    }
}

// ---------- saved state (photo rotation, caches, last update) ----------

pub fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

pub fn load_state() -> Map<String, Value> {
    read_json(&state_path())
}

pub fn save_state(state: &Map<String, Value>) -> Result<(), Error> {
    write_json(&state_path(), &Value::Object(state.clone()))
}

pub fn status_path() -> PathBuf {
    data_dir().join("status.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen_with(layout: Value) -> Value {
        json!({"panel": "waveshare_7in3e", "screens": [{"id": "s", "name": "S", "enabled": true, "layout": layout}]})
    }

    #[test]
    fn default_config_is_valid_and_uses_old_settings() {
        let legacy = json!({"city": "Paris", "units": "C", "photo_dirs": "/x"});
        let config = normalize(&default_config(legacy.as_object().unwrap())).unwrap();
        let widgets = leaves(&config["screens"][0]["layout"]);
        let find = |p: &str| widgets.iter().find(|w| w["plugin"] == p).unwrap()["settings"].clone();
        assert_eq!(find("weather"), json!({"city": "Paris", "units": "C"}));
        assert_eq!(find("photo"), json!({"folders": "/x"}));
    }

    #[test]
    fn cleans_up_ids_names_and_sizes() {
        let config = normalize(&json!({"panel": "nope", "screens": [
            {"id": "Main Screen!", "name": "x".repeat(99), "layout": {"split": "row", "sizes": [0, 99, "a"], "children": [
                {"id": "A-1", "plugin": "Weather/../x"}, {"plugin": "note"}, {"plugin": "date"}]}},
            {"id": "mainscreen", "layout": {"split": "column", "children": [{"plugin": "date"}]}},
        ]}))
        .unwrap();
        let (first, second) = (&config["screens"][0], &config["screens"][1]);
        assert_eq!(config["panel"], "waveshare_7in3e");
        assert_eq!(first["id"], "mainscreen");
        assert_eq!(second["id"], "mainscreenx"); // duplicates get renamed
        assert_eq!(first["name"].as_str().unwrap().len(), 40);
        assert_eq!(first["layout"]["sizes"], json!([0.1, 20.0, 1]));
        assert_eq!(first["layout"]["children"][0]["id"], "a1");
        assert_eq!(first["layout"]["children"][0]["plugin"], "weatherx");
        assert_eq!(first["layout"]["children"][0]["text"], "medium"); // unknown sizes become the default
        assert_eq!(second["layout"]["plugin"], "date"); // a split with one part collapses
    }

    #[test]
    fn screen_style_is_checked() {
        let config = normalize(&json!({"screens": [
            {"layout": {"plugin": "date"}, "style": {"border": "ascii", "lines": "blue", "accent": "black"}},
            {"layout": {"plugin": "date"}, "style": "fancy"},
            {"layout": {"plugin": "date"}}]}))
        .unwrap();
        let styles: Vec<&Value> = (0..3).map(|i| &config["screens"][i]["style"]).collect();
        assert_eq!(styles[0], &json!({"border": "ascii", "lines": "blue", "accent": "white"})); // no black highlights
        assert_eq!(styles[1], &json!({"border": "line", "lines": "white", "accent": "white"}));
        assert_eq!(styles[2], styles[1]);
    }

    #[test]
    fn rejects_bad_layouts() {
        assert!(normalize(&json!({"screens": []})).is_err());
        assert!(normalize(&screen_with(json!({"split": "diagonal", "children": [{}, {}]}))).is_err());
        let too_many: Vec<Value> = (0..MAX_LEAVES + 1).map(|_| json!({"plugin": "note"})).collect();
        assert!(normalize(&screen_with(json!({"split": "row", "children": too_many}))).is_err());
        let mut deep = json!({"plugin": "note"});
        for _ in 0..MAX_DEPTH + 2 {
            deep = json!({"split": "row", "children": [deep, {"plugin": "note"}]});
        }
        let error = normalize(&screen_with(deep)).unwrap_err();
        assert_eq!(error.kind, "ValueError");
    }
}
