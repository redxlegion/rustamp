//! Conversions between frame counts and durations, plus display helpers.

use std::time::Duration;

/// Converts a frame count to a duration for the given sample rate.
///
/// The result is rounded up to the next nanosecond. Rounding up (rather than down) keeps
/// `duration_to_frames(frames_to_duration(n, rate), rate) == n` for every whole frame
/// count at every supported rate, because the inverse conversion truncates; this matters
/// when a position read from the clock is fed back into a seek. The overshoot is below
/// one nanosecond and never audible.
///
/// A zero sample rate yields [`Duration::ZERO`] rather than dividing by zero.
pub fn frames_to_duration(frames: u64, sample_rate: u32) -> Duration {
    if sample_rate == 0 {
        return Duration::ZERO;
    }
    let rate = u128::from(sample_rate);
    let nanos = (u128::from(frames) * 1_000_000_000).div_ceil(rate);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

/// Converts a duration to a whole number of frames for the given sample rate.
///
/// The result is truncated toward zero, which is the correct behaviour for seeking:
/// it never overshoots the requested position.
pub fn duration_to_frames(duration: Duration, sample_rate: u32) -> u64 {
    if sample_rate == 0 {
        return 0;
    }
    let frames = duration.as_nanos() * u128::from(sample_rate) / 1_000_000_000;
    u64::try_from(frames).unwrap_or(u64::MAX)
}

/// Formats a duration as `m:ss`, or `h:mm:ss` once it reaches one hour.
pub fn format_mmss(duration: Duration) -> String {
    let total_seconds = duration.as_secs();
    let seconds = total_seconds % 60;
    let minutes = (total_seconds / 60) % 60;
    let hours = total_seconds / 3600;
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{duration_to_frames, format_mmss, frames_to_duration};
    use std::time::Duration;

    #[test]
    fn frames_convert_to_duration() {
        assert_eq!(frames_to_duration(44_100, 44_100), Duration::from_secs(1));
        assert_eq!(frames_to_duration(0, 44_100), Duration::ZERO);
        // 1e9 / 48_000 = 20_833.33 ns; rounding up keeps the frame recoverable.
        assert_eq!(frames_to_duration(1, 48_000), Duration::from_nanos(20_834));
    }

    #[test]
    fn duration_converts_to_frames_truncating() {
        assert_eq!(duration_to_frames(Duration::from_secs(1), 44_100), 44_100);
        assert_eq!(duration_to_frames(Duration::ZERO, 44_100), 0);
        // 1.5 frames at 48 kHz truncates to 1.
        assert_eq!(duration_to_frames(Duration::from_nanos(31_250), 48_000), 1);
    }

    #[test]
    fn conversions_round_trip_for_whole_frames() {
        for sample_rate in [8_000_u32, 22_050, 44_100, 48_000, 96_000, 192_000, 384_000] {
            for frames in [0_u64, 1, 2, 441, 44_100, 1_000_000, 123_456_789] {
                let duration = frames_to_duration(frames, sample_rate);
                assert_eq!(
                    duration_to_frames(duration, sample_rate),
                    frames,
                    "{frames} frames at {sample_rate} Hz"
                );
            }
        }
    }

    #[test]
    fn zero_sample_rate_is_safe() {
        assert_eq!(frames_to_duration(1_000, 0), Duration::ZERO);
        assert_eq!(duration_to_frames(Duration::from_secs(5), 0), 0);
    }

    #[test]
    fn huge_frame_counts_saturate_instead_of_overflowing() {
        let duration = frames_to_duration(u64::MAX, 8_000);
        assert_eq!(duration, Duration::from_nanos(u64::MAX));
        assert_eq!(duration_to_frames(Duration::MAX, 384_000), u64::MAX);
    }

    #[test]
    fn mmss_formats_minutes_and_hours() {
        assert_eq!(format_mmss(Duration::ZERO), "0:00");
        assert_eq!(format_mmss(Duration::from_secs(5)), "0:05");
        assert_eq!(format_mmss(Duration::from_secs(65)), "1:05");
        assert_eq!(format_mmss(Duration::from_secs(3599)), "59:59");
        assert_eq!(format_mmss(Duration::from_secs(3661)), "1:01:01");
    }
}
