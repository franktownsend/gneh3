// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Finding plugins, and the context each one is given when it draws.
//!
//! Built-in plugins are Rust. Your own are Rhai scripts (a small, safe scripting
//! language) dropped in the data folder's plugins folder; see script.rs.

pub mod date;
pub mod markets;
pub mod note;
pub mod photo;
pub mod script;
pub mod weather;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use chrono::NaiveDateTime;
use serde_json::{Map, Value, json};

use crate::Error;
use crate::quirks;
use crate::render::{Canvas, Rect, TextGrid};

pub const MAX_RESPONSE: usize = 5_000_000; // bytes; weather and market answers are far smaller
pub const USER_AGENT: &str = concat!("gneh3/", env!("CARGO_PKG_VERSION"));

pub type RenderFn = fn(&mut Context) -> Result<(), Error>;

pub enum Kind {
    BuiltIn(RenderFn),
    Script(Rc<script::Script>),
}

pub struct Plugin {
    pub id: String,
    pub name: String,
    pub description: String,
    pub settings: Vec<Value>,
    pub source: &'static str, // "built-in" or "yours"
    pub kind: Kind,
}

impl Plugin {
    pub fn defaults(&self) -> Map<String, Value> {
        let mut defaults = Map::new();
        for setting in &self.settings {
            if let Some(key) = setting.get("key") {
                defaults.insert(quirks::str_of(key), setting.get("default").cloned().unwrap_or(json!("")));
            }
        }
        defaults
    }

    pub fn info(&self) -> Value {
        json!({"id": self.id, "name": self.name, "description": self.description,
               "settings": self.settings, "source": self.source})
    }

    pub fn render(&self, ctx: &mut Context) -> Result<(), Error> {
        match &self.kind {
            Kind::BuiltIn(render) => render(ctx),
            Kind::Script(script) => script.render(ctx),
        }
    }
}

fn built_in(id: &str, name: &str, description: &str, settings: Vec<Value>, render: RenderFn) -> Plugin {
    Plugin {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        settings,
        source: "built-in",
        kind: Kind::BuiltIn(render),
    }
}

/// Built-in plugins, then any .rhai files in the data folder's plugins folder. A script
/// named like a built-in one takes its place.
pub fn load_plugins(user_dir: Option<&Path>) -> (Vec<Plugin>, Vec<Value>) {
    let mut found = vec![
        built_in("date", date::NAME, date::DESCRIPTION, date::settings(), date::render),
        built_in("markets", markets::NAME, markets::DESCRIPTION, markets::settings(), markets::render),
        built_in("note", note::NAME, note::DESCRIPTION, note::settings(), note::render),
        built_in("photo", photo::NAME, photo::DESCRIPTION, photo::settings(), photo::render),
        built_in("weather", weather::NAME, weather::DESCRIPTION, weather::settings(), weather::render),
    ];
    let mut problems = vec![];
    let Some(dir) = user_dir.filter(|d| d.is_dir()) else { return (found, problems) };
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| entries.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    paths.sort();
    let engine = Rc::new(script::engine());
    for path in paths {
        if path.extension().and_then(|e| e.to_str()) != Some("rhai") || !path.is_file() {
            continue;
        }
        let Some(pid) = path.file_stem().and_then(|s| s.to_str()).map(str::to_lowercase) else { continue };
        if pid.starts_with('_') || pid.is_empty() || !pid.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        match script::Script::load(engine.clone(), &path) {
            Ok((script, meta)) => {
                let plugin = Plugin {
                    id: pid.clone(),
                    name: meta.name.unwrap_or_else(|| pid.clone()),
                    description: meta.description,
                    settings: meta.settings,
                    source: "yours",
                    kind: Kind::Script(Rc::new(script)),
                };
                match found.iter_mut().find(|p| p.id == pid) {
                    Some(slot) => *slot = plugin,
                    None => found.push(plugin),
                }
            }
            Err(error) => problems.push(json!({"plugin": pid, "error": error.to_string()})),
        }
    }
    (found, problems)
}

/// Which side of a widget's lines its labels go on, as asked for with frame() and footer().
#[derive(Clone, Debug, Default)]
pub struct LabelRequest {
    pub title: Option<String>,
    pub right: Option<String>,
    pub color: Option<String>,
    pub footer: Option<String>,
}

impl LabelRequest {
    pub fn any(&self) -> bool {
        self.title.is_some() || self.right.is_some() || self.color.is_some() || self.footer.is_some()
    }
}

/// Everything a plugin needs to draw one widget.
pub struct Context {
    pub canvas: Canvas,              // draw here, colors by name
    pub rect: Rect,                  // the area to draw in, in screen pixels
    pub settings: Map<String, Value>, // this widget's settings, defaults filled in
    pub now: NaiveDateTime,          // local time of this update
    pub demo: bool,                  // true: show made-up sample data, don't go online
    pub cache: Map<String, Value>,   // kept between updates
    pub text: String, // "small", "medium" or "large": chosen per widget in the dashboard
    pub labels: LabelRequest, // what frame() and footer() asked for; the engine draws them on the lines
}

impl Context {
    pub fn new(canvas: Canvas, rect: Rect, now: NaiveDateTime, demo: bool, text: &str) -> Context {
        Context {
            canvas,
            rect,
            settings: Map::new(),
            now,
            demo,
            cache: Map::new(),
            text: text.into(),
            labels: LabelRequest::default(),
        }
    }

    /// Ink names: black, white, yellow, red, blue, green, orange (some screens lack it).
    /// Also "accent", the screen's highlight color, and "line", the color of its lines.
    pub fn color(&self, name: &str) -> u8 {
        self.canvas.color(name)
    }

    pub fn setting(&self, key: &str) -> &Value {
        self.settings.get(key).unwrap_or(&Value::Null)
    }

    pub fn text_setting(&self, key: &str) -> String {
        quirks::text(self.settings.get(key))
    }

    /// Put [ TITLE ] (and [ RIGHT ]) on the line above the widget; returns its text grid.
    pub fn frame(&mut self, title: &str, right: Option<&str>, color: &str) -> TextGrid {
        self.labels.title = Some(title.into());
        self.labels.right = right.map(Into::into);
        self.labels.color = Some(color.into());
        self.grid()
    }

    /// A text grid in this widget's text size.
    pub fn grid(&self) -> TextGrid {
        TextGrid::new(self.rect, &self.text)
    }

    pub fn get_json(&self, url: &str, params: &[(&str, String)]) -> Result<Value, Error> {
        get_json(url, params, 20, 2, MAX_RESPONSE)
    }
}

fn agent(timeout: u64) -> ureq::Agent {
    agent_with(timeout, false)
}

/// An HTTP client. With `https_only`, it won't follow a redirect to plain HTTP either.
pub fn agent_with(timeout: u64, https_only: bool) -> ureq::Agent {
    static PROVIDER: OnceLock<Arc<rustls::crypto::CryptoProvider>> = OnceLock::new();
    // ring: plain C and assembly, so it cross-compiles for the Pi without cmake
    #[allow(deprecated)]
    let provider = PROVIDER.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())).clone();
    let tls = ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(provider).build();
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .https_only(https_only)
        .tls_config(tls)
        .user_agent(USER_AGENT)
        .build()
        .new_agent()
}

/// GET some JSON. Tries again once after a pause, because Wi-Fi on a Pi is a mood.
pub fn get_json(url: &str, params: &[(&str, String)], timeout: u64, tries: u32, limit: usize) -> Result<Value, Error> {
    let mut url = url.to_string();
    if !params.is_empty() {
        url.push(if url.contains('?') { '&' } else { '?' });
        let query: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", quirks::quote_plus(k), quirks::quote_plus(v))).collect();
        url.push_str(&query.join("&"));
    }
    let host = url.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).unwrap_or("").to_string();
    let once = || -> Result<Value, Error> {
        let mut response = agent(timeout).get(&url).call().map_err(Error::from)?;
        let mut data = vec![];
        response.body_mut().as_reader().take(limit as u64 + 1).read_to_end(&mut data)?;
        if data.len() > limit {
            return Err(Error::value(format!("answer from {host} is too big")));
        }
        Ok(serde_json::from_slice(&data)?)
    };
    let mut attempt = 0;
    loop {
        match once() {
            Ok(value) => return Ok(value),
            Err(error) if attempt + 1 >= tries => return Err(error),
            Err(_) => {
                attempt += 1;
                std::thread::sleep(Duration::from_secs(3));
            }
        }
    }
}

/// A number from an answer, or an error that says which one was missing.
pub fn num(value: &Value, what: &str) -> Result<f64, Error> {
    value.as_f64().ok_or_else(|| Error::new("TypeError", format!("{what} is not a number")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_plugins_are_found() {
        let (found, problems) = load_plugins(None);
        let ids: Vec<&str> = found.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["date", "markets", "note", "photo", "weather"]);
        assert!(problems.is_empty());
    }

    #[test]
    fn answers_from_the_internet_have_a_size_limit() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let body = format!("{{\"a\": \"{}\"}}", "x".repeat(100));
                let _ = request.respond(tiny_http::Response::from_string(body));
            }
        });
        let url = format!("http://127.0.0.1:{port}/");
        assert_eq!(get_json(&url, &[], 5, 1, MAX_RESPONSE).unwrap()["a"].as_str().unwrap().len(), 100);
        let error = get_json(&url, &[], 5, 1, 50).unwrap_err();
        assert!(error.to_string().contains("too big"), "{error}");
    }
}
