//! `resolve_gain`: tag gain, album mode, loudness-scan gain, and the
//! peak cap.

use wa_dsp::Loudness;
use wa_player::{ReplayGainSettings, resolve_gain};

fn settings(album: bool) -> ReplayGainSettings {
    ReplayGainSettings {
        enabled: true,
        album,
        preamp_db: 0.0,
    }
}

#[test]
fn track_gain_below_the_peak_cap_passes_through() {
    // Peak 0.5 caps at -20*log10(0.5) = 6.02 dB; -6 dB is below it.
    assert_eq!(
        resolve_gain(Some(-6.0), None, Some(0.5), None, None, &settings(false)),
        -6.0
    );
}

#[test]
fn track_gain_is_capped_by_the_peak() {
    // Peak 0.9 caps at -20*log10(0.9) = 0.915 dB.
    let gain = resolve_gain(Some(3.0), None, Some(0.9), None, None, &settings(false));
    assert!((gain - (-20.0 * 0.9f32.log10())).abs() < 1e-5, "got {gain}");
}

#[test]
fn album_mode_uses_the_album_value() {
    let gain = resolve_gain(
        Some(-1.0),
        Some(-4.0),
        Some(0.5),
        Some(0.5),
        None,
        &settings(true),
    );
    assert_eq!(gain, -4.0);
}

#[test]
fn album_mode_falls_back_to_the_track_value() {
    let gain = resolve_gain(Some(-2.0), None, Some(0.5), None, None, &settings(true));
    assert_eq!(gain, -2.0);
}

#[test]
fn no_tags_and_no_loudness_is_unity() {
    assert_eq!(
        resolve_gain(None, None, None, None, None, &settings(false)),
        0.0
    );
}

#[test]
fn loudness_scan_derives_gain_and_caps_by_true_peak() {
    let loudness = Loudness {
        integrated_lufs: -30.0,
        true_peak: 0.5,
    };
    // -23 - (-30) = 7 dB, capped at -20*log10(0.5) = 6.02 dB.
    let gain = resolve_gain(None, None, None, None, Some(&loudness), &settings(false));
    assert!((gain - (-20.0 * 0.5f32.log10())).abs() < 1e-5, "got {gain}");
}

#[test]
fn tag_gain_wins_over_the_scan() {
    let loudness = Loudness {
        integrated_lufs: -30.0,
        true_peak: 0.5,
    };
    assert_eq!(
        resolve_gain(
            Some(-6.0),
            None,
            Some(0.5),
            None,
            Some(&loudness),
            &settings(false)
        ),
        -6.0
    );
}
