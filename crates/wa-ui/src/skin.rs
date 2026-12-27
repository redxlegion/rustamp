//! The built-in skin.
//!
//! Milestone 5 replaces this with classic `.wsz` skins; until then the interface renders
//! with a built-in palette and metrics that follow the classic window geometry.

use crate::canvas::Color;
use crate::error::UiError;

/// Colours and metrics every window renders with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skin {
    /// Window background.
    pub background: Color,
    /// Inset panels such as the time display and the visualiser.
    pub panel: Color,
    /// Title bar fill.
    pub title_bar: Color,
    /// Title bar text.
    pub title_text: Color,
    /// Primary text.
    pub text: Color,
    /// Secondary text.
    pub dim_text: Color,
    /// Text inside inset panels.
    pub panel_text: Color,
    /// Button fill.
    pub button: Color,
    /// Button fill while its function is active.
    pub button_active: Color,
    /// Button label.
    pub button_text: Color,
    /// Slider track.
    pub slider_track: Color,
    /// Slider knob.
    pub slider_knob: Color,
    /// Toggle fill when off.
    pub toggle_off: Color,
    /// Toggle fill when on.
    pub toggle_on: Color,
    /// Visualisation bar colour.
    pub visualizer_bar: Color,
    /// The colour of the focus ring around the focused widget.
    pub focus: Color,
    /// Height of the title bar in logical pixels.
    pub title_bar_height: i32,
}

/// The built-in skin.
pub const BUILTIN: Skin = Skin {
    background: Color::rgb(0x1b, 0x1b, 0x24),
    panel: Color::rgb(0x0a, 0x0a, 0x10),
    title_bar: Color::rgb(0x2a, 0x2a, 0x3c),
    title_text: Color::rgb(0xd8, 0xd8, 0xe8),
    text: Color::rgb(0xe8, 0xe8, 0xf0),
    dim_text: Color::rgb(0x88, 0x88, 0x9c),
    panel_text: Color::rgb(0x58, 0xe0, 0x58),
    button: Color::rgb(0x34, 0x34, 0x48),
    button_active: Color::rgb(0x4a, 0x7a, 0xd8),
    button_text: Color::rgb(0xe8, 0xe8, 0xf0),
    slider_track: Color::rgb(0x10, 0x10, 0x18),
    slider_knob: Color::rgb(0xc8, 0xc8, 0xd8),
    toggle_off: Color::rgb(0x34, 0x34, 0x48),
    toggle_on: Color::rgb(0x3a, 0xa0, 0x50),
    visualizer_bar: Color::rgb(0x58, 0xc8, 0xe8),
    focus: Color::rgb(0xff, 0xd0, 0x50),
    title_bar_height: 14,
};

impl Skin {
    /// Returns the built-in skin.
    #[must_use]
    pub const fn builtin() -> &'static Skin {
        &BUILTIN
    }

    /// Checks that the skin can be rendered.
    ///
    /// # Errors
    ///
    /// Returns an error when a metric is out of range or a colour is not opaque.
    pub fn validate(&self) -> Result<(), UiError> {
        if self.title_bar_height <= 0 || self.title_bar_height > 32 {
            return Err(UiError::Skin(format!(
                "title bar height {} is outside 1..=32",
                self.title_bar_height
            )));
        }

        let colours = [
            ("background", self.background),
            ("panel", self.panel),
            ("title_bar", self.title_bar),
            ("title_text", self.title_text),
            ("text", self.text),
            ("dim_text", self.dim_text),
            ("panel_text", self.panel_text),
            ("button", self.button),
            ("button_active", self.button_active),
            ("button_text", self.button_text),
            ("slider_track", self.slider_track),
            ("slider_knob", self.slider_knob),
            ("toggle_off", self.toggle_off),
            ("toggle_on", self.toggle_on),
            ("visualizer_bar", self.visualizer_bar),
            ("focus", self.focus),
        ];

        for (name, colour) in colours {
            if colour.a != 255 {
                return Err(UiError::Skin(format!("{name} must be opaque")));
            }
        }

        Ok(())
    }
}
