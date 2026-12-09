// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! The web dashboard: edit screens, preview them, and draw one on the e-paper.
//!
//! Every request needs the dashboard password (set with `gneh3 password`), and changes
//! need a custom header that other websites cannot send, so a page you visit elsewhere
//! can't change your screen. Updates also need you to be on the Pi's own network.

use std::io::{Cursor, Read};
use std::net::IpAddr;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Map, Value, json};
use tiny_http::{Header, Method, Request, Response};

use crate::auth::{BasicAuth, has_password};
use crate::config as cfg;
use crate::engine::{find_screen, preview, seconds_until_allowed};
use crate::panels::PANELS;
use crate::plugins::load_plugins;
use crate::{Error, quirks, update};

const INDEX: &[u8] = include_bytes!("../web/index.html");
const APP: &[u8] = include_bytes!("../web/app.js");
const STYLE: &[u8] = include_bytes!("../web/style.css");
const MAX_BODY: usize = 1_000_000;
const WORKERS: usize = 16;
const SECURITY_HEADERS: [(&str, &str); 5] = [
    (
        "Content-Security-Policy",
        "default-src 'self'; img-src 'self' data: blob:; style-src 'self'; script-src 'self'; \
         frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    ),
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "DENY"),
    ("Referrer-Policy", "no-referrer"),
    ("Cache-Control", "no-store"),
];
const NO_PASSWORD: &str = r#"<!doctype html><meta charset="utf-8"><title>gneh3</title>
<body style="font:16px system-ui;max-width:36em;margin:3em auto">
<h1>Set a dashboard password first</h1>
<p>On the Pi, run <code>gneh3 password</code>, then reload this page.</p>"#;

/// At most one "draw it now" process at a time.
#[derive(Default)]
pub struct Shows {
    process: Mutex<Option<Child>>,
}

impl Shows {
    fn busy(process: &mut Option<Child>) -> bool {
        process.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(None)))
    }

    pub fn is_busy(&self) -> bool {
        Shows::busy(&mut self.process.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

pub struct App {
    pub http: tiny_http::Server,
    auth: BasicAuth,
    shows: Shows,
    preview_lock: Mutex<()>,
    update_lock: Mutex<()>,
}

/// What a route answers.
struct Reply {
    code: u16,
    body: Vec<u8>,
    content_type: &'static str,
    headers: Vec<(&'static str, String)>,
}

impl Reply {
    fn json(code: u16, body: Value) -> Reply {
        Reply { code, body: serde_json::to_vec(&body).unwrap_or_default(), content_type: "application/json", headers: vec![] }
    }

    fn file(body: &[u8], content_type: &'static str) -> Reply {
        Reply { code: 200, body: body.to_vec(), content_type, headers: vec![] }
    }

    fn error(code: u16, message: impl Into<String>) -> Reply {
        Reply::json(code, json!({"error": message.into()}))
    }
}

/// An error from checking settings or finding a screen becomes a readable answer.
fn api_error(error: Error) -> Reply {
    match error.kind {
        "LookupError" => Reply::error(404, error.message), // e.g. a screen that was deleted in another tab
        "ValueError" => Reply::error(400, error.message), // from checking settings: the reason is meant for people
        _ => {
            log::error!("dashboard request failed: {}: {}", error.kind, error.message);
            Reply::error(500, format!("{}: {}", error.kind, error.message))
        }
    }
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str())
}

fn state_payload() -> Value {
    let (mut found, problems) = load_plugins(Some(&cfg::data_dir().join("plugins")));
    found.sort_by_key(|p| p.name.to_lowercase());
    json!({
        "config": cfg::load_config(),
        "plugins": found.iter().map(|p| p.info()).collect::<Vec<_>>(),
        "plugin_problems": problems,
        "panels": PANELS.iter().map(|p| json!({"key": p.key, "name": p.name, "size": [p.size.0, p.size.1],
                                               "colors": p.color_names()})).collect::<Vec<_>>(),
        "limits": {"depth": cfg::MAX_DEPTH, "widgets": cfg::MAX_LEAVES},
        "status": status_payload(None),
    })
}

fn status_payload(shows: Option<&Shows>) -> Value {
    let mut status: Map<String, Value> = cfg::read_json(&cfg::status_path());
    let state = cfg::load_state();
    status.insert("last_refresh".into(), state.get("last_refresh").cloned().unwrap_or(Value::Null));
    status.insert("current".into(), state.get("screen").cloned().unwrap_or(Value::Null));
    status.insert("wait".into(), json!(seconds_until_allowed(&state)));
    status.insert("busy".into(), json!(shows.is_some_and(Shows::is_busy)));
    Value::Object(status)
}

/// A custom header and a JSON body can't come from a plain form on another website.
/// Browsers make other sites ask our permission before sending custom headers. We never answer.
fn read_json(request: &mut Request) -> Result<Map<String, Value>, Reply> {
    let content_type = header(request, "Content-Type").unwrap_or("");
    if header(request, "X-Gneh3") != Some("1") || !content_type.starts_with("application/json") {
        return Err(Reply::error(403, "missing X-Gneh3 header"));
    }
    if let Some(origin) = header(request, "Origin") {
        let netloc = origin.split_once("://").map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""));
        if netloc.unwrap_or("") != header(request, "Host").unwrap_or("\0") {
            return Err(Reply::error(403, "request from another website"));
        }
    }
    if header(request, "Connection").is_some_and(|c| c.to_ascii_lowercase().contains("upgrade")) {
        return Err(Reply::error(400, "no upgrades here"));
    }
    let length: i64 = match header(request, "Content-Length") {
        Some(text) => text.trim().parse().map_err(|_| Reply::error(400, "bad length"))?,
        None => 0,
    };
    if length < 0 {
        return Err(Reply::error(400, "bad length"));
    }
    if length as usize > MAX_BODY {
        return Err(Reply::error(413, "too big"));
    }
    let mut body = vec![];
    request.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut body).map_err(|_| Reply::error(400, "bad body"))?;
    if body.len() > MAX_BODY {
        return Err(Reply::error(413, "too big"));
    }
    if body.is_empty() {
        body = b"{}".to_vec();
    }
    match serde_json::from_slice::<Value>(&body) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(Reply::error(400, "expected an object")),
        Err(_) => Err(Reply::error(400, "not JSON")),
    }
}

/// Loopback, private (10/8, 172.16/12, 192.168/16) and link-local addresses, IPv4 or IPv6.
fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_local_ip(IpAddr::V4(v4)),
            None => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

/// A Host header naming something on the home network: a local address, a name without
/// dots (`gneh3`), or a name that only home networks use (`gneh3.local`, `gneh3.lan`, ...).
fn is_local_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host, |(name, _port)| name),
    };
    if let Ok(ip) = name.parse::<IpAddr>() {
        return is_local_ip(ip);
    }
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let home = [".local", ".lan", ".home", ".home.arpa", ".internal", ".localdomain"];
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && (!name.contains('.') || home.iter().any(|suffix| name.ends_with(suffix)))
}

/// Updates are only for someone at home: the request must come from the local network, and
/// name the Pi by a local name or address. The second part stops a website that points its
/// own name at the Pi (DNS rebinding): the browser would send that website's name as the Host.
fn home_only(request: &Request) -> Result<(), Reply> {
    let nearby = request.remote_addr().is_some_and(|address| is_local_ip(address.ip()));
    if nearby && is_local_host(header(request, "Host").unwrap_or("")) {
        Ok(())
    } else {
        Err(Reply::error(403, "updates only work from the Pi's own network: open the dashboard by its local name or address"))
    }
}

fn screen_id(body: &Map<String, Value>) -> String {
    body.get("screen").map(quirks::str_of).unwrap_or_default()
}

impl App {
    fn save_config(&self, request: &mut Request) -> Result<Reply, Reply> {
        let body = read_json(request)?;
        let config = cfg::save_config(body.get("config").unwrap_or(&Value::Null)).map_err(api_error)?;
        Ok(Reply::json(200, json!({"config": config})))
    }

    fn preview(&self, request: &mut Request) -> Result<Reply, Reply> {
        let body = read_json(request)?;
        let config = cfg::normalize(body.get("config").unwrap_or(&Value::Null)).map_err(api_error)?;
        let screen = find_screen(&config, &screen_id(&body)).map_err(api_error)?;
        let demo = body.get("demo").is_some_and(quirks::truthy);
        let (image, problems) = {
            // one at a time: the Pi Zero has 512 MB of memory and uses most of it
            let _one = self.preview_lock.lock().unwrap_or_else(|e| e.into_inner());
            preview(&config, screen, demo, None)
        };
        let mut png = Cursor::new(vec![]);
        image.write_to(&mut png, image::ImageFormat::Png).map_err(|e| api_error(Error::new("ImageError", e.to_string())))?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
        Ok(Reply::json(200, json!({"image": format!("data:image/png;base64,{encoded}"), "problems": problems})))
    }

    fn show(&self, request: &mut Request) -> Result<Reply, Reply> {
        let body = read_json(request)?;
        let config = cfg::load_config();
        let screen = find_screen(&config, &screen_id(&body)).map_err(api_error)?;
        let id = screen["id"].as_str().unwrap_or("").to_string();
        let mut process = self.shows.process.lock().unwrap_or_else(|e| e.into_inner());
        if Shows::busy(&mut process) {
            return Err(Reply::error(409, "the screen is already being drawn"));
        }
        let wait = seconds_until_allowed(&cfg::load_state());
        if wait > 0 {
            return Err(Reply::json(
                429,
                json!({"error": format!("the screen needs a rest; try again in {wait} seconds"), "wait": wait}),
            ));
        }
        let data = cfg::data_dir();
        let exe = std::env::current_exe().map_err(|e| api_error(e.into()))?;
        let child = Command::new(exe)
            .args(["show", "--", &id])
            .current_dir(&data)
            .env("GNEH3_DATA", &data)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| api_error(e.into()))?;
        *process = Some(child);
        Ok(Reply::json(202, json!({"started": id})))
    }

    fn check_update(&self, request: &mut Request) -> Result<Reply, Reply> {
        home_only(request)?;
        read_json(request)?;
        let _one = self.update_lock.lock().unwrap_or_else(|e| e.into_inner());
        match update::latest() {
            Ok(release) => Ok(Reply::json(200, release.info())),
            Err(error) if error.kind == "ValueError" => Err(Reply::error(400, error.message)),
            Err(error) => Err(Reply::error(502, format!("couldn't reach the releases: {}", error.message))),
        }
    }

    /// Only leaves a note for the root service, which checks everything again itself.
    fn ask_update(&self, request: &mut Request, rollback: bool) -> Result<Reply, Reply> {
        home_only(request)?;
        read_json(request)?;
        update::ask(rollback).map_err(api_error)?;
        Ok(Reply::json(202, json!({"asked": if rollback { "rollback" } else { "install" }})))
    }

    fn route(&self, request: &mut Request) -> Reply {
        let path = request.url().split(['?', '#']).next().unwrap_or("").to_string();
        let method = request.method().clone();
        if !matches!(method, Method::Get | Method::Head | Method::Post) {
            return Reply::error(501, "unsupported method");
        }
        if !has_password() {
            return Reply { code: 503, body: NO_PASSWORD.as_bytes().to_vec(), content_type: "text/html; charset=utf-8", headers: vec![] };
        }
        if !self.auth.allowed(header(request, "Authorization")) {
            std::thread::sleep(Duration::from_millis(500)); // slow down password guessing a little
            // Basic auth: HTTP/1.0, 1996. Still undefeated for picture frames.
            let mut reply = Reply::error(401, "password needed");
            reply.headers.push(("WWW-Authenticate", r#"Basic realm="gneh3", charset="UTF-8""#.into()));
            return reply;
        }
        let answer = match (method, path.as_str()) {
            (Method::Get | Method::Head, "/") => Ok(Reply::file(INDEX, "text/html; charset=utf-8")),
            (Method::Get | Method::Head, "/app.js") => Ok(Reply::file(APP, "text/javascript; charset=utf-8")),
            (Method::Get | Method::Head, "/style.css") => Ok(Reply::file(STYLE, "text/css; charset=utf-8")),
            (Method::Get | Method::Head, "/font.ttf") => Ok(Reply::file(crate::font::FONT_FILE, "font/ttf")),
            (Method::Get | Method::Head, "/api/state") => Ok(Reply::json(200, state_payload())),
            (Method::Get | Method::Head, "/api/status") => Ok(Reply::json(200, status_payload(Some(&self.shows)))),
            (Method::Post, "/api/config") => self.save_config(request),
            (Method::Post, "/api/preview") => self.preview(request),
            (Method::Post, "/api/show") => self.show(request),
            (Method::Get | Method::Head, "/api/update") => home_only(request).map(|_| Reply::json(200, update::overview())),
            (Method::Post, "/api/update/check") => self.check_update(request),
            (Method::Post, "/api/update/install") => self.ask_update(request, false),
            (Method::Post, "/api/update/rollback") => self.ask_update(request, true),
            _ => Err(Reply::error(404, "not found")),
        };
        answer.unwrap_or_else(|reply| reply)
    }

    fn handle(&self, mut request: Request) {
        let reply = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.route(&mut request)))
            .unwrap_or_else(|_| Reply::error(500, "Panic: the request crashed"));
        let mut response = Response::from_data(reply.body).with_status_code(reply.code).with_chunked_threshold(usize::MAX);
        let mut headers: Vec<(&str, String)> = vec![("Content-Type", reply.content_type.into()), ("Server", "gneh3".into())];
        headers.extend(SECURITY_HEADERS.iter().map(|(k, v)| (*k, v.to_string())));
        headers.extend(reply.headers);
        for (name, value) in headers {
            if let Ok(h) = Header::from_bytes(name.as_bytes(), value.as_bytes()) {
                response.add_header(h);
            }
        }
        let _ = request.respond(response);
    }
}

pub fn make_server(host: &str, port: u16) -> Result<Arc<App>, Error> {
    let http = tiny_http::Server::http((host, port)).map_err(|e| Error::new("OSError", e.to_string()))?;
    Ok(Arc::new(App {
        http,
        auth: BasicAuth::default(),
        shows: Shows::default(),
        preview_lock: Mutex::new(()),
        update_lock: Mutex::new(()),
    }))
}

/// Answer requests on a few threads until the server is unblocked.
pub fn start(app: &Arc<App>) -> Vec<JoinHandle<()>> {
    (0..WORKERS)
        .map(|_| {
            let app = app.clone();
            std::thread::spawn(move || {
                while let Ok(request) = app.http.recv() {
                    app.handle(request);
                }
            })
        })
        .collect()
}

pub fn serve(host: &str, port: u16) -> Result<(), Error> {
    let app = make_server(host, port)?;
    if !has_password() {
        log::warn!("no dashboard password yet; run: gneh3 password");
    }
    log::info!("dashboard on http://{host}:{port}");
    for worker in start(&app) {
        let _ = worker.join();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpStream;
    use std::sync::OnceLock;

    struct Answer {
        status: u16,
        headers: String,
        body: Vec<u8>,
    }

    fn base() -> u16 {
        static PORT: OnceLock<u16> = OnceLock::new();
        *PORT.get_or_init(|| {
            crate::auth::set_password("dashboard-pw").unwrap();
            let legacy = json!({"city": "Paris"});
            cfg::save_config(&cfg::default_config(legacy.as_object().unwrap())).unwrap();
            let app = make_server("127.0.0.1", 0).unwrap();
            let port = app.http.server_addr().to_ip().unwrap().port();
            std::mem::forget(start(&app));
            port
        })
    }

    fn good() -> String {
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("me:dashboard-pw"))
    }

    fn call(method: &str, path: &str, body: Option<&Value>, headers: &[(&str, &str)]) -> Answer {
        let port = base();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        let data = body.map(|b| serde_json::to_vec(b).unwrap()).unwrap_or_default();
        let mut text = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Host")) {
            text += &format!("Host: 127.0.0.1:{port}\r\n");
        }
        if body.is_some() {
            text += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", data.len());
        }
        for (k, v) in headers {
            text += &format!("{k}: {v}\r\n");
        }
        text += "\r\n";
        stream.write_all(text.as_bytes()).unwrap();
        stream.write_all(&data).unwrap();
        let mut raw = vec![];
        stream.read_to_end(&mut raw).unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        Answer { status, headers: head, body: raw[split + 4..].to_vec() }
    }

    fn json_of(answer: &Answer) -> Value {
        serde_json::from_slice(&answer.body).unwrap()
    }

    #[test]
    fn password_is_required() {
        let answer = call("GET", "/", None, &[]);
        assert_eq!(answer.status, 401);
        assert!(answer.headers.contains("WWW-Authenticate: Basic"));
        let bad = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode("me:nope"));
        assert_eq!(call("GET", "/api/state", None, &[("Authorization", &bad)]).status, 401);
    }

    #[test]
    fn pages_and_state() {
        let auth = good();
        let answer = call("GET", "/", None, &[("Authorization", &auth)]);
        assert_eq!(answer.status, 200);
        assert!(String::from_utf8_lossy(&answer.body).contains("app.js"));
        assert!(answer.headers.contains("frame-ancestors 'none'"));
        assert!(answer.headers.contains("Server: gneh3"));
        assert_eq!(call("GET", "/app.js", None, &[("Authorization", &auth)]).status, 200);
        assert_eq!(call("GET", "/../config.rs", None, &[("Authorization", &auth)]).status, 404);
        let font = call("GET", "/font.ttf", None, &[("Authorization", &auth)]);
        assert_eq!(font.status, 200);
        assert!(font.headers.contains("Content-Type: font/ttf"));
        let state = json_of(&call("GET", "/api/state", None, &[("Authorization", &auth)]));
        assert!(state["plugins"].as_array().unwrap().iter().any(|p| p["id"] == "weather"));
        let colors = |key: &str| state["panels"].as_array().unwrap().iter().find(|p| p["key"] == key).unwrap()["colors"].clone();
        assert!(!colors("waveshare_7in3e").as_array().unwrap().contains(&json!("orange")));
        assert!(colors("waveshare_7in3f").as_array().unwrap().contains(&json!("orange")));
        assert_eq!(call("HEAD", "/", None, &[("Authorization", &auth)]).body.len(), 0);
    }

    #[test]
    fn changes_need_the_custom_header_and_same_origin() {
        let auth = good();
        let mut config = json_of(&call("GET", "/api/state", None, &[("Authorization", &auth)]))["config"].clone();
        let body = json!({"config": config});
        assert_eq!(call("POST", "/api/config", Some(&body), &[("Authorization", &auth)]).status, 403);
        let evil = call("POST", "/api/config", Some(&body), &[("Authorization", &auth), ("X-Gneh3", "1"), ("Origin", "http://evil.example")]);
        assert_eq!(evil.status, 403);
        config["screens"][0]["name"] = json!("Renamed");
        let answer = call("POST", "/api/config", Some(&json!({"config": config})), &[("Authorization", &auth), ("X-Gneh3", "1")]);
        assert_eq!(answer.status, 200);
        assert_eq!(cfg::load_config()["screens"][0]["name"], "Renamed");
        let answer = call("POST", "/api/config", Some(&json!({"config": {"screens": []}})), &[("Authorization", &auth), ("X-Gneh3", "1")]);
        assert_eq!(answer.status, 400);
        assert!(json_of(&answer)["error"].as_str().unwrap().contains("at least one screen"));
    }

    #[test]
    fn a_negative_length_is_refused() {
        let auth = good();
        let headers = [("Authorization", auth.as_str()), ("X-Gneh3", "1"), ("Content-Type", "application/json"), ("Content-Length", "-1")];
        assert_eq!(call("POST", "/api/config", None, &headers).status, 400);
    }

    #[test]
    fn preview_returns_a_picture() {
        let auth = good();
        let config = cfg::load_config();
        let body = json!({"config": config, "screen": config["screens"][0]["id"], "demo": true});
        let answer = call("POST", "/api/preview", Some(&body), &[("Authorization", &auth), ("X-Gneh3", "1")]);
        assert_eq!(answer.status, 200);
        let result = json_of(&answer);
        assert_eq!(result["problems"], json!([]));
        assert!(result["image"].as_str().unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn updates_are_only_for_the_home_network() {
        let auth = good();
        let answer = call("GET", "/api/update", None, &[("Authorization", &auth)]);
        assert_eq!(answer.status, 200);
        assert_eq!(json_of(&answer)["version"], env!("CARGO_PKG_VERSION"));
        // a website that pointed its own name at the Pi
        let rebound = call("GET", "/api/update", None, &[("Authorization", &auth), ("Host", "evil.example")]);
        assert_eq!(rebound.status, 403);
        let body = json!({});
        let rebound = call("POST", "/api/update/install", Some(&body), &[("Authorization", &auth), ("X-Gneh3", "1"), ("Host", "evil.example:80")]);
        assert_eq!(rebound.status, 403);
        // asking needs the same handshake as any change
        assert_eq!(call("POST", "/api/update/install", Some(&body), &[("Authorization", &auth)]).status, 403);
        // and the root service set up by install.sh, which this test machine doesn't have
        let answer = call("POST", "/api/update/install", Some(&body), &[("Authorization", &auth), ("X-Gneh3", "1")]);
        assert_eq!(answer.status, 400);
        assert!(!cfg::data_dir().join(update::REQUEST).exists());
    }

    #[test]
    fn what_counts_as_home() {
        for host in ["gneh3", "gneh3:8080", "gneh3.local", "GNEH3.LAN.", "192.168.1.50", "10.0.0.5:80", "[fe80::1]:80", "127.0.0.1:8080"] {
            assert!(is_local_host(host), "{host}");
        }
        for host in ["evil.example", "gneh3.example.com", "8.8.8.8", "[2001:db8::1]:80", "", "a b", "100.64.0.1"] {
            assert!(!is_local_host(host), "{host}");
        }
        assert!(is_local_ip("::ffff:192.168.0.9".parse().unwrap()));
        assert!(is_local_ip("fd12::1".parse().unwrap()));
        assert!(!is_local_ip("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn show_respects_the_rest_between_refreshes() {
        let auth = good();
        let mut state = cfg::load_state();
        state.insert("last_refresh".into(), json!(crate::now_seconds()));
        cfg::save_state(&state).unwrap();
        let config = cfg::load_config();
        let body = json!({"screen": config["screens"][0]["id"]});
        let answer = call("POST", "/api/show", Some(&body), &[("Authorization", &auth), ("X-Gneh3", "1")]);
        assert_eq!(answer.status, 429);
        assert!(json_of(&answer)["wait"].as_i64().unwrap() > 0);
    }
}
