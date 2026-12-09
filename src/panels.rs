// Copyright (c) 2026 PHRANK INDUSTRIES. Noncommercial use only: see LICENSE.md.
//! The e-paper screens this project can drive: size, colors and how to start them.

use std::sync::LazyLock;

/// What each color name means when drawing in a preview.
pub const PURE: [(&str, [u8; 3]); 7] = [
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("yellow", [255, 255, 0]),
    ("red", [255, 0, 0]),
    ("blue", [0, 0, 255]),
    ("green", [0, 255, 0]),
    ("orange", [255, 128, 0]),
];

/// When a screen lacks a color, draw with this one instead.
fn fallback(name: &str) -> &'static str {
    if name == "orange" { "red" } else { "white" }
}

pub struct Panel {
    pub key: &'static str,
    pub name: &'static str,
    pub size: (i32, i32),
    /// color name -> the value the screen expects
    pub codes: &'static [(&'static str, u8)],
    /// color name -> roughly how that ink really looks
    pub ink: &'static [(&'static str, [u8; 3])],
    /// Black first: dithering relies on it.
    pub order: Vec<&'static str>,
    /// The commands and settings that start this panel: its controller's register values,
    /// as Waveshare publishes them. The hardware needs these exact bytes.
    pub init: &'static [(u8, &'static [u8])],
    /// Whether the screen also needs POWER_ON (0x04) at the end of starting up.
    pub power_on_at_init: bool,
}

impl Panel {
    pub fn code(&self, name: &str) -> u8 {
        let mut name = name;
        loop {
            if let Some((_, code)) = self.codes.iter().find(|(n, _)| *n == name) {
                return *code;
            }
            name = fallback(name);
        }
    }

    /// Halfway between the ideal color and the real ink: good for dithering and previews.
    pub fn mixed(&self, name: &str) -> [u8; 3] {
        let pure = PURE.iter().find(|(n, _)| *n == name).map(|(_, c)| *c).unwrap_or([255; 3]);
        let ink = self.ink.iter().find(|(n, _)| *n == name).map(|(_, c)| *c).unwrap_or(pure);
        [0, 1, 2].map(|i| ((pure[i] as u16 + ink[i] as u16) / 2) as u8)
    }

    /// How the preview draws an ink. Same as `mixed`, except green and red sit most of the
    /// way to the real ink: the real ones are darker than a monitor's, and white text on
    /// them should read like it does on paper, not like a highlighter.
    pub fn shown(&self, name: &str) -> [u8; 3] {
        if !matches!(name, "green" | "red") {
            return self.mixed(name);
        }
        let pure = PURE.iter().find(|(n, _)| *n == name).map(|(_, c)| *c).unwrap_or([255; 3]);
        let ink = self.ink.iter().find(|(n, _)| *n == name).map(|(_, c)| *c).unwrap_or(pure);
        [0, 1, 2].map(|i| ((3 * pure[i] as u16 + 7 * ink[i] as u16 + 5) / 10) as u8)
    }

    pub fn color_names(&self) -> Vec<&'static str> {
        self.codes.iter().map(|(n, _)| *n).collect()
    }

    /// Send a finished picture (pixel values = color codes) to the screen.
    pub fn show(&self, pixels: &[u8]) -> Result<(), crate::Error> {
        crate::epd::show(self, &pack(pixels))
    }
}

/// Two 4-bit color codes per byte, as these screens want.
pub fn pack(pixels: &[u8]) -> Vec<u8> {
    pixels.chunks_exact(2).map(|p| (p[0] << 4) | p[1]).collect()
}

const E_CODES: &[(&str, u8)] = &[("black", 0), ("white", 1), ("yellow", 2), ("red", 3), ("blue", 5), ("green", 6)];
const F_CODES: &[(&str, u8)] =
    &[("black", 0), ("white", 1), ("green", 2), ("blue", 3), ("red", 4), ("yellow", 5), ("orange", 6)];

pub static PANELS: LazyLock<Vec<Panel>> = LazyLock::new(|| {
    let order = |codes: &[(&'static str, u8)]| {
        let mut order = vec!["black"];
        order.extend(codes.iter().map(|(n, _)| *n).filter(|n| *n != "black"));
        order
    };
    vec![
        Panel {
            key: "waveshare_7in3e",
            name: "Waveshare 7.3\" (E), 6 colors",
            size: (800, 480),
            codes: E_CODES,
            // Spectra 6 ink colors, as measured by Pimoroni for their Inky Impression. "White" is a
            // light gray and "blue" is navy at midnight: measured, not marketed.
            ink: &[
                ("black", [0, 0, 0]),
                ("white", [161, 164, 165]),
                ("yellow", [208, 190, 71]),
                ("red", [156, 72, 75]),
                ("blue", [61, 59, 94]),
                ("green", [58, 91, 70]),
            ],
            order: order(E_CODES),
            init: &[
                (0xAA, &[0x49, 0x55, 0x20, 0x08, 0x09, 0x18]),
                (0x01, &[0x3F]),
                (0x00, &[0x5F, 0x69]),
                (0x03, &[0x00, 0x54, 0x00, 0x44]),
                (0x05, &[0x40, 0x1F, 0x1F, 0x2C]),
                (0x06, &[0x6F, 0x1F, 0x17, 0x49]),
                (0x08, &[0x6F, 0x1F, 0x1F, 0x22]),
                (0x30, &[0x03]),
                (0x50, &[0x3F]),
                (0x60, &[0x02, 0x00]),
                (0x61, &[0x03, 0x20, 0x01, 0xE0]),
                (0x84, &[0x01]),
                (0xE3, &[0x2F]),
            ],
            power_on_at_init: true,
        },
        Panel {
            key: "waveshare_7in3f",
            name: "Waveshare 7.3\" (F), 7 colors",
            size: (800, 480),
            codes: F_CODES,
            ink: &[
                ("black", [57, 48, 57]),
                ("white", [255, 255, 255]),
                ("green", [58, 91, 70]),
                ("blue", [61, 59, 94]),
                ("red", [156, 72, 75]),
                ("yellow", [208, 190, 71]),
                ("orange", [177, 106, 73]),
            ],
            order: order(F_CODES),
            init: &[
                (0xAA, &[0x49, 0x55, 0x20, 0x08, 0x09, 0x18]),
                (0x01, &[0x3F, 0x00, 0x32, 0x2A, 0x0E, 0x2A]),
                (0x00, &[0x5F, 0x69]),
                (0x03, &[0x00, 0x54, 0x00, 0x44]),
                (0x05, &[0x40, 0x1F, 0x1F, 0x2C]),
                (0x06, &[0x6F, 0x1F, 0x1F, 0x22]),
                (0x08, &[0x6F, 0x1F, 0x1F, 0x22]),
                (0x13, &[0x00, 0x04]),
                (0x30, &[0x3C]),
                (0x41, &[0x00]),
                (0x50, &[0x3F]),
                (0x60, &[0x02, 0x00]),
                (0x61, &[0x03, 0x20, 0x01, 0xE0]),
                (0x82, &[0x1E]),
                (0x84, &[0x00]),
                (0x86, &[0x00]),
                (0xE3, &[0x2F]),
                (0xE0, &[0x00]),
                (0xE6, &[0x00]),
            ],
            power_on_at_init: false,
        },
    ]
});

pub const DEFAULT_PANEL: &str = "waveshare_7in3e";

pub fn find(key: &str) -> Option<&'static Panel> {
    PANELS.iter().find(|p| p.key == key)
}

pub fn get_panel(key: &str) -> &'static Panel {
    find(key).unwrap_or_else(|| find(DEFAULT_PANEL).expect("the default panel"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_puts_two_pixels_in_each_byte() {
        assert_eq!(pack(&[1, 2, 3, 6]), vec![0x12, 0x36]);
    }

    #[test]
    fn orange_falls_back_to_red_on_six_color_screens() {
        let (six, seven) = (get_panel("waveshare_7in3e"), get_panel("waveshare_7in3f"));
        assert_eq!(six.code("orange"), six.code("red"));
        assert_eq!(seven.code("orange"), 6);
        assert_eq!(six.code("nonsense"), six.code("white"));
        assert_eq!(six.order[0], "black");
        assert_eq!(six.mixed("white"), [208, 209, 210]);
    }
}
