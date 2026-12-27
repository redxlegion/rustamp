//! Fuzzes the playlist parsers.
//!
//! The format is chosen from the first byte so the fuzzer reaches every
//! parser; the remaining bytes are the playlist text.

#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;
use wa_playlist::Format;

const FORMATS: [Format; 6] = [
    Format::M3u,
    Format::Pls,
    Format::Xspf,
    Format::B4s,
    Format::Wpl,
    Format::Asx,
];

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else {
        return;
    };
    let format = FORMATS[usize::from(*first) % FORMATS.len()];
    let _ = wa_playlist::parse_bytes(rest, format);
});
