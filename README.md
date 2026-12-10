<p align="center">
  <h1 align="center">gneh3</h1>
  <p align="center"><strong>A color e-paper dashboard for the Raspberry Pi. Terminal looks, no subscriptions, written in Rust.</strong></p>
  <p align="center">
    <code>[ WEATHER ]</code> · <code>[ MARKETS ]</code> · <code>[ PHOTOS ]</code> · <code>[ WHATEVER YOU WRITE ]</code>
  </p>
</p>

---

#### Every smart display wants an account. This one wants a USB cable.

![The default screen: weather and markets on the left, a photo filling the right third](docs/screenshot.png)

<sub>The default screen, with sample data. Real e-paper looks softer than your monitor.</sub>

I wanted the weather, a few prices and some photos on the wall, without a screen glowing at
2am or an app asking me to sign in. So I put a Pi Zero 2 W behind a 7.3" color e-paper
panel, put it in a wooden frame, and made it draw like a 1983 terminal.

You lay out screens in a web dashboard on your network, pick what each part shows, and the
Pi redraws the panel every hour: block digits, `[ BRACKET ]` labels, shaded pixel-art
weather. It only goes online for the weather, the markets, and GitHub when you press
Update. Your settings and photos stay on the Pi.

Built with Claude. I set the direction, tested it on the real panel and sent back whatever
was wrong; Claude wrote most of the code.

## Written in Rust

Does a picture frame that changes once an hour need to be written in Rust? No. I wanted
this section in the README.

What it gets you: one static binary with the renderer, web server, SPI driver, font
rasterizer, dithering and plugin engine inside. There's nothing else to install on the Pi.

## Why E-Paper

Smart displays glow all night, want an account, and stop working when the company behind
them moves on. E-paper doesn't glow and keeps its picture with the power off. It flickers
for about 30 seconds while it redraws, then holds still until the next hour. The type is
big enough to read from across the room.

```
Refreshes:                   hourly, 6am to 10pm
Panel power between updates: 0 W
Accounts:                    0
Subscriptions:               0
Runtime dependencies:        0 (one static binary)
```

## The Name

*ǵneh₃-* is Proto-Indo-European for "to know". It was spoken about six thousand years ago,
never written down, and reconstructed by linguists from the languages that came after it.
It became *know*, *gnosis*, *prognosis* (knowing beforehand) and the Greek *gnomon*, the
pin on a sundial that tells you the time.

A frame on the wall that tells you the weather and the time is a small gnomon. The name is
that root, spelled with a plain 3.

## What It Does

- **Screens and layouts.** Split any screen side by side or top to bottom, drag to resize,
  start from templates. Screens take turns, one per update.
- **Readable from across the room.** Small, medium or large text per widget. Every widget
  redraws itself to fit the space you give it. No overflow, no cut-off text.
- **Styles.** Line, double, dashed, ASCII `+--+` or no borders, plus a line color and a
  highlight color per screen. White on black by default.
- **Pixel-art weather.** Sun, clouds, rain, snow, fog, storms, lit from the upper left and
  shaded with dot patterns, since e-paper has no gray. The date is pixel lettering too, in
  a different style every hour: drop shadow, italic, scanlines, fade, dead LCD.
- **Photos.** Drop pictures into a network folder. They get dithered down to the panel's six
  inks, fill their space or sit on a card, and new ones go first.
- **Plugins.** Every part of a screen is a plugin. Yours are one short script each, in a
  sandbox.
- **Easy on the panel.** At least 3 minutes between refreshes, and the panel always goes to
  sleep afterwards.

## What You Need

| Part | Notes |
| --- | --- |
| Raspberry Pi with a 40-pin header | Mine's a Pi Zero 2 W. A Pi 3, 4 or 5 should work too. The original Pi Zero and Pi 1 are too old for the binary (ARMv6). |
| Waveshare 7.3" e-Paper HAT **(E)**, Spectra 6 | 800 × 480, 6 colors. The default. |
| Waveshare 7.3" e-Paper HAT **(F)** | 800 × 480, 7 colors. Pick it in the dashboard. |
| Power | A normal USB supply. A full refresh takes about 30 seconds. |
| A frame | Optional, but a wooden one makes it look like it belongs on the wall. |
| A Linux PC, or Windows with WSL | Only to build the program yourself. Building on the Pi itself isn't worth the wait. |

Leave the HAT's interface switch on **4-line SPI** (0).

Terry Davis said God's resolution is 640 × 480 in 16 colors. This is 800 × 480 in six.

## Other Screens

Only the two Waveshare 7.3" HATs above have been tested. Here's what else should work, and
what each one would need.

**Same panel, different board.** Should work, but hasn't been tried.

| Screen | What it needs |
| --- | --- |
| Waveshare 7.3" (E) or (F) as a bare panel, on Waveshare's e-Paper Driver HAT | Nothing, if the driver board uses the same pins as the HAT. Pick the matching model in the dashboard. |
| Pimoroni Inky Impression 7.3" | It's built around the same 7.3" panels: Spectra 6 on the 2025 version, 7-color on the older one. But it wires reset, busy and data/command to different GPIO pins, so [`src/epd.rs`](src/epd.rs) needs a pin option. Pimoroni also says units made from April 2026 use a newer revision of the panel, which may need different start-up commands. |

**Different panel.** Needs code, but the rest of the app stays the same.

| Screen | Size | What it needs |
| --- | --- | --- |
| Waveshare 7.5" HAT V2 (black and white) | 800 × 480 | A panel entry and a 1-bit driver path. The layouts already fit. |
| Waveshare 7.5" HAT (B) V2 (black, white, red) | 800 × 480 | Same as above, plus a second bit plane for red. |
| Waveshare 4" HAT+ (E), Spectra 6 | 600 × 400 | A panel entry, and a dashboard that knows screens come in other sizes. |
| Waveshare 4.01" HAT (F), 7 colors | 640 × 400 | Same as the 4" (E). |
| Waveshare 5.65" (F), 7 colors | 600 × 448 | Same as the 4" (E). |
| Waveshare 13.3" HAT+ (E), Spectra 6 | 1600 × 1200 | Same as the 4" (E). The driver also has to treat the screen as two halves, each with its own controller. |

The drawing code already reads the screen size from the panel entry, and layouts are
fractions of the screen, so they scale. The dashboard is the catch: its layout editor
assumes 800 × 480. That's most of the work for any screen that's a different size. See
[Add Another Screen](#add-another-screen) for where the code lives.

## Build It (on Your PC)

The Pi gets a ready-made binary. The easy way: download `gneh3-aarch64` and `gneh3-armv7`
from the [latest release](https://github.com/franktownsend/gneh3/releases/latest) into a
`dist` folder next to `install.sh`, and skip to [Install It](#install-it).

To build it yourself instead, on Linux or in WSL (Ubuntu), one time:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh      # Rust
rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf
cargo install cargo-zigbuild                                        # cross-linker glue
# and zig 0.13+ on your PATH: https://ziglang.org/download/ (it's one folder, unzip it)
```

Then, in this folder:

```sh
bash build.sh
```

That makes `dist/gneh3-aarch64` (64-bit Raspberry Pi OS) and `dist/gneh3-armv7` (32-bit).
Both are static, so they don't care which Pi OS release they land on.

## Install It

1. Flash **Raspberry Pi OS Lite** with [Raspberry Pi Imager](https://www.raspberrypi.com/software/).
   64-bit or 32-bit, both work. In its settings: hostname `gneh3`, your Wi-Fi (the Pi Zero
   2 W only sees 2.4 GHz), SSH on.
2. Copy this folder, named `gneh3`, onto the SD card's boot partition (the drive that shows
   up on your computer). It needs `install.sh` and the `dist` folder from the build.
3. Boot the Pi and connect: `ssh <your user>@gneh3.local`. If `.local` names don't work on
   your computer, use the Pi's IP address from your router instead.
4. Run the installer:

   ```sh
   sudo bash /boot/firmware/gneh3/install.sh
   ```

   It picks the right binary for your Pi, installs Samba, turns on SPI, asks for two
   passwords (one for the dashboard, one for the photo folder), and draws the first
   screen.

To update by hand, build again, copy `dist/` and `install.sh` over (`scp` works), and run
the installer again. Your screens, settings, password and photos stay. After the first
install, the dashboard can update itself.

## Update It

Updates are a button: **Software → Check for updates**, at the bottom of the dashboard's
screen settings. If there's a newer release you get its notes and an **Install** button.
The dashboard goes away for a few seconds and comes back as the new version. The screen
keeps its picture the whole time. **Switch back** returns to the previous version.

It's built so only whoever holds the release key can put code on the Pi, and only when you
press Install. A Pi built from this repo as it is trusts my key and takes releases from this
repo. To trust only yourself, make your own key (see the end of this section).

- **Releases are signed offline.** The Pi installs a release only if its manifest is signed
  with the release key, it's newer than what's running, and the download matches the size
  and SHA-256 in that signed manifest. A hacked GitHub account, a hostile Wi-Fi network or
  a stolen dashboard password gets an attacker at most two things: installing the newest
  real release, or switching back one version.
- **The dashboard can only ask.** It runs without root and can't touch the installed
  program. Install leaves a one-word note; a separate root service picks it up, downloads
  and checks everything itself, keeps the old version, swaps, and swaps back if the
  dashboard doesn't come up.
- **Home network only.** The update buttons only answer devices on the Pi's own network
  that use its local name or address. Websites can't press them through your browser, and
  nothing on the internet can press them at all.
- **Nothing automatic.** The Pi only contacts GitHub when you press the button.

Making a release, on your PC (WSL works):

```sh
bash release.sh keygen          # once, ever: makes your signing key
# bump "version" in Cargo.toml, then:
bash release.sh "what changed"  # builds dist/ and signs it
gh release create ...           # it prints the exact command to upload the files
```

The private key goes to `~/.config/gneh3/release-key.pk8`, readable only by you and never
in the repo. **Back it up somewhere offline.** If you lose it, you make a new one, and every
Pi needs one more `install.sh` to learn it. The public half is `src/release-key.pub`, built
into every binary. Building your own fork? Run `keygen` and point `repository` in
`Cargo.toml` at your fork, then build. Your Pis then trust your releases instead of mine.

Over SSH: `sudo gneh3 self-update` (`--check` to just look, `--rollback` to go back).

## Use It

| What | Where |
| --- | --- |
| Dashboard | `http://gneh3.local/` (any user name, your dashboard password) |
| Photo folder | `\\gneh3.local\photos` on Windows, `smb://gneh3.local/photos` on a Mac, or a `photos` folder on the SD card's boot partition |
| Draw now | **Send to e-paper** in the dashboard, or `gneh3 update --force` over SSH |
| Update | **Software → Check for updates** in the dashboard |
| Logs | `journalctl -u gneh3 -u gneh3-web -n 50` |

![The dashboard: the screen preview on the left, the selected widget's settings on the right](docs/dashboard.png)

The dashboard edits the screen directly. Tap any part of the preview to pick what it shows,
its text size and its settings. Drag the lines between parts to resize, or switch to
**Layout** to see the boxes. With nothing selected you get the screen's **Style**: border,
line color, highlight color. Previews use sample data until you flip on **Live data**.
**Save** (or Ctrl+S) makes it the layout from the next update on; **Send to e-paper** draws
it now. On a phone the settings sit under the screen.

Want a different schedule? `sudo systemctl edit --full gneh3.timer` and change the
`OnCalendar=` line (`man systemd.time` has the syntax).

iPhone photos (HEIC) work when `libheif-examples` is installed, which the installer tries
to do. JPG, PNG, WebP and BMP always work.

### Commands

`gneh3` on the Pi runs these as the right user:

```text
gneh3 update [--force]     draw the next screen (--force skips the 3-minute rest)
gneh3 show SCREEN          draw one screen by its id
gneh3 preview out.png      save a picture instead of drawing (--demo for sample data)
gneh3 plugins              list plugins, and any that failed to load
gneh3 password             change the dashboard password
sudo gneh3 self-update     install the newest signed release (--check, --rollback)
gneh3 licenses             the licenses of the font and libraries built in
gneh3 --help               the rest
```

## Built-In Plugins

| Plugin | Shows | Data |
| --- | --- | --- |
| Weather | Now and the next 3 days, with pixel-art icons | [Open-Meteo](https://open-meteo.com/): free, no account, no key |
| Markets | Prices and the change over N hours, as tickers ($XAU, $BTC, $SPX) or names | Yahoo Finance's unofficial chart data. It can lag, and it can stop working without notice |
| Photo | Your photos, one per update, filling the space or whole on a card | Your photo folders |
| Date | Today in big digits | The calendar |
| Note | Whatever you type | You |

## Write a Plugin

Plugins are [Rhai](https://rhai.rs) scripts, a small scripting language with Rust-like
syntax. Drop a `.rhai` file in `/var/lib/gneh3/plugins/` on the Pi (SSH, `scp`, whatever
works) and it shows up in the dashboard on the next page load. The file name is its id.
There's no manifest and no build step.

```rhai
const NAME = "Countdown";
const DESCRIPTION = "Days left until a date.";
const SETTINGS = [
    #{ key: "title", label: "Title", type: "text", value: "Vacation" },
    #{ key: "date", label: "Date (YYYY-MM-DD)", type: "text", value: "2027-07-01" },
];

fn render(ctx) {
    let grid = ctx.frame(ctx.settings.title);             // a [ TITLE ] label on the line above
    let days = day_number(ctx.settings.date) - ctx.now.day_number;
    grid.big(3, 1.5, `${max(days, 0)}`, "accent");        // big block digits, in the highlight color
    grid.put(3, 7.2, "DAYS TO GO", "white");
}
```

A setting's default goes in `value:`, because `default` is a reserved word in Rhai.

What `ctx` gives you:

| | |
| --- | --- |
| `ctx.area` | The area to draw in, in pixels: `x0, y0, x1, y1, w, h` |
| `ctx.settings` | This widget's settings, with defaults filled in |
| `ctx.now` | The local time of this update: `year month day hour minute second weekday` (0 is Monday), `weekday_name`, `month_name` and `day_number` |
| `ctx.text` | The text size picked in the dashboard: `small`, `medium` or `large` |
| `ctx.demo` | `true` in previews with sample data: make something up and stay offline |
| `ctx.cache` | A map kept between updates, e.g. for the last good data. It's a copy, so put it back: `let c = ctx.cache; c.runs = (c.runs ?? 0) + 1; ctx.cache = c;` |
| `ctx.frame(title)`, `ctx.frame(title, right)`, `ctx.frame(title, right, color)` | Puts `[ TITLE ]` (and `[ RIGHT ]`) on the line above the widget; returns a text grid for the inside, in the chosen text size |
| `ctx.footer(text)` | Puts a `[ LABEL ]` in the middle of the line below the widget |
| `ctx.grid()` | The same text grid, without labels |
| `ctx.message(title, lines)` | A frame with a few lines of text in it, for "set me up first" moments |
| `ctx.rect`, `outline`, `line` `(x0, y0, x1, y1, color)` | Pixels, if the grid isn't enough. Both corners count |
| `ctx.circle(x0, y0, x1, y1, color)`, `ctx.ring(x0, y0, x1, y1, width, color)` | Round things, in a box |
| `ctx.dot(x, y, color)`, `ctx.text(x, y, text, size, color)` | One pixel; text at any font size, top left at x, y |
| `ctx.get_json(url)`, `ctx.get_json(url, params)` | Fetch JSON with a timeout, one retry and a size limit |
| `ctx.log(text)` | A message in the system log. `print` works too |

Colors: `black white yellow red blue green orange` (orange becomes red on 6-color screens),
or `accent` for the screen's highlight color and `line` for its line color. Drawing outside
`ctx.area` gets cut off. Also available: `wrap(text, width)` splits text into lines,
`big_width(text)` says how many columns `big` needs, and `day_number("2027-07-01")` turns a
date into days since 1970, since Rhai has no date type.

A text grid puts one character per cell: 10 × 20 pixels for small text, 12 × 24 for medium,
14 × 28 for large. The lines between widgets get drawn for you along the edges of
`ctx.area`. They run through row 0 and row `grid.bottom`, so write between them, from
column 3 to `grid.right`. Labels that would land on a neighbor's get skipped. A grid has
`grid.cols`, `grid.rows`, `put(col, row, text, color)`, `put_right`, `put_center`,
`center_col(width)`, `label`, `hline`, `big` (block digits, 5 rows tall), `art` and
`at(col, row)` for pixel positions. Columns and rows can be fractions. Leave the color off
and you get white.

`grid.art(col, row, lines)` draws pixel art written as text: two pixels per column, four per
row. `#` is white and `%`, `:`, `.` are lighter shades of it, drawn as dot patterns;
`@ & + ,` are the same in the highlight color. `pixel_text("SAT DEC 5", style)` turns text
into pixel lettering for `art` (style 0 to 5: solid, drop shadow, italic, scanlines, fade,
LCD), which is how the weather widget does its date. The weather icons in
[`src/plugins/weather.rs`](src/plugins/weather.rs) are drawn this way, so they make good
examples. The built-ins in [`src/plugins/`](src/plugins/) are Rust, but they use the same
grid calls.

Setting types: `text`, `textarea`, `number` (optional `min`, `max`), `select` (with
`options`), and `bool`.

Tips:

- Check `grid.cols` and `grid.rows` and draw less when space is tight. The built-ins all
  have narrow and compact versions.
- If `render` throws, only that widget shows the error, and the dashboard lists it.
- Keep network calls short. A plugin gets 30 seconds, then it's stopped.
- **Plugins are sandboxed.** A script can draw and fetch JSON, and that's it: no files, no
  programs, no reading your passwords. It can still send its own settings to any URL it
  likes, so only install plugins you've read or trust.

## Try It on a Computer

Any recent stable Rust. Linux, macOS or WSL; Windows itself is untested. Off the Pi,
settings live in a `data` folder in the current directory, which git ignores.

```sh
cargo run --release -- preview preview.png --demo   # draw the default screen with sample data
cargo run --release -- password                     # then:
cargo run --release -- serve                        # dashboard on http://localhost:8080
cargo test                                          # tests
```

Everything works except **Send to e-paper**, which, to be fair, needs e-paper.

## Security

Built for your home network, not the internet.

- The dashboard needs a password, stored as a salted, deliberately slow hash that only the
  service user can read. Guesses are checked one at a time.
- Every change needs a custom header that other websites can't send, so a page open in
  another tab can't change your screen.
- The pages ship a strict Content Security Policy and refuse to be framed.
- The dashboard and the drawing run as your user, not root, inside a locked-down systemd
  sandbox. The one root piece is the updater, and it only installs releases signed with
  your key (see [Update It](#update-it)).
- The update buttons only work from the Pi's own network, by its local name or address.
- Rust rules out most memory bugs. The logic bugs are still mine.
- Traffic is plain HTTP, which is fine inside your home. **Don't port-forward it.** For
  access from outside, use a VPN like Tailscale.

## Add Another Screen

Screens live in [`src/panels.rs`](src/panels.rs): size, the color codes the panel expects,
how the inks really look (used for dithering and previews), and the start-up settings the
panel's maker publishes for its controller. The SPI and GPIO side is in [`src/epd.rs`](src/epd.rs).
Add a `Panel { .. }` entry and rebuild.

## What's Next

- A plugin builder in the dashboard: describe a plugin, Claude writes it, you look over the
  code and a preview before it goes live. Your Anthropic API key stays on the Pi.

## License

**Source-available, not open source.** gneh3 is © 2026 PHRANK INDUSTRIES under the
[PolyForm Noncommercial License 1.0.0](LICENSE.md).

You can build one, run it at home, change it and share your changes, as long as nobody
makes money from it. Selling it, or using it in or for a business, needs written permission
from PHRANK INDUSTRIES. The license text is what counts; this is the short version.

The code here is written from scratch. Used with thanks, under their own licenses:

- [IBM Plex Mono](https://github.com/IBM/plex): SIL Open Font License 1.1, see [`fonts/OFL.txt`](fonts/OFL.txt).
- The Rust crates in [`Cargo.toml`](Cargo.toml), [Rhai](https://rhai.rs) and
  [skrifa](https://github.com/googlefonts/fontations) especially. Their licenses are in
  [`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt), and `gneh3 licenses` shows them on the Pi.

Also with thanks:

- [Waveshare](https://www.waveshare.com/): the panels, and the start-up settings their
  controllers need.
- Spectra 6 ink colors: Pimoroni's measurements for the Inky Impression.
- Weather data: [Open-Meteo](https://open-meteo.com/), CC BY 4.0. Place search: Open-Meteo's
  geocoding, built on [GeoNames](https://www.geonames.org/) data, CC BY.

---

<p align="center"><sub>PHRANK INDUSTRIES · Screens glow. This doesn't.</sub></p>
