//! Fuzzes the media decoder.
//!
//! `open_bytes` detects the container from the content and the decoder then
//! reads frames out of it; a malformed buffer must produce an error, never a
//! panic.

#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;

const FRAMES: usize = 4;
const SAMPLES: usize = 4_096;

fuzz_target!(|data: &[u8]| {
    let Ok(mut decoder) = wa_codec::open_bytes(data) else {
        return;
    };
    let mut buffer = vec![0.0_f32; SAMPLES];
    for _ in 0..FRAMES {
        if decoder.read(&mut buffer).is_err() {
            return;
        }
    }
});
