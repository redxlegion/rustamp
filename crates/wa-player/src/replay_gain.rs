//! Per-track replay-gain resolution.
//!
//! [`resolve_gain`] turns the gain and peak values from a track's
//! tags (or from a loudness scan) into the gain in decibels to apply
//! through the `GainStage`.

use wa_dsp::Loudness;

use crate::ReplayGainSettings;

/// Resolves the replay gain for a track.
///
/// Tag gain wins: the track value, or the album value when
/// `settings.album` is set (falling back to the track value when the
/// album value is absent). With no tag gain, a loudness scan derives
/// the gain as `−23 − integrated_lufs`. The result is capped so the
/// peak never exceeds full scale: `gain = min(gain, −20 * log10(peak))`.
/// No tags and no loudness yields `0.0` (unity gain); the preamp
/// applies separately through the `GainStage`.
pub fn resolve_gain(
    track_gain_db: Option<f32>,
    album_gain_db: Option<f32>,
    track_peak: Option<f32>,
    album_peak: Option<f32>,
    loudness: Option<&Loudness>,
    settings: &ReplayGainSettings,
) -> f32 {
    let (gain, peak) = if settings.album
        && let Some(gain) = album_gain_db
    {
        (gain, album_peak)
    } else if let Some(gain) = track_gain_db {
        (gain, track_peak)
    } else if let Some(loudness) = loudness {
        (-23.0 - loudness.integrated_lufs, Some(loudness.true_peak))
    } else {
        return 0.0;
    };
    if !gain.is_finite() {
        return 0.0;
    }
    match peak {
        Some(peak) if peak > 0.0 && peak.is_finite() => gain.min(-20.0 * peak.log10()),
        _ => gain,
    }
}
