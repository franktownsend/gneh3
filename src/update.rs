// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Updating from the dashboard, without trusting the dashboard, the network or GitHub.
//!
//! - **Releases are signed at home.** `release.sh` builds the binaries, writes a manifest
//!   (`gneh3-update.json`: the version, and each binary's size and SHA-256) and signs the
//!   manifest's exact bytes with an Ed25519 key that never leaves your computer. The public
//!   half is built into every binary, from `src/release-key.pub`.
//! - **The dashboard can only ask.** It runs as an ordinary user that can't write to
//!   /opt/gneh3. It can fetch the latest manifest and check its signature, and leave a
//!   one-word note ("install" or "rollback") in its own data folder. It does either only for
//!   someone on the local network (see web.rs).
//! - **A root service does the work and trusts nothing it's handed.** systemd starts
//!   gneh3-upgrade when the note appears. It reads one word, then fetches the manifest and the
//!   binary itself, checks the signature, refuses anything that isn't newer, checks the size
//!   and SHA-256, makes sure the new binary runs, keeps the old one as gneh3.prev, swaps them,
//!   restarts the dashboard, and swaps back if the dashboard doesn't stay up.
//!
//! So whoever controls GitHub, the Wi-Fi or the dashboard password can, at worst, install one
//! of your own releases that's newer than this one, or go back one. Never their own code.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::Error;
use crate::config::{hex, random_hex, read_json};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest/download");
const PUBLIC_KEY: &str = include_str!("release-key.pub");
const MANIFEST: &str = "gneh3-update.json";
const MAX_MANIFEST: u64 = 64 * 1024;
const MAX_BINARY: u64 = 64 * 1024 * 1024; // today's are about 7 MB
const APP_DIR: &str = "/opt/gneh3";
const STATE_DIR: &str = "/var/lib/gneh3-update"; // root's; the dashboard can read the status in it
/// The note the dashboard leaves in its data folder for the root service.
pub const REQUEST: &str = "update-request";
/// There once install.sh has set up the root service.
const HELPER: &str = "/etc/systemd/system/gneh3-upgrade.path";
const DASHBOARD: &str = "gneh3-web.service";
/// What the root service reports while it works. Anything else means it finished.
const WORKING: [&str; 4] = ["checking", "downloading", "installing", "restarting"];

/// The name releases use for this machine: aarch64 (64-bit Pi OS) or armv7 (32-bit).
pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "arm" => "armv7",
        other => other,
    }
}

fn version_parts(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Strictly newer, by major.minor.patch. Anything that doesn't parse is never newer.
pub fn is_newer(candidate: &str, than: &str) -> bool {
    matches!((version_parts(candidate), version_parts(than)), (Some(a), Some(b)) if a > b)
}

fn public_key() -> Result<[u8; 32], Error> {
    base64::engine::general_purpose::STANDARD
        .decode(PUBLIC_KEY.trim())
        .ok()
        .and_then(|key| <[u8; 32]>::try_from(key).ok())
        .ok_or_else(|| Error::value("this build has no release key, so it can't update itself"))
}

/// A release whose manifest carried a good signature.
pub struct Release {
    pub version: String,
    pub notes: String,
    files: Map<String, Value>,
}

struct Binary {
    file: String,
    size: u64,
    sha256: String,
}

impl Release {
    fn binary(&self, arch: &str) -> Option<Binary> {
        let entry = self.files.get(arch)?;
        let file = entry.get("file")?.as_str()?.to_string();
        // Signed, so it's ours. It still goes into a URL, so it has to look like a file name.
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        if file.is_empty() || file.starts_with('.') || !file.chars().all(plain) {
            return None;
        }
        let sha256 = entry.get("sha256")?.as_str()?.to_ascii_lowercase();
        if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(Binary { file, size: entry.get("size")?.as_u64()?, sha256 })
    }

    /// What the dashboard shows after "Check for updates".
    pub fn info(&self) -> Value {
        json!({"version": self.version, "notes": self.notes, "newer": is_newer(&self.version, VERSION),
               "for_this_pi": self.binary(arch()).is_some()})
    }
}

/// The manifest, if and only if the signature over its exact bytes is good.
fn verify(manifest: &[u8], signature: &[u8], key: &[u8; 32]) -> Result<Release, Error> {
    let unsigned = || Error::value("the update isn't signed with the release key, so it wasn't touched");
    let text = std::str::from_utf8(signature).map_err(|_| unsigned())?;
    let signature = base64::engine::general_purpose::STANDARD.decode(text.trim()).map_err(|_| unsigned())?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(manifest, &signature)
        .map_err(|_| unsigned())?;
    let broken = || Error::value("the update's manifest is signed but doesn't make sense");
    let value: Value = serde_json::from_slice(manifest).map_err(|_| broken())?;
    if value.get("name").and_then(Value::as_str) != Some("gneh3") {
        return Err(broken());
    }
    let version = value.get("version").and_then(Value::as_str).filter(|v| version_parts(v).is_some()).ok_or_else(broken)?;
    let files = value.get("files").and_then(Value::as_object).ok_or_else(broken)?.clone();
    let notes = value.get("notes").and_then(Value::as_str).unwrap_or("").chars().take(2000).collect();
    Ok(Release { version: version.to_string(), notes, files })
}

/// Where releases come from. GNEH3_UPDATE_URL can point at a mirror or a test server: it
/// changes where the files come from, never what gets installed. The signature decides that.
fn source() -> String {
    let url = std::env::var("GNEH3_UPDATE_URL").ok().filter(|url| !url.is_empty());
    url.unwrap_or_else(|| RELEASES.to_string()).trim_end_matches('/').to_string()
}

fn is_loopback(url: &str) -> bool {
    let host = url.strip_prefix("http://").and_then(|rest| rest.split(['/', ':']).next()).unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost")
}

/// Download into `out`, refusing more than `limit` bytes. HTTPS only, redirects included;
/// plain HTTP only from this machine, for tests.
fn fetch(url: &str, limit: u64, timeout: u64, out: &mut dyn Write) -> Result<u64, Error> {
    let https = url.starts_with("https://");
    if !https && !is_loopback(url) {
        return Err(Error::value("updates only come over HTTPS"));
    }
    let mut response = crate::plugins::agent_with(timeout, https).get(url).call()?;
    let mut body = response.body_mut().as_reader().take(limit + 1);
    let copied = std::io::copy(&mut body, out)?;
    if copied > limit {
        return Err(Error::value("a download was bigger than it should be"));
    }
    Ok(copied)
}

fn latest_from(base: &str, key: &[u8; 32]) -> Result<Release, Error> {
    let mut manifest = vec![];
    fetch(&format!("{base}/{MANIFEST}"), MAX_MANIFEST, 30, &mut manifest)?;
    let mut signature = vec![];
    fetch(&format!("{base}/{MANIFEST}.sig"), 1024, 30, &mut signature)?;
    verify(&manifest, &signature, key)
}

/// The latest release, signature checked. Nothing is downloaded but the manifest.
pub fn latest() -> Result<Release, Error> {
    latest_from(&source(), &public_key()?).map_err(|error| match error.kind {
        "HTTPError" if error.message.contains("404") => Error::value("no release has been published yet"),
        _ => error,
    })
}

/// Where the root service works. Tests use temporary folders instead.
struct Places {
    app: PathBuf,
    state: PathBuf,
    base: String,
    key: [u8; 32],
    arch: String,
}

impl Places {
    fn current(&self) -> PathBuf {
        self.app.join("gneh3")
    }

    fn previous(&self) -> PathBuf {
        self.app.join("gneh3.prev")
    }

    fn temp(&self, what: &str) -> PathBuf {
        self.app.join(format!(".gneh3-{what}-{}", random_hex(4)))
    }
}

/// Ask a binary its version, the way clap prints it: "gneh3 3.1.0".
fn version_of(path: &Path) -> Result<String, Error> {
    let mut tries = 0;
    let output = loop {
        match Command::new(path).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output() {
            // "text file busy": another thread forked while this file was still open for writing
            Err(error) if error.raw_os_error() == Some(libc::ETXTBSY) && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => break other?,
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    match text.trim().strip_prefix("gneh3 ") {
        Some(version) if output.status.success() && version_parts(version).is_some() => Ok(version.to_string()),
        _ => Err(Error::value(format!("{} doesn't run here", path.display()))),
    }
}

/// Writes through to a file and hashes what went by.
struct Hashing {
    file: fs::File,
    hasher: Sha256,
}

impl Write for Hashing {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<(), Error> {
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
    let _ = (path, mode);
    Ok(())
}

fn download(url: &str, binary: &Binary, path: &Path) -> Result<(), Error> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o700);
    let mut out = Hashing { file: options.open(path)?, hasher: Sha256::new() };
    let size = fetch(url, binary.size, 900, &mut out)?;
    if size != binary.size || hex(&out.hasher.finalize()) != binary.sha256 {
        return Err(Error::value("the download doesn't match the signed manifest, so it wasn't installed"));
    }
    out.file.sync_all()?;
    Ok(())
}

/// Put `new` in place, keeping the current binary as gneh3.prev. Every step is a link or a
/// rename, so /opt/gneh3/gneh3 is always there for the hourly timer, old or new.
fn swap_in(p: &Places, new: &Path) -> Result<(), Error> {
    let current = p.current();
    if current.exists() {
        let keep = p.temp("prev");
        fs::hard_link(&current, &keep)?;
        fs::rename(&keep, p.previous())?;
    }
    fs::rename(new, &current)?;
    Ok(())
}

/// Trade places: gneh3 becomes gneh3.prev and the other way round.
fn swap_back(p: &Places) -> Result<(), Error> {
    let keep = p.temp("swap");
    fs::hard_link(p.current(), &keep)?;
    if let Err(error) = fs::rename(p.previous(), p.current()) {
        let _ = fs::remove_file(&keep);
        return Err(error.into());
    }
    fs::rename(&keep, p.previous())?;
    Ok(())
}

/// The root service's progress, for the dashboard: readable by everyone, written whole.
fn report(p: &Places, step: &str, message: &str) {
    let mut status = json!({"step": step, "message": message, "time": crate::now_seconds()});
    if !WORKING.contains(&step) {
        if let Ok(version) = version_of(&p.previous()) {
            status["previous"] = json!(version);
        }
    }
    let tmp = p.state.join(format!(".status-{}.tmp", random_hex(4)));
    let written = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o644);
        options.open(&tmp)?.write_all(status.to_string().as_bytes())?;
        fs::rename(&tmp, p.state.join("status.json"))
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        log::warn!("couldn't write the update status: {error}");
    }
}

/// Install the latest release if it's newer than `current`.
fn install(p: &Places, current: &str, restart: &dyn Fn() -> Result<(), Error>) -> Result<String, Error> {
    report(p, "checking", "Looking for the latest release");
    let release = latest_from(&p.base, &p.key)?;
    if !is_newer(&release.version, current) {
        return Ok(format!("Already up to date: {current} is the latest"));
    }
    let binary = release
        .binary(&p.arch)
        .ok_or_else(|| Error::value(format!("{} has nothing for this Pi ({})", release.version, p.arch)))?;
    if binary.size > MAX_BINARY {
        return Err(Error::value("that release is suspiciously big, so it wasn't installed"));
    }
    let new = p.temp("new");
    let ready = (|| {
        report(p, "downloading", &format!("Downloading {}", release.version));
        download(&format!("{}/{}", p.base, binary.file), &binary, &new)?;
        set_mode(&new, 0o755)?;
        if version_of(&new)? != release.version {
            return Err(Error::value("the new binary gives a different version than its manifest"));
        }
        report(p, "installing", &format!("Installing {}", release.version));
        swap_in(p, &new)
    })();
    if let Err(error) = ready {
        let _ = fs::remove_file(&new);
        return Err(error);
    }
    report(p, "restarting", "Restarting the dashboard");
    if let Err(error) = restart() {
        fs::rename(p.previous(), p.current())?; // the old one, back where it was
        let _ = restart();
        return Err(Error::value(format!("{} didn't start ({error}), so it's back on {current}", release.version)));
    }
    Ok(format!("Updated to {}", release.version))
}

/// Go back to the binary from before the last update (and keep the newer one, to come back to).
fn rollback(p: &Places, restart: &dyn Fn() -> Result<(), Error>) -> Result<String, Error> {
    let earlier = version_of(&p.previous()).map_err(|_| Error::value("there's no earlier version to go back to"))?;
    report(p, "installing", &format!("Switching to {earlier}"));
    swap_back(p)?;
    report(p, "restarting", "Restarting the dashboard");
    if let Err(error) = restart() {
        swap_back(p)?;
        let _ = restart();
        return Err(Error::value(format!("{earlier} didn't start ({error}), so nothing changed")));
    }
    Ok(format!("Switched to {earlier}"))
}

fn systemctl(args: &[&str]) -> Option<String> {
    let output = Command::new("systemctl").args(args).stdin(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Restart the dashboard and make sure it stays up. If it crashed on startup, systemd would
/// start it again 5 seconds later, which shows as a different start time.
fn restart_dashboard() -> Result<(), Error> {
    systemctl(&["restart", DASHBOARD]).ok_or_else(|| Error::value("systemctl couldn't restart it"))?;
    let started = || systemctl(&["show", "--property=ActiveEnterTimestampMonotonic", "--value", DASHBOARD]);
    let first = started();
    std::thread::sleep(Duration::from_secs(12));
    let up = systemctl(&["is-active", DASHBOARD]).as_deref() == Some("active");
    if up && first.is_some() && started() == first { Ok(()) } else { Err(Error::value("the dashboard didn't stay up")) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Install,
    Rollback,
}

/// Read and delete the dashboard's note. Its folder belongs to the dashboard's user, so: no
/// following links, no waiting on pipes, a few bytes at most, and only two exact words count.
fn take_request(path: &Path) -> Option<Action> {
    let mut word = String::new();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    if let Ok(file) = options.open(path) {
        if file.metadata().is_ok_and(|m| m.is_file()) {
            let _ = file.take(16).read_to_string(&mut word);
        }
    }
    let _ = fs::remove_file(path).or_else(|_| fs::remove_dir(path));
    match word.trim() {
        "install" => Some(Action::Install),
        "rollback" => Some(Action::Rollback),
        _ => None,
    }
}

/// One update at a time.
fn lock(dir: &Path) -> Result<fs::File, Error> {
    let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("lock"))?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(Error::value("an update is already running"));
        }
    }
    Ok(file)
}

/// `gneh3 self-update`: what the root service runs, and what you can run yourself with sudo.
pub fn run(request: Option<&Path>, rollback_to_previous: bool, check: bool) -> Result<u8, Error> {
    if check {
        let release = latest()?;
        if is_newer(&release.version, VERSION) {
            println!("{} is out (this is {VERSION}). Install it with: sudo gneh3 self-update", release.version);
            if !release.notes.is_empty() {
                println!("{}", release.notes);
            }
        } else {
            println!("Up to date: {VERSION}");
        }
        return Ok(0);
    }
    let action = match request {
        Some(path) => match take_request(path) {
            Some(action) => action,
            None => return Ok(0),
        },
        None if rollback_to_previous => Action::Rollback,
        None => Action::Install,
    };
    #[cfg(unix)]
    if unsafe { libc::geteuid() } != 0 {
        return Err(Error::value("updating needs root: sudo gneh3 self-update"));
    }
    let places = Places { app: APP_DIR.into(), state: STATE_DIR.into(), base: source(), key: public_key()?, arch: arch().into() };
    fs::create_dir_all(&places.state)?;
    let _one = lock(&places.state)?;
    let result = match action {
        Action::Install => install(&places, VERSION, &restart_dashboard),
        Action::Rollback => rollback(&places, &restart_dashboard),
    };
    match result {
        Ok(message) => {
            report(&places, "done", &message);
            println!("{message}");
            Ok(0)
        }
        Err(error) => {
            report(&places, "failed", &error.message);
            Err(error)
        }
    }
}

fn status() -> Map<String, Value> {
    read_json(&Path::new(STATE_DIR).join("status.json"))
}

fn working(status: &Map<String, Value>) -> bool {
    let step = status.get("step").and_then(Value::as_str).unwrap_or("");
    let time = status.get("time").and_then(Value::as_f64).unwrap_or(0.0);
    WORKING.contains(&step) && crate::now_seconds() - time < 900.0
}

/// What the dashboard shows about updates.
pub fn overview() -> Value {
    let status = status();
    let previous = Path::new(APP_DIR)
        .join("gneh3.prev")
        .is_file()
        .then(|| status.get("previous").cloned().unwrap_or(json!("the version before")));
    json!({"version": VERSION, "arch": arch(), "ready": Path::new(HELPER).exists() && public_key().is_ok(),
           "previous": previous, "status": status})
}

/// Leave the root service its one-word note. It checks everything else for itself.
pub fn ask(rollback_to_previous: bool) -> Result<(), Error> {
    if !Path::new(HELPER).exists() {
        return Err(Error::value("updating from here isn't set up on this Pi yet: run install.sh once more"));
    }
    if working(&status()) {
        return Err(Error::value("an update is already running"));
    }
    if rollback_to_previous && !Path::new(APP_DIR).join("gneh3.prev").is_file() {
        return Err(Error::value("there's no earlier version to go back to"));
    }
    let word = if rollback_to_previous { "rollback" } else { "install" };
    fs::write(crate::config::data_dir().join(REQUEST), word)?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::collections::HashMap;

    struct Keys {
        pair: Ed25519KeyPair,
        public: [u8; 32],
    }

    fn new_keys() -> Keys {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public = pair.public_key().as_ref().try_into().unwrap();
        Keys { pair, public }
    }

    fn b64(bytes: &[u8]) -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.encode(bytes).into_bytes()
    }

    /// A stand-in binary: all the installer asks of one is its version.
    fn binary(version: &str) -> Vec<u8> {
        format!("#!/bin/sh\necho 'gneh3 {version}'\n").into_bytes()
    }

    /// A signed release: the manifest, its signature, and a binary for this machine.
    fn release(keys: &Keys, version: &str, bytes: &[u8]) -> HashMap<String, Vec<u8>> {
        let name = format!("gneh3-{}", arch());
        let entry = json!({"file": name, "size": bytes.len(), "sha256": hex(&Sha256::digest(bytes))});
        let manifest = serde_json::to_vec(&json!({"name": "gneh3", "version": version, "notes": "Fresh paint.",
                                                   "files": {arch(): entry}}))
        .unwrap();
        let signature = b64(keys.pair.sign(&manifest).as_ref());
        HashMap::from([(MANIFEST.to_string(), manifest), (format!("{MANIFEST}.sig"), signature), (name, bytes.to_vec())])
    }

    /// A little web server for release files, on this machine only.
    fn serve(files: HashMap<String, Vec<u8>>) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let response = match files.get(request.url().trim_start_matches('/')) {
                    Some(bytes) => tiny_http::Response::from_data(bytes.clone()),
                    None => tiny_http::Response::from_data(vec![]).with_status_code(404),
                };
                let _ = request.respond(response);
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    /// An "installed" 3.0.0 in a temporary folder.
    fn places(keys: &Keys, base: String) -> Places {
        let root = std::env::temp_dir().join(format!("gneh3-update-test-{}", random_hex(4)));
        let p = Places { app: root.join("app"), state: root.join("state"), base, key: keys.public, arch: arch().into() };
        fs::create_dir_all(&p.app).unwrap();
        fs::create_dir_all(&p.state).unwrap();
        fs::write(p.current(), binary("3.0.0")).unwrap();
        set_mode(&p.current(), 0o755).unwrap();
        p
    }

    fn leftovers(p: &Places) -> usize {
        fs::read_dir(&p.app).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with('.')).count()
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("3.0.10", "3.0.9"));
        assert!(is_newer("4.0.0", "3.99.99"));
        assert!(!is_newer("3.0.0", "3.0.0"));
        assert!(!is_newer("2.9.9", "3.0.0"));
        assert!(!is_newer("3.1", "3.0.0"));
        assert!(!is_newer("3.1.0-beta", "3.0.0"));
        assert!(public_key().is_ok(), "src/release-key.pub should hold a key");
    }

    #[test]
    fn only_a_good_signature_counts() {
        let keys = new_keys();
        let files = release(&keys, "3.1.0", &binary("3.1.0"));
        let (manifest, signature) = (&files[MANIFEST], &files[&format!("{MANIFEST}.sig")]);
        let good = verify(manifest, signature, &keys.public).unwrap();
        assert_eq!(good.version, "3.1.0");
        assert!(good.binary(arch()).is_some());
        let mut tampered = manifest.clone();
        let at = tampered.windows(5).position(|w| w == b"3.1.0").unwrap();
        tampered[at] = b'9';
        assert!(verify(&tampered, signature, &keys.public).is_err());
        assert!(verify(manifest, signature, &new_keys().public).is_err(), "someone else's key");
        assert!(verify(manifest, b"not base64!", &keys.public).is_err());
        // properly signed, but not a gneh3 release
        let other = serde_json::to_vec(&json!({"name": "other", "version": "9.0.0", "files": {}})).unwrap();
        assert!(verify(&other, &b64(keys.pair.sign(&other).as_ref()), &keys.public).is_err());
    }

    #[test]
    fn installs_a_newer_release_and_goes_back() {
        let keys = new_keys();
        let p = places(&keys, serve(release(&keys, "3.1.0", &binary("3.1.0"))));
        assert_eq!(install(&p, "3.0.0", &|| Ok(())).unwrap(), "Updated to 3.1.0");
        assert_eq!(version_of(&p.current()).unwrap(), "3.1.0");
        assert_eq!(version_of(&p.previous()).unwrap(), "3.0.0");
        assert!(install(&p, "3.1.0", &|| Ok(())).unwrap().starts_with("Already up to date"));
        assert_eq!(rollback(&p, &|| Ok(())).unwrap(), "Switched to 3.0.0");
        assert_eq!(version_of(&p.current()).unwrap(), "3.0.0");
        assert_eq!(version_of(&p.previous()).unwrap(), "3.1.0");
        assert_eq!(leftovers(&p), 0);
        report(&p, "done", "Switched to 3.0.0");
        let status = read_json(&p.state.join("status.json"));
        assert_eq!(status["previous"], "3.1.0");
    }

    #[test]
    fn refuses_older_swapped_or_unsigned_releases() {
        let keys = new_keys();
        let p = places(&keys, serve(release(&keys, "2.9.0", &binary("2.9.0"))));
        assert!(install(&p, "3.0.0", &|| Ok(())).unwrap().starts_with("Already up to date"));
        assert!(!p.previous().exists());

        let mut files = release(&keys, "3.1.0", &binary("3.1.0"));
        files.insert(format!("gneh3-{}", arch()), binary("6.6.6")); // same size, different bytes
        let p = places(&keys, serve(files));
        assert!(install(&p, "3.0.0", &|| Ok(())).unwrap_err().message.contains("doesn't match"));
        assert_eq!(version_of(&p.current()).unwrap(), "3.0.0");
        assert_eq!(leftovers(&p), 0);

        let p = places(&keys, serve(release(&new_keys(), "3.1.0", &binary("3.1.0"))));
        assert!(install(&p, "3.0.0", &|| Ok(())).unwrap_err().message.contains("isn't signed"));
        assert_eq!(version_of(&p.current()).unwrap(), "3.0.0");

        let mut nothing = vec![];
        assert!(fetch("http://example.com/gneh3-update.json", 10, 5, &mut nothing).unwrap_err().message.contains("HTTPS"));
    }

    #[test]
    fn goes_back_by_itself_when_the_new_one_wont_stay_up() {
        let keys = new_keys();
        let p = places(&keys, serve(release(&keys, "3.1.0", &binary("3.1.0"))));
        let error = install(&p, "3.0.0", &|| Err(Error::value("crashed"))).unwrap_err();
        assert!(error.message.contains("back on 3.0.0"), "{}", error.message);
        assert_eq!(version_of(&p.current()).unwrap(), "3.0.0");
        assert_eq!(leftovers(&p), 0);
    }

    #[test]
    fn the_dashboards_note_is_one_word_and_never_followed() {
        let dir = std::env::temp_dir().join(format!("gneh3-note-{}", random_hex(4)));
        fs::create_dir_all(&dir).unwrap();
        let note = dir.join(REQUEST);
        fs::write(&note, "install\n").unwrap();
        assert_eq!(take_request(&note), Some(Action::Install));
        assert!(!note.exists());
        fs::write(&note, "rollback").unwrap();
        assert_eq!(take_request(&note), Some(Action::Rollback));
        fs::write(&note, "install; rm -rf /").unwrap();
        assert_eq!(take_request(&note), None);
        // a link to a file that says "install" is not a note, and only the link goes away
        let elsewhere = dir.join("elsewhere");
        fs::write(&elsewhere, "install").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &note).unwrap();
        assert_eq!(take_request(&note), None);
        assert!(elsewhere.exists() && fs::symlink_metadata(&note).is_err());
        // a pipe would hang a careless reader forever
        let c = std::ffi::CString::new(note.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(take_request(&note), None);
        assert!(fs::symlink_metadata(&note).is_err());
    }
}
