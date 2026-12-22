//! The `viscolor.txt` configuration file of a classic skin: the colour
//! ramp used by the spectrum analyser.
//!
//! Parsing is tolerant: a malformed `viscolorN` line stores opaque black
//! instead of failing, and unrelated lines are ignored.

use crate::Pixel;

/// Visualisation colour table from `viscolor.txt`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisColor {
    /// Colours in file order.
    pub colors: Vec<Pixel>,
}

impl VisColor {
    /// Parse the contents of a `viscolor.txt` file.
    pub fn parse(text: &str) -> Self {
        let mut colors = Vec::new();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let Some(digits) = key.strip_prefix("viscolor") else {
                continue;
            };
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let parts: Vec<&str> = value.split(',').collect();
            let parsed = parts
                .first()
                .and_then(|p| p.trim().parse::<u8>().ok())
                .zip(parts.get(1).and_then(|p| p.trim().parse::<u8>().ok()))
                .zip(parts.get(2).and_then(|p| p.trim().parse::<u8>().ok()))
                .map(|((r, g), b)| Pixel { r, g, b, a: 255 });
            colors.push(parsed.unwrap_or(Pixel {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            }));
        }
        Self { colors }
    }
}
