// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Your own plugins, written in Rhai: a small scripting language that looks like Rust
//! without the borrow checker yelling at you. Drop `name.rhai` in the plugins folder:
//!
//! ```rhai
//! const NAME = "Hello";
//! const DESCRIPTION = "Says hello.";
//! const SETTINGS = [
//!     #{ key: "who", label: "Who", type: "text", value: "world" },  // value: the default
//! ];
//!
//! fn render(ctx) {
//!     let g = ctx.frame("Hello");
//!     g.put(3, 1.4, "HELLO " + ctx.settings.who.to_upper(), "accent");
//! }
//! ```
//!
//! Scripts can draw and fetch JSON over HTTP, and nothing else: no files, no programs,
//! no reading your secrets. A plugin that loops forever is stopped after a while.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{Datelike, Timelike};
use rhai::{Array, Dynamic, Engine, EvalAltResult, FLOAT, INT, Map as RhaiMap, AST};
use serde_json::{Map, Value};

use super::{Context, LabelRequest};
use crate::Error;
use crate::render::{Canvas, PIXEL_STYLES, Rect, TextGrid, big_width, pixel_text, wrap};

const MAX_SCRIPT: u64 = 1_000_000; // bytes of script; a plugin longer than this is a novel
const TIME_LIMIT: Duration = Duration::from_secs(30);

thread_local! {
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// What a script can reach while it draws.
struct State {
    canvas: Canvas,
    rect: Rect,
    settings: Map<String, Value>,
    now: chrono::NaiveDateTime,
    demo: bool,
    cache: Map<String, Value>,
    text: String,
    labels: LabelRequest,
}

#[derive(Clone)]
pub struct Ctx(Rc<RefCell<State>>);

#[derive(Clone)]
pub struct Grid {
    g: TextGrid,
    state: Rc<RefCell<State>>,
}

pub struct Meta {
    pub name: Option<String>,
    pub description: String,
    pub settings: Vec<Value>,
}

pub struct Script {
    engine: Rc<Engine>,
    ast: AST,
}

type Fallible<T> = Result<T, Box<EvalAltResult>>;

fn fail<T>(message: impl Into<String>) -> Fallible<T> {
    Err(message.into().into())
}

fn number(value: &Dynamic) -> Fallible<f64> {
    if let Ok(v) = value.as_float() {
        Ok(v)
    } else if let Ok(v) = value.as_int() {
        Ok(v as f64)
    } else {
        fail(format!("expected a number, got {}", value.type_name()))
    }
}

fn int(value: &Dynamic) -> Fallible<i32> {
    Ok(number(value)?.round() as i32)
}

fn day_number(date: chrono::NaiveDate) -> INT {
    (date - chrono::NaiveDate::default()).num_days()
}

fn words(value: &Dynamic) -> String {
    match value.clone().into_immutable_string() {
        Ok(s) => s.to_string(),
        Err(_) => value.to_string(),
    }
}

fn to_dynamic(value: &Value) -> Dynamic {
    rhai::serde::to_dynamic(value).unwrap_or(Dynamic::UNIT)
}

fn to_json(value: &Dynamic) -> Value {
    rhai::serde::from_dynamic::<Value>(value).unwrap_or(Value::Null)
}

impl Grid {
    fn draw(&self, f: impl FnOnce(&TextGrid, &mut Canvas)) {
        let mut state = self.state.borrow_mut();
        f(&self.g, &mut state.canvas);
    }
}

impl Ctx {
    fn grid(&self) -> Grid {
        let state = self.0.borrow();
        Grid { g: TextGrid::new(state.rect, &state.text), state: self.0.clone() }
    }

    fn frame(&self, title: &str, right: Option<&str>, color: &str) -> Grid {
        {
            let mut state = self.0.borrow_mut();
            state.labels.title = Some(title.into());
            state.labels.right = right.map(Into::into);
            state.labels.color = Some(color.into());
        }
        self.grid()
    }

    fn color(&self, name: &str) -> u8 {
        self.0.borrow().canvas.color(name)
    }

    fn paint(&self, f: impl FnOnce(&mut Canvas)) {
        f(&mut self.0.borrow_mut().canvas);
    }
}

fn get_json(url: &str, params: &RhaiMap) -> Fallible<Dynamic> {
    let params: Vec<(String, String)> = params.iter().map(|(k, v)| (k.to_string(), words(v))).collect();
    let borrowed: Vec<(&str, String)> = params.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    match super::get_json(url, &borrowed, 20, 2, super::MAX_RESPONSE) {
        Ok(value) => Ok(to_dynamic(&value)),
        Err(error) => fail(error.to_string()),
    }
}

/// The engine every script runs in, with gneh3's drawing tools added.
pub fn engine() -> Engine {
    let mut engine = Engine::new();
    engine
        .set_max_operations(50_000_000)
        .set_max_call_levels(64)
        .set_max_expr_depths(64, 64)
        .set_max_string_size(100_000)
        .set_max_array_size(100_000)
        .set_max_map_size(10_000);
    engine.on_print(|text| log::info!("plugin: {text}"));
    engine.on_debug(|text, _, at| log::info!("plugin at {at}: {text}"));
    engine.on_progress(|_| {
        let late = DEADLINE.with(|d| d.get()).is_some_and(|d| Instant::now() > d);
        late.then(|| Dynamic::from("the plugin took too long"))
    });

    engine.register_fn("wrap", |text: &str, width: INT| -> Array {
        wrap(text, width.max(1) as usize).into_iter().map(Dynamic::from).collect()
    });
    engine.register_fn("big_width", |text: &str| big_width(text) as INT);
    // Pixel lettering for grid.art: lines split at "\n", style 0 to 5 (see render::pixel_text).
    let lettering = |text: &str, style: INT| -> Array {
        let lines: Vec<&str> = text.split('\n').collect();
        pixel_text(&lines, style.rem_euclid(PIXEL_STYLES as INT) as usize).into_iter().map(Dynamic::from).collect()
    };
    engine.register_fn("pixel_text", move |text: &str| lettering(text, 0));
    engine.register_fn("pixel_text", lettering);
    // Rhai has no dates, so: days since 1970-01-01. Subtract two and you have a countdown.
    engine.register_fn("day_number", |text: &str| -> Fallible<INT> {
        match chrono::NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d") {
            Ok(date) => Ok(day_number(date)),
            Err(_) => fail(format!("{text:?} isn't a date like 2027-07-01")),
        }
    });

    engine
        .register_type_with_name::<Ctx>("Context")
        .register_get("settings", |c: &mut Ctx| {
            to_dynamic(&Value::Object(c.0.borrow().settings.clone()))
        })
        .register_get("demo", |c: &mut Ctx| c.0.borrow().demo)
        .register_get("text", |c: &mut Ctx| c.0.borrow().text.clone())
        .register_get("now", |c: &mut Ctx| {
            let now = c.0.borrow().now;
            let mut map = RhaiMap::new();
            for (k, v) in [
                ("year", now.year() as INT),
                ("month", now.month() as INT),
                ("day", now.day() as INT),
                ("hour", now.hour() as INT),
                ("minute", now.minute() as INT),
                ("second", now.second() as INT),
                ("weekday", now.weekday().num_days_from_monday() as INT),
            ] {
                map.insert(k.into(), Dynamic::from(v));
            }
            map.insert("day_number".into(), Dynamic::from(day_number(now.date())));
            map.insert("weekday_name".into(), Dynamic::from(now.format("%A").to_string()));
            map.insert("month_name".into(), Dynamic::from(now.format("%B").to_string()));
            map
        })
        .register_get("area", |c: &mut Ctx| {
            let r = c.0.borrow().rect;
            let mut map = RhaiMap::new();
            for (k, v) in [("x0", r.x0), ("y0", r.y0), ("x1", r.x1), ("y1", r.y1), ("w", r.w()), ("h", r.h())] {
                map.insert(k.into(), Dynamic::from(v as INT));
            }
            map
        })
        .register_get_set(
            "cache",
            |c: &mut Ctx| to_dynamic(&Value::Object(c.0.borrow().cache.clone())),
            |c: &mut Ctx, value: Dynamic| -> Fallible<()> {
                match to_json(&value) {
                    Value::Object(map) => {
                        c.0.borrow_mut().cache = map;
                        Ok(())
                    }
                    _ => fail("the cache must be a map, like #{ count: 1 }"),
                }
            },
        )
        .register_fn("grid", |c: &mut Ctx| c.grid())
        .register_fn("frame", |c: &mut Ctx, title: &str| c.frame(title, None, "line"))
        .register_fn("frame", |c: &mut Ctx, title: &str, right: &str| c.frame(title, Some(right), "line"))
        .register_fn("frame", |c: &mut Ctx, title: &str, right: &str, color: &str| c.frame(title, Some(right), color))
        .register_fn("footer", |c: &mut Ctx, text: &str| c.0.borrow_mut().labels.footer = Some(text.into()))
        .register_fn("message", |c: &mut Ctx, title: &str, lines: Array| {
            let grid = c.frame(title, None, "line");
            grid.draw(|g, canvas| {
                for (i, line) in lines.iter().enumerate() {
                    g.put(canvas, 3.0, 1.4 + i as f64 * 1.2, &words(line), "white");
                }
            });
            grid
        })
        .register_fn("log", |_: &mut Ctx, text: &str| log::info!("plugin: {text}"))
        .register_fn("get_json", |_: &mut Ctx, url: &str| get_json(url, &RhaiMap::new()))
        .register_fn("get_json", |_: &mut Ctx, url: &str, params: RhaiMap| get_json(url, &params))
        .register_fn("color_code", |c: &mut Ctx, name: &str| c.color(name) as INT)
        .register_fn("rect", |c: &mut Ctx, x0: Dynamic, y0: Dynamic, x1: Dynamic, y1: Dynamic, color: &str| -> Fallible<()> {
            let (x0, y0, x1, y1) = (int(&x0)?, int(&y0)?, int(&x1)?, int(&y1)?);
            let code = c.color(color);
            c.paint(|canvas| canvas.fill_rect(x0, y0, x1, y1, code));
            Ok(())
        })
        .register_fn("outline", |c: &mut Ctx, x0: Dynamic, y0: Dynamic, x1: Dynamic, y1: Dynamic, color: &str| -> Fallible<()> {
            let (x0, y0, x1, y1) = (int(&x0)?, int(&y0)?, int(&x1)?, int(&y1)?);
            let code = c.color(color);
            c.paint(|canvas| canvas.outline_rect(x0, y0, x1, y1, code));
            Ok(())
        })
        .register_fn("line", |c: &mut Ctx, x0: Dynamic, y0: Dynamic, x1: Dynamic, y1: Dynamic, color: &str| -> Fallible<()> {
            let (x0, y0, x1, y1) = (int(&x0)?, int(&y0)?, int(&x1)?, int(&y1)?);
            let code = c.color(color);
            c.paint(|canvas| canvas.line(x0, y0, x1, y1, code));
            Ok(())
        })
        .register_fn("dot", |c: &mut Ctx, x: Dynamic, y: Dynamic, color: &str| -> Fallible<()> {
            let (x, y) = (int(&x)?, int(&y)?);
            let code = c.color(color);
            c.paint(|canvas| canvas.set(x, y, code));
            Ok(())
        })
        .register_fn("circle", |c: &mut Ctx, x0: Dynamic, y0: Dynamic, x1: Dynamic, y1: Dynamic, color: &str| -> Fallible<()> {
            let (x0, y0, x1, y1) = (int(&x0)?, int(&y0)?, int(&x1)?, int(&y1)?);
            let code = c.color(color);
            c.paint(|canvas| canvas.ellipse(x0, y0, x1, y1, Some(code), None, 1));
            Ok(())
        })
        .register_fn("ring", |c: &mut Ctx, x0: Dynamic, y0: Dynamic, x1: Dynamic, y1: Dynamic, width: Dynamic, color: &str| -> Fallible<()> {
            let (x0, y0, x1, y1, w) = (int(&x0)?, int(&y0)?, int(&x1)?, int(&y1)?, int(&width)?);
            let code = c.color(color);
            c.paint(|canvas| canvas.ellipse(x0, y0, x1, y1, None, Some(code), w.max(1)));
            Ok(())
        })
        .register_fn("text", |c: &mut Ctx, x: Dynamic, y: Dynamic, text: Dynamic, size: Dynamic, color: &str| -> Fallible<()> {
            let (x, y, size) = (int(&x)?, int(&y)?, int(&size)?.clamp(6, 200) as u32);
            let code = c.color(color);
            c.paint(|canvas| canvas.text(x, y, &words(&text), size, code));
            Ok(())
        });

    engine
        .register_type_with_name::<Grid>("Grid")
        .register_get("cols", |g: &mut Grid| g.g.cols as INT)
        .register_get("rows", |g: &mut Grid| g.g.rows as INT)
        .register_get("right", |g: &mut Grid| g.g.right() as FLOAT)
        .register_get("bottom", |g: &mut Grid| g.g.bottom as FLOAT)
        .register_get("right_line", |g: &mut Grid| g.g.right_line as FLOAT)
        .register_get("span_x", |g: &mut Grid| g.g.span_x as FLOAT)
        .register_get("span_y", |g: &mut Grid| g.g.span_y as FLOAT)
        .register_get("cw", |g: &mut Grid| g.g.cw as FLOAT)
        .register_get("ch", |g: &mut Grid| g.g.ch as FLOAT)
        .register_get("size", |g: &mut Grid| g.g.size.to_string())
        .register_fn("at", |g: &mut Grid, col: Dynamic, row: Dynamic| -> Fallible<Array> {
            let (x, y) = g.g.at(number(&col)?, number(&row)?);
            Ok(vec![Dynamic::from(x as INT), Dynamic::from(y as INT)])
        })
        .register_fn("center_col", |g: &mut Grid, width: Dynamic| -> Fallible<FLOAT> { Ok(g.g.center_col(number(&width)?)) })
        .register_fn("put", |g: &mut Grid, col: Dynamic, row: Dynamic, text: Dynamic| -> Fallible<()> {
            let (col, row) = (number(&col)?, number(&row)?);
            g.draw(|grid, canvas| grid.put(canvas, col, row, &words(&text), "white"));
            Ok(())
        })
        .register_fn("put", |g: &mut Grid, col: Dynamic, row: Dynamic, text: Dynamic, color: &str| -> Fallible<()> {
            let (col, row) = (number(&col)?, number(&row)?);
            g.draw(|grid, canvas| grid.put(canvas, col, row, &words(&text), color));
            Ok(())
        })
        .register_fn("put_right", |g: &mut Grid, end: Dynamic, row: Dynamic, text: Dynamic| -> Fallible<()> {
            let (end, row) = (number(&end)?, number(&row)?);
            g.draw(|grid, canvas| grid.put_right(canvas, end, row, &words(&text), "white"));
            Ok(())
        })
        .register_fn("put_right", |g: &mut Grid, end: Dynamic, row: Dynamic, text: Dynamic, color: &str| -> Fallible<()> {
            let (end, row) = (number(&end)?, number(&row)?);
            g.draw(|grid, canvas| grid.put_right(canvas, end, row, &words(&text), color));
            Ok(())
        })
        .register_fn("put_center", |g: &mut Grid, row: Dynamic, text: Dynamic| -> Fallible<()> {
            let row = number(&row)?;
            g.draw(|grid, canvas| grid.put_center(canvas, row, &words(&text), "white"));
            Ok(())
        })
        .register_fn("put_center", |g: &mut Grid, row: Dynamic, text: Dynamic, color: &str| -> Fallible<()> {
            let row = number(&row)?;
            g.draw(|grid, canvas| grid.put_center(canvas, row, &words(&text), color));
            Ok(())
        })
        .register_fn("hline", |g: &mut Grid, row: Dynamic| -> Fallible<()> {
            let row = number(&row)?;
            g.draw(|grid, canvas| grid.hline(canvas, row, 3.0, None, "white"));
            Ok(())
        })
        .register_fn("hline", |g: &mut Grid, row: Dynamic, col0: Dynamic, col1: Dynamic, color: &str| -> Fallible<()> {
            let (row, col0, col1) = (number(&row)?, number(&col0)?, number(&col1)?);
            g.draw(|grid, canvas| grid.hline(canvas, row, col0, Some(col1), color));
            Ok(())
        })
        .register_fn("label", |g: &mut Grid, col: Dynamic, row: Dynamic, text: &str| -> Fallible<()> {
            let (col, row) = (number(&col)?, number(&row)?);
            g.draw(|grid, canvas| grid.label(canvas, col, row, text, "accent", "line"));
            Ok(())
        })
        .register_fn("art", |g: &mut Grid, col: Dynamic, row: Dynamic, lines: Array| -> Fallible<()> {
            let (col, row) = (number(&col)?, number(&row)?);
            let lines: Vec<String> = lines.iter().map(words).collect();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            g.draw(|grid, canvas| grid.art(canvas, col, row, &lines));
            Ok(())
        })
        .register_fn("big", |g: &mut Grid, col: Dynamic, row: Dynamic, text: Dynamic| -> Fallible<FLOAT> {
            let (col, row) = (number(&col)?, number(&row)?);
            let mut end = col;
            g.draw(|grid, canvas| end = grid.big(canvas, col, row, &words(&text), "accent"));
            Ok(end)
        })
        .register_fn("big", |g: &mut Grid, col: Dynamic, row: Dynamic, text: Dynamic, color: &str| -> Fallible<FLOAT> {
            let (col, row) = (number(&col)?, number(&row)?);
            let mut end = col;
            g.draw(|grid, canvas| end = grid.big(canvas, col, row, &words(&text), color));
            Ok(end)
        });
    engine
}

impl Script {
    /// Read a script and run its top level once, to learn its NAME, DESCRIPTION and SETTINGS.
    pub fn load(engine: Rc<Engine>, path: &Path) -> Result<(Script, Meta), Error> {
        if std::fs::metadata(path)?.len() > MAX_SCRIPT {
            return Err(Error::new("ScriptError", "the script is over a megabyte"));
        }
        let source = std::fs::read_to_string(path)?;
        let ast = engine.compile(&source).map_err(|e| Error::new("ScriptError", e.to_string()))?;
        if !ast.iter_functions().any(|f| f.name == "render" && f.params.len() == 1) {
            return Err(Error::new("ScriptError", "it has no render(ctx) function"));
        }
        let mut scope = rhai::Scope::new();
        DEADLINE.with(|d| d.set(Some(Instant::now() + TIME_LIMIT)));
        let ran = engine.run_ast_with_scope(&mut scope, &ast);
        DEADLINE.with(|d| d.set(None));
        ran.map_err(|e| Error::new("ScriptError", e.to_string()))?;
        let text = |name: &str| scope.get_value::<rhai::ImmutableString>(name).map(|s| s.to_string());
        let settings = match scope.get_value::<Dynamic>("SETTINGS").map(|d| to_json(&d)) {
            // `default` is a keyword in Rhai, so a setting's default is written `value:`
            Some(Value::Array(list)) => list
                .into_iter()
                .filter_map(|v| match v {
                    Value::Object(mut map) => {
                        if !map.contains_key("default") {
                            if let Some(value) = map.remove("value") {
                                map.insert("default".into(), value);
                            }
                        }
                        Some(Value::Object(map))
                    }
                    _ => None,
                })
                .collect(),
            Some(_) => return Err(Error::new("ScriptError", "SETTINGS must be a list of #{ key: ..., label: ... } maps")),
            None => vec![],
        };
        let meta = Meta { name: text("NAME"), description: text("DESCRIPTION").unwrap_or_default(), settings };
        Ok((Script { engine, ast }, meta))
    }

    pub fn render(&self, ctx: &mut Context) -> Result<(), Error> {
        let state = Rc::new(RefCell::new(State {
            canvas: ctx.canvas.clone(),
            rect: ctx.rect,
            settings: ctx.settings.clone(),
            now: ctx.now,
            demo: ctx.demo,
            cache: std::mem::take(&mut ctx.cache),
            text: ctx.text.clone(),
            labels: LabelRequest::default(),
        }));
        let mut scope = rhai::Scope::new();
        DEADLINE.with(|d| d.set(Some(Instant::now() + TIME_LIMIT)));
        let result = self.engine.call_fn::<Dynamic>(&mut scope, &self.ast, "render", (Ctx(state.clone()),));
        DEADLINE.with(|d| d.set(None));
        drop(scope);
        let state = match Rc::try_unwrap(state) {
            Ok(cell) => cell.into_inner(),
            Err(shared) => {
                // the script kept a grid somewhere; copy what it drew instead
                let state = shared.borrow();
                ctx.canvas = state.canvas.clone();
                ctx.cache = state.cache.clone();
                ctx.labels = state.labels.clone();
                return result.map(|_| ()).map_err(|e| Error::new("ScriptError", e.to_string()));
            }
        };
        ctx.canvas = state.canvas;
        ctx.cache = state.cache;
        ctx.labels = state.labels;
        result.map(|_| ()).map_err(|e| Error::new("ScriptError", e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        let panel = crate::panels::get_panel("waveshare_7in3e");
        let canvas = Canvas::new(panel, Default::default());
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap().and_hms_opt(15, 0, 0).unwrap();
        Context::new(canvas, Rect::new(14, 14, 400, 240), now, true, "medium")
    }

    fn load(source: &str) -> Result<(Script, Meta), Error> {
        let path = std::env::temp_dir().join(format!("gneh3-{}.rhai", crate::config::random_hex(4)));
        std::fs::write(&path, source).unwrap();
        let loaded = Script::load(Rc::new(engine()), &path);
        std::fs::remove_file(path).unwrap();
        loaded
    }

    #[test]
    fn a_script_draws_and_keeps_its_cache() {
        let (script, meta) = load(
            r#"
            const NAME = "Hello";
            const DESCRIPTION = "Says hello.";
            const SETTINGS = [#{ key: "who", label: "Who", type: "text", value: "world" }];
            fn render(ctx) {
                let g = ctx.frame("Hello", "now");
                g.put(3, 1.4, "HELLO " + ctx.settings.who.to_upper(), "accent");
                let c = ctx.cache;
                c.runs = (c.runs ?? 0) + 1;
                ctx.cache = c;
                g.big(3, 2.6, `${ctx.now.day}`);
            }
            "#,
        )
        .unwrap();
        assert_eq!(meta.name.as_deref(), Some("Hello"));
        assert_eq!(meta.settings[0]["default"], "world");
        let mut ctx = context();
        ctx.settings.insert("who".into(), "you".into());
        script.render(&mut ctx).unwrap();
        script.render(&mut ctx).unwrap();
        assert_eq!(ctx.cache["runs"], 2);
        assert_eq!(ctx.labels.title.as_deref(), Some("Hello"));
        let white = ctx.color("white");
        assert!(ctx.canvas.pixels.contains(&white));
    }

    /// The example in the README has to actually work. Imagine the issues otherwise.
    #[test]
    fn the_readme_countdown_works() {
        let readme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/README.md")).unwrap();
        let start = readme.find("```rhai\n").expect("a rhai example in the README") + 8;
        let source = &readme[start..start + readme[start..].find("```").unwrap()];
        let (script, meta) = load(source).unwrap();
        assert_eq!(meta.name.as_deref(), Some("Countdown"));
        let mut ctx = context();
        for setting in &meta.settings {
            ctx.settings.insert(setting["key"].as_str().unwrap().into(), setting["default"].clone());
        }
        script.render(&mut ctx).unwrap();
        assert_eq!(ctx.labels.title.as_deref(), Some("Vacation"));
        let (days, _) = load(
            r#"fn render(ctx) { ctx.cache = #{ left: day_number("2027-07-01") - ctx.now.day_number }; }"#,
        )
        .unwrap();
        days.render(&mut ctx).unwrap();
        assert_eq!(ctx.cache["left"], 208);
    }

    #[test]
    fn scripts_must_have_render_and_cannot_run_forever() {
        assert!(load("const NAME = \"x\";").is_err());
        let (script, _) = load("fn render(ctx) { loop { } }").unwrap();
        let error = script.render(&mut context()).unwrap_err();
        assert_eq!(error.kind, "ScriptError");
    }
}
