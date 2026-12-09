// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Signs releases, on your own computer. Never shipped, never on the Pi. release.sh runs it:
//!
//!   release keygen KEY PUB             make a signing key (KEY, private) and its public half (PUB)
//!   release sign KEY PUB DIR [NOTES]   write DIR/gneh3-update.json for the binaries in DIR, and sign it
//!   release notices OUT                write the third-party notices every build carries
//!
//! The private key is readable only by you. Keep a copy somewhere offline: lose it and Pis stop
//! taking updates from the dashboard until each one gets install.sh again with a new key.

use std::fs;
use std::io::Write;
use std::path::Path;

use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Map, json};
use sha2::{Digest, Sha256};

const ARCHES: [&str; 3] = ["aarch64", "armv7", "x86_64"];

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn keygen(key: &Path, public: &Path) -> Result<(), String> {
    if key.exists() {
        return Err(format!("{} already exists. Not replacing a release key: Pis trust the old one.", key.display()));
    }
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|_| "no randomness to make a key with")?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|_| "the new key didn't load")?;
    if let Some(dir) = key.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(key).and_then(|mut f| f.write_all(pkcs8.as_ref())).map_err(|e| e.to_string())?;
    fs::write(public, format!("{}\n", b64(pair.public_key().as_ref()))).map_err(|e| e.to_string())?;
    println!("Private key: {} (only you can read it; back it up somewhere offline)", key.display());
    println!("Public key:  {} (goes in the repo and into every build)", public.display());
    Ok(())
}

fn sign(key: &Path, public: &Path, dir: &Path, notes: &str) -> Result<(), String> {
    let pkcs8 = fs::read(key).map_err(|e| format!("{}: {e}", key.display()))?;
    let pair = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|_| format!("{} isn't a release key", key.display()))?;
    let expected = fs::read_to_string(public).map_err(|e| format!("{}: {e}", public.display()))?;
    if b64(pair.public_key().as_ref()) != expected.trim() {
        return Err(format!("{} doesn't match {}: Pis would refuse this release", key.display(), public.display()));
    }
    let mut files = Map::new();
    for arch in ARCHES {
        let name = format!("gneh3-{arch}");
        if let Ok(bytes) = fs::read(dir.join(&name)) {
            files.insert(arch.into(), json!({"file": name, "size": bytes.len(), "sha256": hex(&Sha256::digest(&bytes))}));
        }
    }
    if files.is_empty() {
        return Err(format!("no gneh3-<arch> binaries in {}", dir.display()));
    }
    let version = env!("CARGO_PKG_VERSION");
    let arches: Vec<String> = files.keys().cloned().collect();
    let manifest = json!({"name": "gneh3", "version": version, "notes": notes, "files": files});
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(dir.join("gneh3-update.json"), &bytes).map_err(|e| e.to_string())?;
    fs::write(dir.join("gneh3-update.json.sig"), format!("{}\n", b64(pair.sign(&bytes).as_ref()))).map_err(|e| e.to_string())?;
    println!("Signed {version} for {}", arches.join(", "));
    Ok(())
}

/// The targets release builds are made for (see build.sh).
const TARGETS: [&str; 2] = ["aarch64-unknown-linux-musl", "armv7-unknown-linux-musleabihf"];
const RULE: &str = "--------------------------------------------------------------------------------";

/// Every crate compiled into a release build: what `cargo metadata` resolves for each
/// target, following only normal dependencies (build scripts and dev tools don't end up
/// in the program), and leaving out proc macros, which only run while compiling.
fn shipped_crates() -> Result<Vec<serde_json::Value>, String> {
    let mut shipped = std::collections::BTreeMap::new();
    for target in TARGETS {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let output = std::process::Command::new(cargo)
            .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", target])
            .output()
            .map_err(|e| format!("cargo metadata: {e}"))?;
        if !output.status.success() {
            return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&output.stderr)));
        }
        let meta: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
        let packages: std::collections::HashMap<&str, &serde_json::Value> =
            meta["packages"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
        let nodes: std::collections::HashMap<&str, &serde_json::Value> =
            meta["resolve"]["nodes"].as_array().into_iter().flatten().filter_map(|n| Some((n["id"].as_str()?, n))).collect();
        let root = meta["resolve"]["root"].as_str().ok_or("cargo metadata named no root package")?;
        let mut todo = vec![root];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            for dep in nodes.get(id).and_then(|n| n["deps"].as_array()).into_iter().flatten() {
                let normal = dep["dep_kinds"].as_array().into_iter().flatten().any(|k| k["kind"].is_null());
                if let (true, Some(pkg)) = (normal, dep["pkg"].as_str()) {
                    todo.push(pkg);
                }
            }
            let Some(package) = packages.get(id) else { continue };
            let proc_macro = package["targets"].as_array().into_iter().flatten().any(|t| {
                t["kind"].as_array().into_iter().flatten().any(|k| k == "proc-macro")
            });
            if id != root && !proc_macro {
                let key = format!("{} {}", package["name"].as_str().unwrap_or(""), package["version"].as_str().unwrap_or(""));
                shipped.insert(key, (*package).clone());
            }
        }
    }
    Ok(shipped.into_values().collect())
}

/// The license files a crate ships, read whole.
fn license_texts(package: &serde_json::Value) -> Vec<String> {
    let Some(dir) = package["manifest_path"].as_str().map(Path::new).and_then(Path::parent) else {
        return vec![];
    };
    let mut names: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            let upper = name.to_uppercase();
            ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"].iter().any(|p| upper.starts_with(p))
        })
        .collect();
    if let Some(extra) = package["license_file"].as_str() {
        names.push(extra.to_string());
    }
    names.sort();
    names.dedup();
    names
        .iter()
        .filter_map(|name| fs::read_to_string(dir.join(name)).ok())
        .map(|t| t.replace("\r\n", "\n").trim().to_string())
        .collect()
}

/// Write the notices every release build has to carry: the font's license, a list of the
/// crates with where to get each one's source, then every license file they ship. A text
/// that several crates ship word for word is written once, with all their names.
fn notices(out: &Path) -> Result<(), String> {
    let font = fs::read_to_string("fonts/OFL.txt").map_err(|e| format!("fonts/OFL.txt: {e}"))?;
    let font = font.replace("\r\n", "\n");
    let crates = shipped_crates()?;
    let mut list = String::new();
    let mut texts: Vec<(String, Vec<String>)> = vec![];
    for package in &crates {
        let (name, version) = (package["name"].as_str().unwrap_or(""), package["version"].as_str().unwrap_or(""));
        let license = package["license"].as_str().unwrap_or("see its source");
        list.push_str(&format!("{name} {version} ({license}): https://crates.io/crates/{name}/{version}\n"));
        let files = license_texts(package);
        if files.is_empty() {
            list.push_str("    (ships no license file; its license is named in its source)\n");
        }
        for file in files {
            // The same license wrapped differently is still the same license.
            let same = |other: &str| other.split_whitespace().eq(file.split_whitespace());
            let who = format!("{name} {version}");
            match texts.iter_mut().find(|(t, _)| same(t)) {
                Some((_, names)) => names.push(who),
                None => texts.push((file, vec![who])),
            }
        }
    }
    let mut text = format!(
        "gneh3 third-party notices\n\n\
         gneh3 is (c) 2026 PHRANK INDUSTRIES, under the PolyForm Noncommercial License 1.0.0:\n\
         {}/blob/main/LICENSE.md\n\n\
         Built into it are the following, each under its own license.\n\n\
         {RULE}\nIBM Plex Mono Bold (the font)\n{RULE}\n\n{}\n\n\
         {RULE}\nRust crates, and where to get their source\n{RULE}\n\n{list}",
        env!("CARGO_PKG_REPOSITORY"),
        font.trim()
    );
    for (body, names) in &texts {
        text.push_str(&format!("\n{RULE}\nThe license of: {}\n{RULE}\n\n{body}\n", names.join(", ")));
    }
    fs::write(out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("Wrote {} ({} crates, {} license texts)", out.display(), crates.len(), texts.len());
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["keygen", key, public] => keygen(Path::new(key), Path::new(public)),
        ["sign", key, public, dir, notes @ ..] => sign(Path::new(key), Path::new(public), Path::new(dir), &notes.join(" ")),
        ["notices", out] => notices(Path::new(out)),
        _ => Err("usage: release keygen KEY PUB | release sign KEY PUB DIR [NOTES] | release notices OUT".into()),
    };
    if let Err(message) = result {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
