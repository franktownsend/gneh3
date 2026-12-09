// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! The dashboard password, stored as a salted hash that only the service user can read.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;

use crate::Error;
use crate::config::{self as cfg, hex};

pub const ITERATIONS: u32 = 200_000; // slow on purpose: each guess costs a Pi Zero a real moment, and costs a guesser the same

pub fn auth_path() -> PathBuf {
    cfg::data_dir().join("auth.json")
}

fn derive(password: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, iterations, &mut out);
    out
}

pub fn set_password(password: &str) -> Result<(), Error> {
    let salt: [u8; 16] = cfg::random_bytes();
    let digest = derive(password, &salt, ITERATIONS);
    cfg::write_json(&auth_path(), &json!({"salt": hex(&salt), "hash": hex(&digest), "iterations": ITERATIONS}))
}

pub fn has_password() -> bool {
    cfg::read_json(&auth_path()).get("hash").is_some_and(crate::quirks::truthy)
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// Constant-time comparison, so how long a wrong answer takes says nothing about it.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn check_password(password: &str) -> bool {
    let saved = cfg::read_json(&auth_path());
    let text = |k: &str| saved.get(k).and_then(Value::as_str).and_then(unhex);
    let (Some(salt), Some(expected)) = (text("salt"), text("hash")) else { return false };
    let iterations = match saved.get("iterations") {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    let Some(iterations) = iterations.filter(|n| (1..=10_000_000).contains(n)) else { return false };
    same(&derive(password, &salt, iterations as u32), &expected)
}

/// Checks a browser's "Authorization: Basic ..." header.
///
/// Hashing the password is slow on purpose, so a header that passed is remembered (as a
/// keyed hash, not the password) until the password file changes. Passwords are checked
/// one at a time, so guessing can't go faster by sending many requests at once.
pub struct BasicAuth {
    key: [u8; 32],
    good: Mutex<(HashSet<[u8; 32]>, Option<SystemTime>)>,
    checking: Mutex<()>,
}

impl Default for BasicAuth {
    fn default() -> Self {
        BasicAuth { key: cfg::random_bytes(), good: Mutex::new((HashSet::new(), None)), checking: Mutex::new(()) }
    }
}

impl BasicAuth {
    fn fingerprint(&self, header: &str) -> [u8; 32] {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.key).expect("HMAC takes any key");
        mac.update(header.as_bytes());
        mac.finalize().into_bytes().into()
    }

    pub fn allowed(&self, header: Option<&str>) -> bool {
        let Some(encoded) = header.and_then(|h| h.strip_prefix("Basic ")) else { return false };
        let Ok(stamp) = std::fs::metadata(auth_path()).and_then(|m| m.modified()) else { return false };
        let mark = self.fingerprint(header.unwrap_or(""));
        {
            let mut good = self.good.lock().unwrap_or_else(|e| e.into_inner());
            if good.1 != Some(stamp) {
                // password changed: forget everything
                good.0.clear();
                good.1 = Some(stamp);
            }
            if good.0.contains(&mark) {
                return true;
            }
        }
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(encoded) else { return false };
        let Ok(decoded) = String::from_utf8(decoded) else { return false };
        let password = decoded.split_once(':').map(|(_, p)| p).unwrap_or("");
        let ok = {
            let _one_at_a_time = self.checking.lock().unwrap_or_else(|e| e.into_inner());
            check_password(password)
        };
        if ok {
            let mut good = self.good.lock().unwrap_or_else(|e| e.into_inner());
            if good.0.len() > 50 {
                good.0.clear();
            }
            good.0.insert(mark);
        }
        ok
    }
}
