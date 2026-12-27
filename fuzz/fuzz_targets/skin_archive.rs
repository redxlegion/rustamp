//! Fuzzes the skin archive reader.
//!
//! `Archive::open` is the boundary that reads an untrusted ZIP; it caps the
//! entry count and the entry sizes and drops entries whose names escape the
//! archive. A malformed archive must produce an error, never a panic.

#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = wa_skin::Archive::open(data);
});
