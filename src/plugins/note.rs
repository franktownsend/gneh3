// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Any text you like: a reminder, a quote, the Wi-Fi password for guests.

use serde_json::{Value, json};

use super::Context;
use crate::Error;
use crate::quirks::head;
use crate::render::wrap;

pub const NAME: &str = "Note";
pub const DESCRIPTION: &str = "Your own text, wrapped to fit.";

pub fn settings() -> Vec<Value> {
    vec![
        json!({"key": "title", "label": "Title", "type": "text", "default": "Note"}),
        json!({"key": "text", "label": "Text", "type": "textarea", "default": "Write something in the dashboard."}),
        json!({"key": "color", "label": "Text color", "type": "select",
               "options": ["white", "accent", "yellow", "red", "green", "blue", "orange"], "default": "white"}),
    ]
}

pub fn render(ctx: &mut Context) -> Result<(), Error> {
    let title = ctx.text_setting("title");
    let (text, color) = (ctx.text_setting("text"), ctx.text_setting("color"));
    let g = ctx.frame(if title.is_empty() { "Note" } else { &title }, None, "line");
    let width = ((g.right() - 3.0) as i64).max(4);
    let mut lines = wrap(&text, width as usize);
    let room = ((g.bottom - 1.4) as i64).max(0) as usize;
    if lines.len() > room {
        lines.truncate(room);
        if let Some(last) = lines.last_mut() {
            *last = head(last, (width - 3).max(0)) + "...";
        }
    }
    for (i, line) in lines.iter().enumerate() {
        g.put(&mut ctx.canvas, 3.0, 1.3 + i as f64, line, &color);
    }
    Ok(())
}
