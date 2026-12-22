//! The `pledit.txt` configuration file of a classic skin: the eight
//! text styles shown in the playlist editor and the optional window flag.
//!
//! Parsing is tolerant: unknown keys are ignored, malformed lines are
//! skipped, and font indices clamp to `0..=3`.

/// Playlist editor configuration from `pledit.txt`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pedit {
    /// The eight text style strings, indexed `0..=7`.
    pub text: [Option<String>; 8],
    /// Font index per style, `0..=3`.
    pub fonts: [u8; 8],
    /// Whether the playlist window is visible by default.
    pub window: Option<bool>,
}

impl Pedit {
    /// Parse the contents of a `pledit.txt` file.
    pub fn parse(text: &str) -> Self {
        let mut pedit = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            if let Some(stem) = key.strip_suffix("font") {
                if let Some(index) = parse_index(stem.strip_prefix("text"))
                    && let Ok(font) = value.parse::<u8>()
                {
                    pedit.fonts[index] = font.min(3);
                }
            } else if let Some(index) = parse_index(key.strip_prefix("text")) {
                pedit.text[index] = Some(value.to_string());
            } else if key == "window" {
                pedit.window = match value {
                    "1" => Some(true),
                    "0" => Some(false),
                    _ => None,
                };
            }
            // Unknown keys are ignored.
        }
        pedit
    }

    /// Text for style `index` (0-based), or `None` when unset or out of range.
    pub fn text(&self, index: usize) -> Option<&str> {
        self.text.get(index)?.as_deref()
    }
}

/// Parse an index digit string, accepting only `0..=7`.
fn parse_index(digits: Option<&str>) -> Option<usize> {
    let digits = digits?;
    if digits.is_empty() {
        return None;
    }
    let index = digits.parse::<usize>().ok()?;
    (index < 8).then_some(index)
}
