// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Small rules the screens depend on, kept exact so they always come out looking the
//! same: banker's rounding, line splitting, number and URL formatting.

use serde_json::Value;

/// Halves go to the even neighbor (banker's rounding).
pub fn round(x: f64) -> f64 {
    x.round_ties_even()
}

/// Halves go up.
pub fn round_half_up(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// The first n characters; a negative n drops that many from the end.
pub fn head(text: &str, n: i64) -> String {
    let len = text.chars().count() as i64;
    let n = if n < 0 { (len + n).max(0) } else { n.min(len) };
    text.chars().take(n as usize).collect()
}

pub fn len(text: &str) -> i64 {
    text.chars().count() as i64
}

/// Split at every kind of line break, with no empty line at the very end.
pub fn splitlines(text: &str) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut line));
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                lines.push(std::mem::take(&mut line));
            }
            _ => line.push(c),
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Whether a setting counts as on: not null, false, zero or empty.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// A JSON value as text: null, true and false come out as None, True and False.
pub fn str_of(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// A setting as text: text stays text, numbers are written out, nothing is "".
pub fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}

/// A setting as a number, from a number or from text like "12".
pub fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A number with `decimals` places and its thousands separated by commas.
pub fn thousands(value: f64, decimals: usize) -> String {
    let text = format!("{:.*}", decimals, value.abs());
    let (whole, rest) = match text.find('.') {
        Some(i) => text.split_at(i),
        None => (text.as_str(), ""),
    };
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let sign = if value < 0.0 && text.chars().any(|c| c.is_ascii_digit() && c != '0') { "-" } else { "" };
    format!("{sign}{out}{rest}")
}

/// URL-escape everything but letters, digits, _.-~ and the characters in `safe`.
pub fn quote(text: &str, safe: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~".contains(&b) || safe.as_bytes().contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// URL-escape a form value: spaces become +.
pub fn quote_plus(text: &str) -> String {
    quote(text, " ").replace(' ', "+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_and_text() {
        assert_eq!((round(0.5), round(1.5), round(2.5), round(-0.5)), (0.0, 2.0, 2.0, -0.0));
        assert_eq!(head("hello", -1), "hell");
        assert_eq!(head("hi", 5), "hi");
        assert_eq!(splitlines("a\n\nb\n"), vec!["a", "", "b"]);
        assert_eq!(thousands(60606.0, 0), "60,606");
        assert_eq!(thousands(1234567.891, 2), "1,234,567.89");
        assert_eq!(quote("^GSPC", "/"), "%5EGSPC");
        assert_eq!(quote_plus("New York"), "New+York");
    }
}
