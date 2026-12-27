//! Fuzzes the sprite (BMP) decoder inside a skin archive.
//!
//! Every entry of an archive is offered to `Bitmap::decode_bmp`, so the target
//! covers both the archive reader and the bitmap parser.

#![no_main]
#![forbid(unsafe_code)]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(archive) = wa_skin::Archive::open(data) else {
        return;
    };
    for name in archive.names() {
        let Some(entry) = archive.get(name) else {
            continue;
        };
        let _ = wa_skin::Bitmap::decode_bmp(entry);
    }
});
