// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Prices and the change over the last few hours (Yahoo Finance).

use chrono::Timelike;
use serde_json::{Value, json};

use super::Context;
use crate::Error;
use crate::quirks::{self, len, round};
use crate::render::{Canvas, TextGrid};

pub const NAME: &str = "Markets";
pub const DESCRIPTION: &str =
    "Prices and the recent change. Uses Yahoo Finance's free, unofficial data, which can be delayed or stop working.";

pub fn settings() -> Vec<Value> {
    vec![
        json!({"key": "symbols", "label": "Markets", "type": "text",
               "default": "Gold=GC=F, Silver=SI=F, Copper=HG=F, Bitcoin=BTC-USD, S&P 500=^GSPC",
               "help": "Name=Yahoo Finance symbol, separated by commas"}),
        json!({"key": "show", "label": "Show", "type": "select", "options": ["tickers", "names"], "default": "tickers",
               "help": "Tickers are shorter, like $XAU for gold and $SPX for the S&P 500."}),
        json!({"key": "hours", "label": "Change over (hours)", "type": "number", "default": 12, "min": 1, "max": 72}),
        json!({"key": "colors", "label": "Change boxes", "type": "select", "options": ["green/red", "white"],
               "default": "green/red"}),
    ]
}

// Short names for Yahoo symbols that don't say much on their own. XAU is X (money no country
// issues) plus Au, gold's chemical symbol: currency codes are secretly a chemistry pun.
const TICKERS: [(&str, &str); 16] = [
    ("GC=F", "XAU"),
    ("SI=F", "XAG"),
    ("HG=F", "HG"),
    ("PL=F", "XPT"),
    ("PA=F", "XPD"),
    ("CL=F", "WTI"),
    ("BZ=F", "BRENT"),
    ("NG=F", "NATGAS"),
    ("^GSPC", "SPX"),
    ("^DJI", "DJIA"),
    ("^IXIC", "NASDAQ"),
    ("^NDX", "NDX"),
    ("^RUT", "RUT"),
    ("^VIX", "VIX"),
    ("^FTSE", "FTSE"),
    ("^N225", "N225"),
];

/// GC=F -> XAU, BTC-USD -> BTC, ^GSPC -> SPX, AAPL -> AAPL.
pub fn ticker(symbol: &str) -> String {
    let mut symbol = symbol.trim().to_uppercase();
    if let Some((_, short)) = TICKERS.iter().find(|(s, _)| *s == symbol) {
        return short.to_string();
    }
    for end in ["=F", "=X", "-USD"] {
        if symbol.ends_with(end) && symbol.len() > end.len() {
            symbol.truncate(symbol.len() - end.len());
        }
    }
    quirks::head(symbol.trim_start_matches('^'), 7)
}

/// 'Gold=GC=F, Bitcoin=BTC-USD' -> [('GOLD', 'GC=F'), ...]. Only the first = separates.
pub fn parse_symbols(text: &str) -> Vec<(String, String)> {
    let mut pairs = vec![];
    for part in text.split(',') {
        if let Some((name, symbol)) = part.trim().split_once('=') {
            if !name.trim().is_empty() && !symbol.trim().is_empty() {
                pairs.push((quirks::head(&name.trim().to_uppercase(), 9), symbol.trim().to_string()));
            }
        }
    }
    pairs.truncate(8);
    pairs
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    pub price: Option<f64>,
    pub change: Option<f64>,
    pub points: Vec<f64>,
    pub closed: bool,
}

pub fn summarize(result: &Value, now: f64, hours: i64) -> Result<Row, Error> {
    let closes = result["indicators"]["quote"][0]["close"].as_array().cloned().unwrap_or_default();
    let stamps = result["timestamp"].as_array().cloned().unwrap_or_default();
    // Pair each price with the moment its 15-minute bar ended.
    let bars: Vec<(f64, f64)> = stamps
        .iter()
        .zip(&closes)
        .filter_map(|(t, c)| Some(((t.as_f64()? + 900.0).min(now), c.as_f64()?)))
        .collect();
    let last = bars.last().copied().ok_or_else(|| Error::new("IndexError", "no prices in the answer"))?;
    let price = result["meta"]["regularMarketPrice"].as_f64().filter(|p| *p != 0.0).unwrap_or(last.1);
    let start = now - hours as f64 * 3600.0;
    if last.0 <= start {
        // no trading in the window: stocks take weekends, Bitcoin doesn't believe in them
        return Ok(Row { price: Some(price), closed: true, ..Row::default() });
    }
    let first = bars.iter().filter(|(t, _)| *t <= start).map(|b| b.1).next_back().unwrap_or(bars[0].1);
    if first == 0.0 {
        return Err(Error::new("ZeroDivisionError", "float division by zero"));
    }
    let inside: Vec<f64> = bars.iter().filter(|(t, _)| *t > start).map(|b| b.1).collect();
    let mut points = vec![first];
    points.extend(&inside[..inside.len().saturating_sub(1)]);
    points.push(price);
    Ok(Row { price: Some(price), change: Some((price / first - 1.0) * 100.0), points, ..Row::default() })
}

fn fetch(ctx: &Context, pairs: &[(String, String)], hours: i64) -> Vec<Row> {
    let now = crate::now_seconds();
    pairs
        .iter()
        .map(|(name, symbol)| {
            // Yahoo's chart API: unofficial, undocumented, and still up. Don't make it weird.
            let url = format!("https://query1.finance.yahoo.com/v8/finance/chart/{}", quirks::quote(symbol, "/"));
            let answer = ctx
                .get_json(&url, &[("interval", "15m".into()), ("range", "5d".into())])
                .and_then(|raw| summarize(&raw["chart"]["result"][0], now, hours));
            match answer {
                Ok(row) => Row { name: name.clone(), ..row },
                Err(error) => {
                    log::warn!("markets: {name} failed: {error}");
                    Row { name: name.clone(), ..Row::default() }
                }
            }
        })
        .collect()
}

fn sample(pairs: &[(String, String)]) -> Vec<Row> {
    let examples = [(3674.2, Some(0.84)), (43.9, Some(-1.27)), (5.601, Some(0.31)), (60606.0, Some(-2.45)), (7297.49, None)];
    pairs
        .iter()
        .enumerate()
        .map(|(i, (name, _))| {
            let (price, change) = examples[i % examples.len()];
            Row { name: name.clone(), price: Some(price), change, points: vec![], closed: change.is_none() }
        })
        .collect()
}

/// Rounded to one decimal place, going by the exact decimal value.
fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

/// Like $3,674 or $43.90. To fit in `width` columns it shortens to $60.6K or $1.2M,
/// then drops decimals: $43.9, $61K.
pub fn format_price(value: Option<f64>, width: i64) -> String {
    let Some(value) = value else { return "--".into() };
    let tries = if value >= 1000.0 {
        let (size, unit) = [(1e9, "B"), (1e6, "M"), (1e3, "K")].into_iter().find(|(s, _)| value >= *s).unwrap();
        let short = value / size;
        vec![
            format!("${}", quirks::thousands(value, 0)),
            if round1(short) < 100.0 { format!("${short:.1}{unit}") } else { format!("${short:.0}{unit}") },
            format!("${short:.0}{unit}"),
        ]
    } else {
        vec![
            if value >= 10.0 { format!("${}", quirks::thousands(value, 2)) } else { format!("${value:.3}") },
            format!("${value:.2}"),
            format!("${value:.1}"),
            format!("${value:.0}"),
        ]
    };
    tries.iter().find(|t| len(t) <= width).unwrap_or(tries.last().unwrap()).clone()
}

/// The box with the change, or CLOSED / NO DATA.
#[allow(clippy::too_many_arguments)]
fn chip(c: &mut Canvas, g: &TextGrid, white_boxes: bool, start: f64, end: f64, y: f64, row: &Row, arrow: bool) {
    let (x1, y1) = g.at(start, y);
    let (x2, y2) = g.at(end, y + 1.0);
    let white = c.color("white");
    let Some(change) = row.change else {
        let note = if row.closed { "CLOSED" } else { "NO DATA" };
        c.outline_rect(x1, y1, x2, y2, white);
        g.put(c, (start + end) / 2.0 - len(note) as f64 / 2.0, y, note, "white");
        return;
    };
    if !white_boxes {
        let fill = c.color(if change >= 0.0 { "green" } else { "red" });
        c.fill_rect(x1, y1, x2, y2, fill);
    }
    c.outline_rect(x1, y1, x2, y2, white);
    let mut text = if change.abs() < 100.0 { format!("{:.2}%", change.abs()) } else { format!("{:.0}%", change.abs()) };
    if arrow {
        let (cx, cy) = (x1 + g.cw as i32, (y1 + y2).div_euclid(2));
        let half = round(g.ch * 0.28) as i32;
        let rise = if change >= 0.0 { half } else { -half };
        c.polygon(&[(cx - half, cy + rise), (cx + half, cy + rise), (cx, cy - rise)], white);
    } else {
        text = format!("{}{text}", if change >= 0.0 { "+" } else { "-" });
    }
    g.put_right(c, end - 0.4, y, &text, "white");
}

/// A line of small text at the top: UPDATED and the time, then `right` ending at column
/// `end`, leaving out what doesn't fit. Returns the row of `g` just below it.
fn header(ctx: &mut Context, g: &TextGrid, clock: &str, right: &str, end: f64) -> f64 {
    let small = TextGrid::new(ctx.rect, "small");
    let row = 0.5 + (1.5 * g.cw - 2.0) / small.ch; // as far below the top line as the text is from the side
    let to_small = |col: f64| (g.at(col, 0.0).0 as f64 - small.x) / small.cw;
    let (start, room) = (to_small(3.0), to_small(end) - to_small(3.0));
    let label = "UPDATED";
    let fits = |(with_label, with_right): &(bool, bool)| {
        let need = len(clock) + if *with_label { len(label) + 1 } else { 0 } + if *with_right { len(right) + 2 } else { 0 };
        need as f64 <= room
    };
    let choices = [(true, true), (true, false), (false, true), (false, false)];
    let (with_label, with_right) = choices.into_iter().find(fits).unwrap_or((false, false));
    let c = &mut ctx.canvas;
    let mut col = start;
    if with_label {
        small.put(c, col, row, label, "accent");
        col += len(label) as f64 + 1.0;
    }
    if len(clock) as f64 <= room {
        small.put(c, col, row, clock, "white");
    }
    if with_right {
        small.put_right(c, to_small(end), row, right, "white");
    }
    let bottom = small.at(0.0, row + 1.0).1 as f64;
    (bottom + 0.35 * g.ch - g.y) / g.ch
}

pub fn render(ctx: &mut Context) -> Result<(), Error> {
    let hours_setting = ctx.setting("hours").clone();
    let hours = if quirks::truthy(&hours_setting) {
        quirks::number(Some(&hours_setting))
            .ok_or_else(|| Error::value(format!("could not convert to a number: {}", quirks::str_of(&hours_setting))))?
    } else {
        12.0
    };
    let hours = hours.clamp(1.0, 72.0) as i64;
    let g = ctx.grid();
    let pairs = parse_symbols(&ctx.text_setting("symbols"));
    if g.rows < 4 || g.cols < 19 {
        g.put(&mut ctx.canvas, 3.0, 1.2, &quirks::head("TOO SMALL", (g.right() as i64 - 3).max(0)), "accent");
        return Ok(());
    }
    if pairs.is_empty() {
        g.put(&mut ctx.canvas, 3.0, 1.25, &quirks::head("ADD SOME MARKETS", g.cols - 4), "accent");
        return Ok(());
    }
    let mut rows = if ctx.demo { sample(&pairs) } else { fetch(ctx, &pairs, hours) };
    if ctx.text_setting("show") != "names" {
        for (row, (_, symbol)) in rows.iter_mut().zip(&pairs) {
            row.name = format!("${}", ticker(symbol)); // $XAU, like a cashtag
        }
    }
    let white_boxes = ctx.text_setting("colors") == "white";
    let chip_end = g.right();
    // Name, price and change on one line when they fit without touching. When they don't,
    // the name gets a line of its own, with the price and change below it.
    let name_w = rows.iter().map(|r| len(&r.name)).max().unwrap_or(0) as f64;
    let price_w = rows.iter().map(|r| len(&format_price(r.price, 99))).max().unwrap_or(0) as f64;
    let narrow = g.cols < 24 || chip_end - 7.2 - price_w - 0.6 < 3.0 + name_w + 1.0;
    let now = ctx.now;
    let hour = if now.hour() % 12 == 0 { 12 } else { now.hour() % 12 };
    let clock = format!("{hour}:{:02} {}", now.minute(), if now.hour() < 12 { "AM" } else { "PM" });
    let right = if narrow { format!("{hours}H") } else { format!("LAST {hours} HOURS") };
    let top = header(ctx, &g, &clock, &right, chip_end);
    let room = g.bottom - 0.3 - top; // rows left above the bottom line
    let c = &mut ctx.canvas;
    if narrow {
        let fits = (((room + 0.35) / 2.4) as i64).min(rows.len() as i64).max(1) as usize;
        let step = if fits > 1 { 2.8f64.min((room - 2.05) / (fits as f64 - 1.0)) } else { 0.0 };
        for (i, row) in rows.iter().take(fits).enumerate() {
            let y = top + i as f64 * step;
            g.put(c, 3.0, y, &row.name, "accent");
            g.put(c, 3.0, y + 1.05, &format_price(row.price, (chip_end - 7.2 - 0.8 - 3.0) as i64), "white");
            chip(c, &g, white_boxes, chip_end - 7.2, chip_end, y + 1.05, row, false);
        }
    } else {
        let fits = (((room + 0.12) / 1.12) as i64).min(rows.len() as i64).max(1) as usize;
        let step = if fits > 1 { 1.6f64.min((room - 1.0) / (fits as f64 - 1.0)) } else { 0.0 };
        let shown = &rows[..fits.min(rows.len())];
        let name_w = shown.iter().map(|r| len(&r.name)).max().unwrap_or(0) as f64;
        let prices: Vec<String> = shown.iter().map(|r| format_price(r.price, 99)).collect();
        let price_w = prices.iter().map(|p| len(p)).max().unwrap_or(0) as f64;
        let arrow = chip_end - 8.4 - 1.5 - price_w >= 3.0 + name_w + 1.0; // room for an arrow in the chip
        let chip_start = chip_end - if arrow { 8.4 } else { 7.2 };
        // prices line up on the right, next to the change, as close as 0.6 columns when tight
        let gap = chip_start - (3.0 + name_w + 1.0 + price_w);
        let price_end = chip_start - gap.clamp(0.6, 1.5);
        for (i, row) in shown.iter().enumerate() {
            let y = top + i as f64 * step;
            g.put(c, 3.0, y, &row.name, "accent");
            g.put_right(c, price_end, y, &prices[i], "white");
            chip(c, &g, white_boxes, chip_start, chip_end, y, row, arrow);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_shorten_to_fit() {
        let got: Vec<String> = [(Some(43.9), 99), (Some(43.9), 5), (Some(60606.0), 6), (Some(60606.0), 5), (Some(5.601), 5),
            (Some(99999.0), 6), (None, 2)]
            .iter()
            .map(|(v, w)| format_price(*v, *w))
            .collect();
        assert_eq!(got, ["$43.90", "$43.9", "$60.6K", "$61K", "$5.60", "$100K", "--"]);
    }

    #[test]
    fn tickers() {
        let got: Vec<String> = ["GC=F", "BTC-USD", "^GSPC", "aapl", "EURUSD=X", "^FCHI"].iter().map(|s| ticker(s)).collect();
        assert_eq!(got, ["XAU", "BTC", "SPX", "AAPL", "EURUSD", "FCHI"]);
    }

    #[test]
    fn names_may_contain_equals_signs_in_symbols() {
        assert_eq!(
            parse_symbols("Gold=GC=F, S&P 500=^GSPC, junk"),
            vec![("GOLD".into(), "GC=F".into()), ("S&P 500".into(), "^GSPC".into())]
        );
    }

    #[test]
    fn change_over_the_window() {
        let now = 1_000_000.0;
        let stamps: Vec<f64> = (0..80).map(|i| now - 20.0 * 3600.0 + i as f64 * 900.0).collect();
        let closes: Vec<f64> = (0..80).map(|i| 100.0 + i as f64).collect();
        let result = json!({"timestamp": stamps, "indicators": {"quote": [{"close": closes}]},
                            "meta": {"regularMarketPrice": 200}});
        let row = summarize(&result, now, 12).unwrap();
        let start = now - 12.0 * 3600.0;
        let before = stamps.iter().zip(&closes).filter(|(t, _)| **t + 900.0 <= start).map(|(_, c)| *c).next_back().unwrap();
        assert!((row.change.unwrap() - (200.0 / before - 1.0) * 100.0).abs() < 1e-9);
        assert_eq!(*row.points.last().unwrap(), 200.0);
    }

    #[test]
    fn closed_market() {
        let now = 1_000_000.0;
        let result = json!({"timestamp": [now - 30.0 * 3600.0], "indicators": {"quote": [{"close": [50]}]}, "meta": {}});
        let row = summarize(&result, now, 12).unwrap();
        assert_eq!((row.price, row.closed, row.change), (Some(50.0), true, None));
    }
}
