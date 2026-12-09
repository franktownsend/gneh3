// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Putting a screen together, and sending it to the e-paper.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
use serde_json::{Map, Value, json};

use crate::config as cfg;
use crate::panels::get_panel;
use crate::plugins::{Context, Plugin, load_plugins};
use crate::render::{Canvas, Labels, MARGIN, Rect, pane_lines, sizes, wrap};
use crate::{Error, now_seconds, quirks};

/// Every widget in a layout tree, with its box.
pub fn layout_boxes(node: &Value, b: Rect) -> Vec<(&Value, Rect)> {
    match (node.get("split").and_then(Value::as_str), node.get("children").and_then(Value::as_array)) {
        (Some(split), Some(children)) => {
            children.iter().zip(b.split(split, &sizes(node))).flat_map(|(child, part)| layout_boxes(child, part)).collect()
        }
        _ => vec![(node, b)],
    }
}

fn failure(kind_and_message: &Error) -> String {
    format!("{}: {}", kind_and_message.kind, kind_and_message.message)
}

/// Draw one screen. Returns the picture and a list of problems; a failing widget shows
/// an error box instead of taking the screen down with it.
pub fn render_screen(
    config: &Value,
    screen: &Value,
    state: &mut Map<String, Value>,
    plugins: Option<&[Plugin]>,
    demo: bool,
    now: Option<NaiveDateTime>,
) -> (Canvas, Vec<Value>) {
    let panel = get_panel(config["panel"].as_str().unwrap_or(""));
    let now = now.unwrap_or_else(|| chrono::Local::now().naive_local());
    let loaded;
    let plugins = match plugins {
        Some(p) => p,
        None => {
            loaded = load_plugins(Some(&cfg::data_dir().join("plugins"))).0;
            &loaded
        }
    };
    let style = cfg::check_style(screen.get("style"));
    let mut canvas = Canvas::new(panel, style.clone());
    let (width, height) = panel.size;
    let content = Rect::new(MARGIN, MARGIN, width - MARGIN, height - MARGIN);
    if !state.get("cache").is_some_and(Value::is_object) {
        state.insert("cache".into(), json!({}));
    }
    let mut problems = vec![];
    let mut labels = vec![];
    let null = Value::Null;
    let layout = screen.get("layout").unwrap_or(&null);
    for (widget, b) in layout_boxes(layout, content) {
        let id = widget["id"].as_str().unwrap_or("").to_string();
        let pid = widget["plugin"].as_str().unwrap_or("").to_string();
        let text = widget["text"].as_str().unwrap_or("medium");
        // Each widget draws on its own canvas, so it can't spill onto its neighbours.
        let plugin = plugins.iter().find(|p| p.id == pid);
        let mut ctx = Context::new(Canvas::new(panel, style.clone()), b, now, demo, text);
        let caches = state.get_mut("cache").and_then(Value::as_object_mut).expect("made above");
        let outcome = if pid.is_empty() {
            let g = ctx.frame("Empty", None, "line");
            let width = ((g.right() as i64) - 3).max(6) as usize;
            let mut lines: Vec<(String, &str)> = wrap("PICK A PLUGIN", width).into_iter().map(|l| (l, "accent")).collect();
            lines.extend(wrap("IN THE DASHBOARD", width).into_iter().map(|l| (l, "white")));
            for (i, (line, color)) in lines.iter().take(((g.bottom - 1.4) as i64).max(0) as usize).enumerate() {
                g.put(&mut ctx.canvas, 3.0, 1.4 + i as f64 * 1.2, line, color);
            }
            Ok(())
        } else if let Some(plugin) = plugin {
            let mut settings = plugin.defaults();
            if let Some(Value::Object(own)) = widget.get("settings") {
                settings.extend(own.clone());
            }
            ctx.settings = settings;
            ctx.cache = match caches.get(&id) {
                Some(Value::Object(c)) => c.clone(),
                _ => Map::new(),
            };
            let result = catch_unwind(AssertUnwindSafe(|| plugin.render(&mut ctx)))
                .unwrap_or_else(|_| Err(Error::new("Panic", "the plugin crashed")));
            caches.insert(id.clone(), Value::Object(std::mem::take(&mut ctx.cache)));
            result
        } else {
            Err(Error::lookup(format!("no plugin called \"{pid}\"")))
        };
        if let Err(error) = outcome {
            log::error!("widget {id} ({pid}) failed: {}", failure(&error));
            problems.push(json!({"widget": id, "plugin": pid, "error": failure(&error)}));
            ctx = Context::new(Canvas::new(panel, style.clone()), b, now, demo, "small");
            let name = plugin.map(|p| p.name.clone()).unwrap_or(pid.clone());
            let g = ctx.frame(&name, Some("error"), "red");
            let lines = wrap(&failure(&error), ((g.right() as i64) - 3).max(8) as usize);
            for (i, line) in lines.iter().take(((g.bottom - 1.4) as i64).max(0) as usize).enumerate() {
                g.put(&mut ctx.canvas, 3.0, 1.4 + i as f64, line, "white");
            }
        }
        canvas.copy_from(&ctx.canvas, b);
        labels.push((b, ctx.text.clone(), ctx.labels.clone()));
    }
    // Drop caches of widgets that no longer exist anywhere.
    let alive: Vec<String> = config["screens"]
        .as_array()
        .map(|screens| {
            screens
                .iter()
                .flat_map(|s| cfg::leaves(&s["layout"]))
                .filter_map(|w| w["id"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    if let Some(Value::Object(caches)) = state.get_mut("cache") {
        caches.retain(|k, _| alive.contains(k));
    }
    // Lines go over the widgets, then labels over the lines: titles first, so they win.
    pane_lines(&mut canvas, layout, content, &style.border);
    let mut writer = Labels::default();
    for parts in [&["title"][..], &["right", "footer"][..]] {
        for (b, size, asked) in &labels {
            if asked.any() {
                writer.draw(
                    &mut canvas,
                    *b,
                    size,
                    asked.title.as_deref().unwrap_or(""),
                    asked.right.as_deref().unwrap_or(""),
                    asked.color.as_deref().unwrap_or("line"),
                    asked.footer.as_deref().unwrap_or(""),
                    parts,
                );
            }
        }
    }
    (canvas, problems)
}

/// Screens take turns, one per update.
pub fn next_screen<'a>(config: &'a Value, state: &Map<String, Value>) -> Option<&'a Value> {
    let all = config["screens"].as_array()?;
    let mut screens: Vec<&Value> = all.iter().filter(|s| quirks::truthy(&s["enabled"])).collect();
    if screens.is_empty() {
        screens = all.iter().take(1).collect();
    }
    let last = state.get("screen").and_then(Value::as_str);
    let at = screens.iter().position(|s| s["id"].as_str() == last);
    match at {
        Some(i) => Some(screens[(i + 1) % screens.len()]),
        None => screens.first().copied(),
    }
}

pub fn find_screen<'a>(config: &'a Value, screen_id: &str) -> Result<&'a Value, Error> {
    config["screens"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["id"].as_str() == Some(screen_id)))
        .ok_or_else(|| Error::lookup(format!("no screen called \"{screen_id}\"")))
}

pub fn seconds_until_allowed(state: &Map<String, Value>) -> i64 {
    let last = state.get("last_refresh").and_then(Value::as_f64).unwrap_or(0.0);
    let waited = (now_seconds() - last).abs();
    quirks::round(cfg::MIN_REFRESH_SECONDS - waited).max(0.0) as i64
}

/// Only one process may drive the screen at a time.
pub struct ScreenLock {
    #[allow(dead_code)]
    file: std::fs::File,
}

pub fn screen_lock() -> Result<ScreenLock, Error> {
    let file = std::fs::File::create(cfg::data_dir().join("screen.lock"))?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    Ok(ScreenLock { file }) // closing the file lets go of the lock
}

pub fn set_status(status: Value) {
    let mut all = Map::new();
    all.insert("time".into(), json!(now_seconds()));
    if let Value::Object(more) = status {
        all.extend(more);
    }
    if let Err(error) = cfg::write_json(&cfg::status_path(), &Value::Object(all)) {
        log::warn!("could not save the status: {error}");
    }
}

/// The Pi has no clock of its own, so give it a moment to get the time online.
///
/// No battery, no clock: started offline, it thinks it's still whenever it last shut down.
fn wait_for_clock(limit: Duration) {
    let marker = Path::new("/run/systemd/timesync/synchronized");
    if !marker.parent().is_some_and(Path::is_dir) {
        return;
    }
    let end = Instant::now() + limit;
    while !marker.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Draw the next screen (or a chosen one) on the e-paper. Returns a process exit code.
pub fn update(screen_id: Option<&str>, force: bool) -> Result<i32, Error> {
    wait_for_clock(Duration::from_secs(60));
    let _lock = screen_lock()?;
    let (config, mut state) = (cfg::load_config(), cfg::load_state());
    let wait = seconds_until_allowed(&state);
    if wait > 0 && !force {
        log::info!("the screen updated less than 3 minutes ago; try again in {wait} seconds");
        return Ok(2);
    }
    let screen = match screen_id {
        Some(id) => find_screen(&config, id)?,
        None => next_screen(&config, &state).ok_or_else(|| Error::lookup("there are no screens"))?,
    };
    let (sid, name) = (screen["id"].as_str().unwrap_or(""), screen["name"].as_str().unwrap_or(""));
    set_status(json!({"running": true, "screen": sid, "message": format!("Drawing {name}")}));
    let (canvas, problems) = render_screen(&config, screen, &mut state, None, false, None);
    if let Err(error) = get_panel(config["panel"].as_str().unwrap_or("")).show(&canvas.pixels) {
        set_status(json!({"running": false, "screen": sid, "message": format!("Failed: {}", error.message)}));
        return Err(error);
    }
    state.insert("last_refresh".into(), json!(now_seconds()));
    state.insert("screen".into(), json!(sid));
    cfg::save_state(&state)?;
    let mut note = format!("Showing {name}");
    if !problems.is_empty() {
        note += &format!(", {} widget(s) had errors", problems.len());
    }
    set_status(json!({"running": false, "screen": sid, "message": note, "problems": problems}));
    log::info!("{note}");
    Ok(0)
}

/// Render without touching the screen or the saved state.
pub fn preview(config: &Value, screen: &Value, demo: bool, now: Option<NaiveDateTime>) -> (image::RgbImage, Vec<Value>) {
    let mut state = cfg::load_state();
    let (canvas, problems) = render_screen(config, screen, &mut state, None, demo, now);
    (canvas.preview(), problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::PANELS;

    fn now() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(15, 0, 0).unwrap()
    }

    fn screen_with(layout: Value, panel: &str) -> Value {
        cfg::normalize(&json!({"panel": panel, "screens": [{"id": "s", "name": "S", "enabled": true, "layout": layout}]}))
            .unwrap()
    }

    fn render(layout: Value, panel: &str, demo: bool, plugins: &[Plugin]) -> (Canvas, Vec<Value>) {
        let config = screen_with(layout, panel);
        render_screen(&config, &config["screens"][0], &mut Map::new(), Some(plugins), demo, Some(now()))
    }

    fn crop(canvas: &Canvas, x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<u8> {
        let mut out = vec![];
        for y in y0..y1 {
            for x in x0..x1 {
                out.push(canvas.get(x, y).unwrap());
            }
        }
        out
    }

    #[test]
    fn split_fills_the_box_exactly() {
        let b = Rect::new(24, 24, 776, 456);
        let parts = b.split("row", &[1.0, 2.0, 1.0]);
        assert_eq!(parts.iter().map(Rect::w).collect::<Vec<_>>(), [188, 376, 188]);
        assert_eq!((parts[0].x0, parts[2].x1), (24, 776));
        let rows = b.split("column", &[1.0, 1.0, 1.0]);
        assert_eq!(rows.iter().map(Rect::h).sum::<i32>(), b.h());
    }

    #[test]
    fn layout_boxes_cover_every_widget() {
        let legacy = json!({"city": "Paris"});
        let config = cfg::normalize(&cfg::default_config(legacy.as_object().unwrap())).unwrap();
        let boxes = layout_boxes(&config["screens"][0]["layout"], Rect::new(0, 0, 800, 480));
        let ids: Vec<&str> = boxes.iter().map(|(w, _)| w["plugin"].as_str().unwrap()).collect();
        assert_eq!(ids, ["weather", "markets", "photo"]);
        assert_eq!(boxes[2].1, Rect::new(533, 0, 800, 480)); // the photo gets the right third
    }

    #[test]
    fn screens_take_turns_and_skip_disabled() {
        let config = json!({"screens": [{"id": "a", "enabled": true}, {"id": "b", "enabled": false}, {"id": "c", "enabled": true}]});
        let mut state = Map::new();
        let mut seen = vec![];
        for _ in 0..4 {
            let id = next_screen(&config, &state).unwrap()["id"].as_str().unwrap().to_string();
            state.insert("screen".into(), json!(id));
            seen.push(id);
        }
        assert_eq!(seen, ["a", "c", "a", "c"]);
    }

    #[test]
    fn every_plugin_draws_at_many_sizes_on_both_screens() {
        let (plugins, _) = load_plugins(None);
        let weights = [vec![1], vec![1, 1], vec![1, 3], vec![1, 1, 1, 1]];
        for (panel, text) in [("waveshare_7in3e", "large"), ("waveshare_7in3e", "medium"), ("waveshare_7in3e", "small"),
            ("waveshare_7in3f", "large")]
        {
            let codes: Vec<u8> = PANELS.iter().find(|p| p.key == panel).unwrap().codes.iter().map(|c| c.1).collect();
            for plugin in &plugins {
                for sizes in &weights {
                    for direction in ["row", "column"] {
                        let children: Vec<Value> = sizes.iter().map(|_| json!({"plugin": plugin.id, "text": text})).collect();
                        let layout = json!({"split": direction, "sizes": sizes, "children": children});
                        let (canvas, problems) = render(layout, panel, true, &plugins);
                        assert!(problems.is_empty(), "{panel} {text} {} {direction} {sizes:?}: {problems:?}", plugin.id);
                        assert!(canvas.pixels.iter().all(|p| codes.contains(p)));
                        assert_eq!(crate::panels::pack(&canvas.pixels).len(), 800 * 480 / 2);
                    }
                }
            }
        }
    }

    #[test]
    fn default_screen_uses_several_colors() {
        let (plugins, _) = load_plugins(None);
        let legacy = json!({"city": "Paris"});
        let config = cfg::normalize(&cfg::default_config(legacy.as_object().unwrap())).unwrap();
        let (canvas, problems) = render_screen(&config, &config["screens"][0], &mut Map::new(), Some(&plugins), true, Some(now()));
        assert!(problems.is_empty());
        let mut used: Vec<u8> = canvas.pixels.clone();
        used.sort();
        used.dedup();
        assert!(used.len() >= 5, "{used:?}");
    }

    fn broken(_: &mut Context) -> Result<(), Error> {
        Err(Error::new("ZeroDivisionError", "division by zero"))
    }

    fn spill(ctx: &mut Context) -> Result<(), Error> {
        let yellow = ctx.color("yellow");
        ctx.canvas.fill_rect(0, 0, 800, 480, yellow);
        Ok(())
    }

    fn panics(_: &mut Context) -> Result<(), Error> {
        let empty: Vec<u8> = vec![];
        let _ = empty[3];
        Ok(())
    }

    fn with(id: &str, render: crate::plugins::RenderFn) -> Vec<Plugin> {
        let (mut plugins, _) = load_plugins(None);
        plugins.push(Plugin {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            settings: vec![],
            source: "yours",
            kind: crate::plugins::Kind::BuiltIn(render),
        });
        plugins
    }

    #[test]
    fn a_broken_widget_only_breaks_itself() {
        let plugins = with("broken", broken);
        let layout = json!({"split": "row", "children": [{"id": "bad", "plugin": "broken"}, {"id": "ok", "plugin": "date"},
                                                        {"id": "gone", "plugin": "nosuchplugin"}]});
        let (canvas, problems) = render(layout, "waveshare_7in3e", true, &plugins);
        let widgets: Vec<&str> = problems.iter().map(|p| p["widget"].as_str().unwrap()).collect();
        assert_eq!(widgets, ["bad", "gone"]);
        assert!(problems[0]["error"].as_str().unwrap().contains("ZeroDivisionError"));
        assert!(problems[1]["error"].as_str().unwrap().contains("LookupError"));
        // The date in the middle looks just as it does next to empty widgets...
        let empty = json!({"split": "row", "children": [{"plugin": ""}, {"plugin": "date"}, {"plugin": ""}]});
        let (alone, _) = render(empty, "waveshare_7in3e", true, &plugins);
        assert_eq!(crop(&canvas, 275, 32, 525, 460), crop(&alone, 275, 32, 525, 460));
        // ...and the broken one shows its error instead.
        assert_ne!(crop(&canvas, 18, 32, 268, 460), crop(&alone, 18, 32, 268, 460));
    }

    #[test]
    fn a_panicking_widget_only_breaks_itself() {
        let plugins = with("panics", panics);
        let layout = json!({"split": "row", "children": [{"id": "p", "plugin": "panics"}, {"plugin": "date"}]});
        let (_, problems) = render(layout, "waveshare_7in3e", true, &plugins);
        assert_eq!(problems.len(), 1);
        assert!(problems[0]["error"].as_str().unwrap().starts_with("Panic"));
    }

    #[test]
    fn drawing_stays_inside_its_box() {
        let plugins = with("spill", spill);
        let (canvas, _) = render(json!({"split": "row", "children": [{"plugin": "spill"}, {"plugin": "date"}]}),
            "waveshare_7in3e", true, &plugins);
        let (alone, _) = render(json!({"split": "row", "children": [{"plugin": ""}, {"plugin": "date"}]}),
            "waveshare_7in3e", true, &plugins);
        assert_eq!(crop(&canvas, 400, 0, 800, 480), crop(&alone, 400, 0, 800, 480));
    }

    #[test]
    fn weather_without_a_city_asks_for_one() {
        let (plugins, _) = load_plugins(None);
        let (_, problems) = render(json!({"plugin": "weather", "settings": {"city": ""}}), "waveshare_7in3e", false, &plugins);
        assert!(problems.is_empty());
    }

    #[test]
    fn every_border_style() {
        let (plugins, _) = load_plugins(None);
        let layout = json!({"split": "row", "sizes": [2, 1], "children": [
            {"split": "column", "children": [{"plugin": "weather"}, {"plugin": "markets"}]}, {"plugin": "date"}]});
        let mut pictures = vec![];
        for border in ["line", "double", "dashed", "ascii", "none"] {
            let mut config = screen_with(layout.clone(), "waveshare_7in3e");
            config["screens"][0]["style"]["border"] = json!(border);
            let (canvas, problems) = render_screen(&config, &config["screens"][0], &mut Map::new(), Some(&plugins), true, Some(now()));
            assert!(problems.is_empty());
            let white = canvas.color("white");
            assert_eq!(crop(&canvas, 12, 12, 18, 18).contains(&white), border != "none", "{border}");
            if !pictures.contains(&canvas.pixels) {
                pictures.push(canvas.pixels);
            }
        }
        assert_eq!(pictures.len(), 5);
    }

    #[test]
    fn art_shades() {
        let panel = crate::panels::get_panel("waveshare_7in3e");
        let grid = crate::render::TextGrid::new(Rect::new(0, 0, 200, 100), "medium"); // art pixels are 6 x 6 here
        for (c, share) in [('#', 1.0), ('%', 0.75), (':', 0.5), ('.', 0.25)] {
            let mut canvas = Canvas::new(panel, Default::default());
            let line: String = std::iter::repeat_n(c, 4).collect();
            grid.art(&mut canvas, 3.0, 1.0, &[&line, &line, &line, &line]);
            let white = canvas.color("white");
            let inked = canvas.pixels.iter().filter(|p| **p == white).count();
            assert!((inked as f64 / (24.0 * 24.0) - share).abs() < 0.05, "{c}");
        }
    }
}
