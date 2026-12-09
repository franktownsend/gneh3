// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! Current weather and the next three days, from Open-Meteo (free, no account).

use chrono::{Datelike, Duration, NaiveDate, Timelike};
use serde_json::{Value, json};

use super::{Context, num};
use crate::Error;
use crate::quirks::{self, head, len, round};
use crate::render::{PIXEL_STYLES, TextGrid, big_width, pixel_cols, pixel_text, wrap};

pub const NAME: &str = "Weather";
pub const DESCRIPTION: &str = "Current conditions and the next three days, drawn in ASCII art.";
const MAX_AGE: f64 = 12.0 * 3600.0; // show saved weather this long when offline; after that it's history, not weather

pub fn settings() -> Vec<Value> {
    vec![
        json!({"key": "city", "label": "City", "type": "text", "default": "",
               "help": "Add a state or country if the name is common, e.g. Portland, Oregon"}),
        json!({"key": "units", "label": "Units", "type": "select", "options": ["F", "C"], "default": "F"}),
    ]
}

/// The icons, as pixel art (see TextGrid::art): 24 pixels wide and up to 20 tall, which is
/// 12 columns by 5 rows, the height of the big digits. # % : . are white, from solid to
/// faint; @ & + , are the highlight color. Light comes from the upper left, so each
/// shape is shaded on its lower right, and things further away are fainter.
pub fn art(icon: &str) -> &'static [&'static str] {
    match icon {
        "sun" => &[
            "",
            "           @",
            "           @",
            "     @           @",
            "      @  @@@@@  @",
            "        @@@@@@@",
            "       @@@@@@@@@",
            "      @@@@@@@@@@+",
            "      @@@@@@@@@@+",
            "   @@ @@@@@@@@@@+ @@",
            "      @@@@@@@@@&+",
            "      @@@@@@@@&&+",
            "       @@@@@@&&+",
            "        &&&&&&+",
            "      @  +++++  @",
            "     @           @",
            "           @",
            "           @",
        ],
        "partly" => &[
            "        @",
            "  @     @     @",
            "   @         @",
            "      @@@@@",
            "     @@@@@@@",
            "    @@@@@@@@+",
            "    @@@@@",
            " @@ @@@@  ######",
            "    @@@@ ########",
            "    &@   ##########",
            "       #############%",
            "      ##############%",
            "   @ ##############%:.",
            "  @  #############%%:.",
            "     :%%%%%%%%%%%%%:.",
            "      :::::::::::::..",
            "       ............",
        ],
        "fog" => &[
            "",
            "   ...............",
            "   ...............",
            "",
            "",
            "       :::::::::::::::",
            "       :::::::::::::::",
            "",
            "",
            " %%%%%%%%%%%%%%%",
            " %%%%%%%%%%%%%%%",
            "",
            "",
            "      ################",
            "      ################",
            "",
            "",
            "  #################",
            "  #################",
        ],
        "rain" => &[
            "         ######",
            "        ########",
            "       #########",
            "     ##############",
            "    ###############%",
            "   ################%.",
            "   ################%.",
            "   ###############%:.",
            "   %%%%%%%%%%%%%%%:..",
            "   .::::::::::::::..",
            "     .............",
            "",
            "",
            "          #    #    #",
            "         #    #    #",
            "        #    #    #",
            "",
            "      :    :    :",
            "     :    :    :",
        ],
        "snow" => &[
            "         ######",
            "        ########",
            "       #########",
            "     ##############",
            "    ###############%",
            "   ################%.",
            "   ################%.",
            "   ###############%:.",
            "   %%%%%%%%%%%%%%%:..",
            "   .::::::::::::::..",
            "     .............",
            "",
            "",
            "",
            "     #   :      :  #",
            "    ###           ###",
            "     #      #      #",
            "           ###",
            "            #",
            "        :       :",
        ],
        "storm" => &[
            "         %%%%%%",
            "        %%%%%%%%",
            "       %%%%%%%%%",
            "     %%%%%%%%%%%%%%",
            "    %%%%%%%%%%%%%%%%",
            "   %%%%%%%%%%%%%%%%%.",
            "   %%%%%%%%%%%%%%%%%.",
            "   %%%%%%%%%%%%%%%%:.",
            "   %%%%%%%%%%%%%%%:..",
            "   .::::::::::::::..",
            "     ......      .",
            "            @@@@",
            "           @@@@",
            "          @@@@",
            "         @@@@@@@",
            "           @@@@",
            "          @@@",
            "         @@",
            "        @",
        ],
        _ => &[
            // cloud
            "             :::",
            "            :::::",
            "           :::::::",
            "         ::::::::::::",
            "        :::::::::::::",
            "            ::::::::..",
            "               ::::..",
            "        ######  .....",
            "       ######## ....",
            "      #########",
            "     ##############",
            "   ################",
            "  ################%:",
            "  ################%:",
            "  ###############%:.",
            "  :%%%%%%%%%%%%%%::.",
            "   ::::::::::::::..",
            "    .............",
        ],
    }
}

#[cfg(test)]
pub const ICONS: [&str; 7] = ["sun", "partly", "cloud", "fog", "rain", "snow", "storm"];
pub const ART_COLS: f64 = 12.0;

fn short(icon: &str) -> &'static str {
    match icon {
        "sun" => "clear",
        "partly" => "part cloud",
        "cloud" => "cloudy",
        "fog" => "fog",
        "rain" => "rain",
        "snow" => "snow",
        "storm" => "storms",
        _ => "",
    }
}

/// WMO weather code -> (words, icon).
pub fn describe(code: f64) -> (&'static str, &'static str) {
    match code {
        0.0 => ("Clear", "sun"),
        1.0 => ("Mostly clear", "partly"),
        2.0 => ("Partly cloudy", "partly"),
        3.0 => ("Cloudy", "cloud"),
        c if c == 45.0 || c == 48.0 => ("Fog", "fog"),
        c if (51.0..=57.0).contains(&c) => ("Drizzle", "rain"),
        c if (61.0..=67.0).contains(&c) || (80.0..=82.0).contains(&c) => ("Rain", "rain"),
        c if (71.0..=77.0).contains(&c) || c == 85.0 || c == 86.0 => ("Snow", "snow"),
        c if c >= 95.0 => ("Storms", "storm"),
        _ => ("", "cloud"),
    }
}

/// 'Portland, Oregon' -> (lat, lon). The text after the comma narrows it down, because
/// 'Portland' alone is a coin toss between two oceans.
fn find_city(ctx: &Context, name: &str) -> Result<(Value, Value), Error> {
    let parts: Vec<&str> = name.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    let Some(first) = parts.first() else { return Err(Error::lookup(format!("city not found: {name}"))) };
    let answer = ctx.get_json(
        "https://geocoding-api.open-meteo.com/v1/search",
        &[("name", first.to_string()), ("count", "20".into())],
    )?;
    let found = answer.get("results").and_then(Value::as_array).cloned().unwrap_or_default();
    if found.is_empty() {
        return Err(Error::lookup(format!("city not found: {name}")));
    }
    let hints: Vec<String> = parts[1..].iter().map(|p| p.to_lowercase()).collect();
    let score = |place: &Value| {
        let fields: Vec<String> = ["admin1", "admin2", "country", "country_code"]
            .iter()
            .map(|k| place.get(*k).map(quirks::str_of).unwrap_or_default().to_lowercase())
            .collect();
        hints.iter().filter(|h| fields.contains(h)).count()
    };
    // ties keep the service's own order
    let mut best = &found[0];
    for place in &found[1..] {
        if score(place) > score(best) {
            best = place;
        }
    }
    if !hints.is_empty() && score(best) == 0 {
        return Err(Error::lookup(format!("no match for {name}; write the state or country in full")));
    }
    let get = |k: &str| best.get(k).cloned().ok_or_else(|| Error::new("KeyError", format!("'{k}'")));
    Ok((get("latitude")?, get("longitude")?))
}

fn fetch(ctx: &mut Context) -> Result<Value, Error> {
    let city = ctx.text_setting("city").trim().to_string();
    let units = ctx.text_setting("units");
    let key = format!("{city}|{units}");
    let attempt = (|| -> Result<Value, Error> {
        if ctx.cache.get("place").and_then(|p| p.get("city")).and_then(Value::as_str) != Some(city.as_str()) {
            let (lat, lon) = find_city(ctx, &city)?;
            ctx.cache.insert("place".into(), json!({"city": city, "lat": lat, "lon": lon}));
        }
        let place = ctx.cache["place"].clone();
        let celsius = units.to_uppercase().starts_with('C');
        let data = ctx.get_json(
            "https://api.open-meteo.com/v1/forecast",
            &[
                ("latitude", quirks::str_of(&place["lat"])),
                ("longitude", quirks::str_of(&place["lon"])),
                ("current", "temperature_2m,weather_code".into()),
                ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max".into()),
                ("temperature_unit", if celsius { "celsius" } else { "fahrenheit" }.into()),
                ("timezone", "auto".into()),
                ("forecast_days", "4".into()),
            ],
        )?;
        ctx.cache.insert("weather".into(), json!({"key": key, "time": crate::now_seconds(), "data": data}));
        Ok(data)
    })();
    match attempt {
        Err(error) if error.kind != "LookupError" => {
            let saved = ctx.cache.get("weather").cloned().unwrap_or(json!({}));
            let age = (crate::now_seconds() - saved.get("time").and_then(Value::as_f64).unwrap_or(0.0)).abs();
            if saved.get("key").and_then(Value::as_str) == Some(key.as_str()) && age < MAX_AGE {
                log::warn!("weather: {error}; using saved weather");
                return Ok(saved["data"].clone());
            }
            Err(error)
        }
        other => other,
    }
}

pub fn sample(today: NaiveDate) -> Value {
    let days: Vec<String> = (0..4).map(|n| (today + Duration::days(n)).format("%Y-%m-%d").to_string()).collect();
    json!({"current": {"temperature_2m": 58, "weather_code": 2},
           "daily": {"time": days, "weather_code": [2, 61, 0, 73],
                     "temperature_2m_max": [63, 55, 60, 41], "temperature_2m_min": [47, 44, 43, 30],
                     "precipitation_probability_max": [15, 80, 5, 60]}})
}

fn whole(value: &Value, what: &str) -> Result<i64, Error> {
    Ok(round(num(value, what)?) as i64)
}

pub fn render(ctx: &mut Context) -> Result<(), Error> {
    let now = ctx.now;
    let g = ctx.grid();
    let no_city = ctx.text_setting("city").trim().is_empty() && !ctx.demo;
    if g.rows < 4 || g.cols < 14 {
        g.put(&mut ctx.canvas, 3.0, 1.2, &head("TOO SMALL", (g.right() as i64 - 3).max(0)), "accent");
        return Ok(());
    }
    let (l, r) = (3.0, g.right());
    if no_city {
        let c = &mut ctx.canvas;
        let lines = wrap("WEATHER NEEDS A CITY. SET IT IN THE DASHBOARD.", (r - l + 1.0) as usize);
        for (i, line) in lines.iter().take((g.rows - 2).max(0) as usize).enumerate() {
            g.put(c, l, 1.25 + i as f64 * 1.2, line, if i == 0 { "accent" } else { "white" });
        }
        return Ok(());
    }
    let data = if ctx.demo { sample(now.date()) } else { fetch(ctx)? };
    let c = &mut ctx.canvas;
    let (current, daily) = (&data["current"], &data["daily"]);
    let (words, icon) = describe(num(&current["weather_code"], "the weather code")?);
    let words = words.to_uppercase();
    let temp = whole(&current["temperature_2m"], "the temperature")?.to_string();
    let hi = whole(&daily["temperature_2m_max"][0], "today's high")?;
    let lo = whole(&daily["temperature_2m_min"][0], "today's low")?;
    let rain = match &daily["precipitation_probability_max"][0] {
        Value::Null => String::new(),
        v => format!("RAIN {}%", whole(v, "the chance of rain")?),
    };
    let mut days = vec![];
    let count = daily["time"].as_array().map_or(0, Vec::len);
    for i in 1..count.min(4) {
        let text = daily["time"][i].as_str().unwrap_or("");
        let day = NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .map_err(|_| Error::value(format!("Invalid isoformat string: '{text}'")))?;
        days.push((
            day.format("%a").to_string().to_uppercase(),
            format!(
                "{}/{}",
                whole(&daily["temperature_2m_max"][i], "a high")?,
                whole(&daily["temperature_2m_min"][i], "a low")?
            ),
            short(describe(num(&daily["weather_code"][i], "a weather code")?).1),
        ));
    }
    let weekday = now.format("%A").to_string().to_uppercase();
    let month = now.format("%B").to_string().to_uppercase();
    let day = now.day();
    let width = r - l; // columns to write in
    let (first, last) = (1.25, g.bottom - 0.3); // where text starts, and where the last line must end
    let height = last - first;
    let short_icon = short(icon).to_uppercase();

    if g.cols < 22 {
        // narrow: everything centered, one thing per line
        let fit = |text: &str| head(text, (g.cols - 4).max(0));
        let mut lines = vec![(format!("{} {} {day}", head(&weekday, 3), head(&month, 3)), "accent")];
        let conditions = wrap_words(&words, (g.cols - 4) as f64, 2).unwrap_or_else(|| vec![short_icon.clone()]);
        lines.extend(conditions.into_iter().map(|line| (line, "white")));
        lines.push((format!("H{hi} L{lo}"), "white"));
        if !rain.is_empty() {
            lines.push((rain.clone(), "white"));
        }
        let big = height >= 6.6 + 1.2 * (lines.len() as f64 - 1.0) && big_width(&temp) as i64 + 4 <= g.cols;
        if !big {
            lines.insert(1, (format!("{temp}°"), "accent"));
        }
        let used = 1.2 * lines.len() as f64 - 0.2 + if big { 6.6 } else { 0.0 };
        let mut row = first + ((height - used) / 2.0).max(0.0);
        for (i, (text, color)) in lines.iter().enumerate() {
            if row + 1.0 > last + 0.01 {
                break;
            }
            g.put_center(c, row, &fit(text), color);
            row += 1.2;
            if big && i == 0 {
                let end = g.big(c, g.center_col(big_width(&temp) as f64 + 1.0), row + 0.2, &temp, "accent");
                degree(c, &g, end, row + 0.2);
                row += 6.6 - 1.2 + 0.2;
            }
        }
        return Ok(());
    }

    let ring = round(g.ch * 0.85) / g.cw; // the degree ring, in columns
    let text_at = l + big_width(&temp) as f64 + ring + 1.2; // where the words next to the temperature start
    if height < 5.0 || r - text_at < 8.0 {
        // short: lines of text, wrapped rather than cut, then the forecast if there's room
        let mut lines: Vec<(String, &str)> = vec![];
        let conditions = format!("{temp}° {words}");
        let conditions = wrap_words(&conditions, width, 9).unwrap_or_else(|| vec![format!("{temp}° {short_icon}")]);
        lines.extend(conditions.into_iter().map(|line| (line, "accent")));
        let mut facts = vec![format!("{} {} {day}", head(&weekday, 3), head(&month, 3)), format!("H{hi} L{lo}")];
        if !rain.is_empty() {
            facts.push(rain.clone());
        }
        lines.extend(pack(&facts, width).into_iter().map(|line| (line, "white")));
        let mut row = first;
        for (text, color) in &lines {
            if row + 1.0 > last + 0.01 {
                break;
            }
            g.put(c, l, row, &head(text, width as i64), color);
            row += 1.2;
        }
        if row + 1.0 <= last + 0.01 {
            let per = (((width + 2.0) / 12.0).floor() as usize).min(days.len()).max(1);
            for (i, (name, temps, _)) in days.iter().take(per).enumerate() {
                g.put(c, l + i as f64 * 12.0, row, name, "accent");
                g.put(c, l + i as f64 * 12.0 + 4.0, row, temps, "white");
            }
        }
        return Ok(());
    }

    // The temperature, with the date and conditions stacked next to it, then the forecast.
    let used = if height >= 8.05 && !days.is_empty() {
        8.05
    } else if height >= 7.0 && !days.is_empty() {
        7.0
    } else {
        5.0
    };
    let top = first + (height - used) / 2.0;
    let room = r - text_at;
    // Five rows next to the big digits: the date, a gap, the conditions and the high and
    // low. Conditions too long for one line take the gap: PARTLY / CLOUDY. The date is pixel
    // lettering in a new style every hour when it fits, on one line (SAT DEC 5), as the day
    // over the date (then the conditions get one line), or just the day (SAT 5). Plain text
    // when even that doesn't fit, because a date you can't read is just modern art.
    let style = (now.ordinal0() * 24 + now.hour()) as usize % PIXEL_STYLES;
    let (wkd, mon) = (head(&weekday, 3), head(&month, 3));
    let stack = |lettering: bool, long: bool, space: f64| -> Option<(Dateline, Vec<String>, Option<String>)> {
        let fits = |text: &str| len(text) as f64 <= space;
        let conditions = wrap_words(&words, space, 2).or_else(|| fits(&short_icon).then(|| vec![short_icon.clone()]))?;
        let facts = if long {
            vec![format!("H{hi} L{lo} {rain}").trim().to_string(), format!("H{hi} L{lo}")]
        } else {
            vec![format!("H{hi} L{lo}")]
        };
        let fact = facts.into_iter().find(|f| fits(f));
        if lettering {
            let options = [vec![format!("{wkd} {mon} {day}")], vec![wkd.clone(), format!("{mon} {day}")], vec![format!("{wkd} {day}")]];
            let lines = options.into_iter().find(|lines| {
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                pixel_cols(&refs) <= space && (lines.len() == 1 || conditions.len() == 1)
            })?;
            let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
            return Some((Dateline::Art(pixel_text(&refs, style)), conditions, fact));
        }
        let weekday = if fits(&weekday) { weekday.clone() } else { wkd.clone() };
        let date = if long { format!("{month} {day}") } else { format!("{mon} {day}") };
        (fits(&weekday) && fits(&date)).then_some((Dateline::Text(weekday, date), conditions, fact))
    };
    let tries = [(true, true, true), (true, true, false), (false, true, true), (false, false, true), (false, true, false), (false, false, false)];
    let mut chosen = None;
    for (lettering, long, with_art) in tries {
        let space = room - if with_art { ART_COLS + 1.0 } else { 0.0 };
        if let Some((date, conditions, Some(fact))) = stack(lettering, long, space) {
            chosen = Some((date, conditions, fact, with_art));
            break;
        }
    }
    let (date, conditions, fact, with_art) = chosen.unwrap_or_else(|| match stack(false, false, room) {
        Some((date, conditions, fact)) => (date, conditions, fact.unwrap_or_default(), false),
        None => (Dateline::Text(wkd.clone(), format!("{mon} {day}")), vec![short_icon.clone()], String::new(), false),
    });
    let end = g.big(c, l, top, &temp, "accent");
    degree(c, &g, end, top);
    let fit = |text: &str| head(text, (room as i64).max(0));
    match &date {
        Dateline::Art(lines) => {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            g.art(c, text_at, top + 0.05, &lines);
        }
        Dateline::Text(weekday, date) => {
            g.put(c, text_at, top, &fit(weekday), "accent");
            g.put(c, text_at, top + 1.0, &fit(date), "white");
        }
    }
    let below = if conditions.len() == 1 { 3.0 } else { 2.0 };
    for (i, line) in conditions.iter().enumerate() {
        g.put(c, text_at, top + below + i as f64, &fit(line), "white");
    }
    g.put(c, text_at, top + 4.0, &fit(&fact), "white");
    if with_art {
        g.art(c, r - ART_COLS, top, art(icon));
    }
    if used >= 7.0 {
        let item = days.iter().map(|(_, temps, _)| 4 + len(temps)).max().unwrap_or(4) as f64; // like "MON 60/43"
        let per = (((width + 1.0) / (item + 1.0)).floor() as usize).min(days.len()).max(1);
        let step = if per > 1 { ((width + 2.0) / per as f64).min((width - item) / (per as f64 - 1.0)) } else { 0.0 };
        g.hline(c, top + 5.55, l, Some(r), "white");
        for (i, (name, temps, short)) in days.iter().take(per).enumerate() {
            let col = l + i as f64 * step;
            g.put(c, col, top + 6.0, name, "accent");
            g.put(c, col + 4.0, top + 6.0, temps, "white");
            if used >= 8.05 {
                let room = if per > 1 { ((step - 1.0) as i64).max(1) } else { width as i64 };
                g.put(c, col, top + 7.05, &head(short, room), "white");
            }
        }
    }
    Ok(())
}

/// `text` in lines of at most `width` columns, no more than `most` of them, without breaking
/// a word in half. None when that can't be done.
fn wrap_words(text: &str, width: f64, most: usize) -> Option<Vec<String>> {
    if text.split_whitespace().any(|word| len(word) as f64 > width) {
        return None;
    }
    let lines = wrap(text, width.max(1.0) as usize);
    (lines.len() <= most).then_some(lines)
}

/// Pieces of text two spaces apart, starting a new line where the next one won't fit.
fn pack(pieces: &[String], width: f64) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for piece in pieces {
        match lines.last_mut() {
            Some(line) if (len(line) + 2 + len(piece)) as f64 <= width => {
                line.push_str("  ");
                line.push_str(piece);
            }
            _ => lines.push(piece.clone()),
        }
    }
    lines
}

/// The date next to the temperature: pixel lettering, or the day and the date as text.
enum Dateline {
    Art(Vec<String>),
    Text(String, String),
}

/// A small ring after big digits. The font's own degree sign looks like a crumb next to
/// numbers five rows tall.
fn degree(c: &mut crate::render::Canvas, g: &TextGrid, col: f64, row: f64) {
    let (x, y) = g.at(col, row);
    let size = round(g.ch * 0.85) as i32;
    let accent = c.color("accent");
    c.ellipse(x, y, x + size, y + size, None, Some(accent), (size / 4).max(3));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::art_legend;

    #[test]
    fn weather_art_fits_its_space() {
        for icon in ICONS {
            let lines = art(icon);
            assert!(lines.len() <= 20, "{icon}");
            assert!(lines.iter().all(|l| l.chars().count() as f64 <= 2.0 * ART_COLS), "{icon}");
            assert!(lines.iter().flat_map(|l| l.chars()).all(|c| c == ' ' || art_legend(c).is_some()), "{icon}");
        }
    }

    #[test]
    fn codes_have_words_and_icons() {
        assert_eq!(describe(0.0), ("Clear", "sun"));
        assert_eq!(describe(63.0), ("Rain", "rain"));
        assert_eq!(describe(99.0), ("Storms", "storm"));
        assert_eq!(describe(7.0), ("", "cloud"));
    }
}
