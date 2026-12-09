// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Today's date in big block digits.

use chrono::Datelike;
use serde_json::{Value, json};

use super::Context;
use crate::Error;
use crate::quirks::{head, len};
use crate::render::big_width;

pub const NAME: &str = "Date";
pub const DESCRIPTION: &str = "Today's day number in big digits, with the weekday and month.";

pub fn settings() -> Vec<Value> {
    vec![json!({"key": "color", "label": "Digit color", "type": "select",
                "options": ["accent", "white", "yellow", "red", "green", "blue", "orange"], "default": "accent",
                "help": "The first one follows the screen's highlight color."})]
}

pub fn render(ctx: &mut Context) -> Result<(), Error> {
    let now = ctx.now;
    let color = ctx.text_setting("color");
    let g = ctx.frame("Today", Some(&now.year().to_string()), "line");
    let c = &mut ctx.canvas;
    let day = now.day().to_string();
    let weekday = now.format("%A").to_string().to_uppercase();
    let month = now.format("%B").to_string().to_uppercase();
    let height = g.bottom - 1.5;
    let room = g.cols >= big_width(&day) as i64 + 6;
    let start = g.center_col(big_width(&day) as f64 - 1.0);
    if room && height >= 7.6 {
        // big day, weekday, month
        let top = 1.2 + (height - 7.6) / 2.0;
        g.big(c, start, top, &day, &color);
        // WEDNESDAY in a narrow box becomes WED, not WEDNES
        let fit = |word: &str| if len(word) <= g.cols - 4 { word.to_string() } else { head(word, 3) };
        g.put_center(c, top + 5.4, &fit(&weekday), "white");
        g.put_center(c, top + 6.6, &fit(&month), "white");
    } else if room && height >= 6.4 {
        // big day, then one line
        let top = 1.2 + (height - 6.4) / 2.0;
        g.big(c, start, top, &day, &color);
        let line = if len(&weekday) + 4 <= g.cols - 4 {
            format!("{weekday} {}", head(&month, 3))
        } else {
            format!("{} {}", head(&weekday, 3), head(&month, 3))
        };
        g.put_center(c, top + 5.4, &line, "white");
    } else {
        let text = format!("{} {} {day}", head(&weekday, 3), head(&month, 3));
        g.put_center(c, (g.bottom / 2.0).max(1.2), &text, &color);
    }
    Ok(())
}
