//! Fuzzes the metadata reader.
//!
//! `read_bytes` parses tags out of an untrusted media buffer; a malformed
//! buffer must produce an error, never a panic.

#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = wa_metadata::read_bytes(data);
});
