//! Volume and pan controls, including conversions to and from Winamp's scales.

/// Linear playback volume in the range `0.0..=1.0`.
///
/// Values outside the range are clamped, and NaN becomes silence: a corrupt
/// configuration must never produce unbounded gain.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Volume(f32);

impl Volume {
    /// Silence.
    pub const SILENT: Self = Self(0.0);
    /// Unity gain.
    pub const UNITY: Self = Self(1.0);

    /// Creates a volume, clamping to `0.0..=1.0` and mapping NaN to silence.
    pub fn new(value: f32) -> Self {
        if value.is_nan() {
            Self::SILENT
        } else {
            Self(value.clamp(0.0, 1.0))
        }
    }

    /// Returns the linear gain.
    pub const fn get(self) -> f32 {
        self.0
    }

    /// Converts a Winamp volume (`0..=255`) to a linear gain.
    pub fn from_winamp(raw: u8) -> Self {
        Self::new(f32::from(raw) / 255.0)
    }

    /// Converts to Winamp's `0..=255` scale, rounding to the nearest step.
    pub fn to_winamp(self) -> u8 {
        // Bounded by construction: 0.0..=1.0 maps to 0..=255.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            (self.0 * 255.0).round() as u8
        }
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self::UNITY
    }
}

/// Stereo balance in the range `-1.0` (full left) ..= `1.0` (full right).
///
/// Values outside the range are clamped, and NaN becomes centre.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Pan(f32);

impl Pan {
    /// Balanced output.
    pub const CENTER: Self = Self(0.0);

    /// Creates a pan position, clamping to `-1.0..=1.0` and mapping NaN to centre.
    pub fn new(value: f32) -> Self {
        if value.is_nan() {
            Self::CENTER
        } else {
            Self(value.clamp(-1.0, 1.0))
        }
    }

    /// Returns the balance.
    pub const fn get(self) -> f32 {
        self.0
    }

    /// Converts a Winamp pan value to a balance.
    ///
    /// The output plugin contract (`OUT.H`) documents `-128..=128` while the input
    /// plugin contract (`IN2.H`) documents `-127..=127`; values from either range are
    /// accepted and clamped.
    pub fn from_winamp(raw: i16) -> Self {
        Self::new(f32::from(raw.clamp(-128, 128)) / 128.0)
    }

    /// Converts to Winamp's `-128..=128` scale, rounding to the nearest step.
    pub fn to_winamp(self) -> i16 {
        // Bounded by construction: -1.0..=1.0 maps to -128..=128.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            (self.0 * 128.0).round() as i16
        }
    }
}

impl Default for Pan {
    fn default() -> Self {
        Self::CENTER
    }
}

#[cfg(test)]
mod tests {
    use super::{Pan, Volume};

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn volume_clamps_and_rejects_nan() {
        assert_close(Volume::new(0.5).get(), 0.5);
        assert_close(Volume::new(-1.0).get(), 0.0);
        assert_close(Volume::new(2.0).get(), 1.0);
        assert_close(Volume::new(f32::NAN).get(), 0.0);
        assert_eq!(Volume::default(), Volume::UNITY);
    }

    #[test]
    fn volume_maps_winamp_scale() {
        assert_eq!(Volume::from_winamp(0), Volume::SILENT);
        assert_eq!(Volume::from_winamp(255), Volume::UNITY);
        assert_close(Volume::from_winamp(128).get(), 128.0 / 255.0);
    }

    #[test]
    fn volume_round_trips_through_winamp_scale() {
        for raw in 0..=255_u8 {
            assert_eq!(Volume::from_winamp(raw).to_winamp(), raw);
        }
    }

    #[test]
    fn pan_clamps_and_rejects_nan() {
        assert_close(Pan::new(0.25).get(), 0.25);
        assert_close(Pan::new(-2.0).get(), -1.0);
        assert_close(Pan::new(2.0).get(), 1.0);
        assert_close(Pan::new(f32::NAN).get(), 0.0);
        assert_eq!(Pan::default(), Pan::CENTER);
    }

    #[test]
    fn pan_maps_winamp_scale_including_out_of_contract_values() {
        assert_eq!(Pan::from_winamp(0), Pan::CENTER);
        assert_eq!(Pan::from_winamp(-128).get(), -1.0);
        assert_eq!(Pan::from_winamp(128).get(), 1.0);
        // IN2.H documents -127..=127; -127 must not saturate to full left.
        assert_close(Pan::from_winamp(-127).get(), -127.0 / 128.0);
        assert_eq!(Pan::from_winamp(1000).get(), 1.0);
        assert_eq!(Pan::from_winamp(-1000).get(), -1.0);
    }

    #[test]
    fn pan_round_trips_through_winamp_scale() {
        for raw in -128..=128_i16 {
            assert_eq!(Pan::from_winamp(raw).to_winamp(), raw);
        }
    }
}
