//! Fuzzes the modern-skin assembler.
//!
//! `assemble_modern` turns a skin archive into the sprite set the modern
//! skin layout needs, so it reads the archive entries and decodes the bitmaps
//! in them.

#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(archive) = wa_skin::Archive::open(data) else {
        return;
    };
    let _ = wa_skin::assemble_modern(&archive);
});
