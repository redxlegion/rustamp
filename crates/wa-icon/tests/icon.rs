//! End-to-end tests for the `wa-icon` binary: the iconset and `rustamp.ico`
//! it writes into the output directory.

use std::io::Cursor;

fn run_wa_icon(dir: &std::path::Path) -> std::process::ExitStatus {
    std::process::Command::new(env!("CARGO_BIN_EXE_wa-icon"))
        .arg(dir)
        .status()
        .expect("run wa-icon")
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    let reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .expect("decode png info");
    (reader.info().width, reader.info().height)
}

#[test]
fn the_icon_set_has_every_size_macos_expects() {
    let dir = tempfile::tempdir().expect("temp dir");
    let status = run_wa_icon(dir.path());
    assert!(status.success());

    let expected = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ];
    for (name, size) in expected {
        let bytes = std::fs::read(dir.path().join("icon.iconset").join(name))
            .unwrap_or_else(|err| panic!("{name} is missing or unreadable: {err}"));
        assert_eq!(
            png_dimensions(&bytes),
            (size, size),
            "{name} decodes to the wrong dimensions"
        );
    }
    assert!(dir.path().join("rustamp.ico").exists());
}

#[test]
fn the_largest_png_has_the_expected_size() {
    let dir = tempfile::tempdir().expect("temp dir");
    let _ = run_wa_icon(dir.path());
    let bytes = std::fs::read(dir.path().join("icon.iconset/icon_512x512@2x.png")).expect("read");
    let image = png::Decoder::new(std::io::Cursor::new(bytes));
    let reader = image.read_info().expect("png info");
    assert_eq!((reader.info().width, reader.info().height), (1024, 1024));
}

#[test]
fn the_output_directory_is_created_if_it_does_not_exist() {
    let dir = tempfile::tempdir().expect("temp dir");
    let nested = dir.path().join("nested").join("deeper");
    let status = run_wa_icon(&nested);
    assert!(status.success());
    assert!(nested.join("icon.iconset/icon_16x16.png").exists());
    assert!(nested.join("rustamp.ico").exists());
}

#[test]
fn the_ico_parses_and_its_blobs_decode() {
    let dir = tempfile::tempdir().expect("temp dir");
    let status = run_wa_icon(dir.path());
    assert!(status.success());

    let bytes = std::fs::read(dir.path().join("rustamp.ico")).expect("read rustamp.ico");
    assert!(
        bytes.len() >= 6 + 16,
        "ico is too short for a header and entry"
    );

    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let ty = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = u16::from_le_bytes([bytes[4], bytes[5]]);
    assert_eq!(reserved, 0, "ico reserved field must be zero");
    assert_eq!(ty, 1, "ico type must be 1 (icon)");
    assert!(count >= 1, "ico must have at least one entry");

    let mut expected_offset = 6 + 16 * usize::from(count);
    let mut last_end = expected_offset;
    for index in 0..usize::from(count) {
        let entry = &bytes[6 + 16 * index..6 + 16 * (index + 1)];
        let width_byte = entry[0];
        let height_byte = entry[1];
        assert_eq!(width_byte, height_byte, "width and height bytes must agree");
        assert_eq!(entry[2], 0, "color count must be zero for PNG entries");
        assert_eq!(entry[3], 0, "entry reserved byte must be zero");
        let planes = u16::from_le_bytes([entry[4], entry[5]]);
        let bit_count = u16::from_le_bytes([entry[6], entry[7]]);
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let image_offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        assert_eq!(planes, 1, "planes must be 1");
        assert_eq!(bit_count, 32, "bit count must be 32 for RGBA PNGs");
        // A dimension byte of 0 encodes 256.
        let size = if width_byte == 0 {
            256
        } else {
            u32::from(width_byte)
        };
        assert!(
            matches!(size, 16 | 32 | 48 | 64 | 128 | 256),
            "unexpected ico entry size {size}"
        );
        assert_eq!(
            usize::try_from(image_offset).expect("ico offset fits in usize"),
            expected_offset,
            "entry {index} does not start where the previous blob ended"
        );
        let start = usize::try_from(image_offset).expect("ico offset fits in usize");
        let end = start + usize::try_from(bytes_in_res).expect("blob length fits in usize");
        assert!(end <= bytes.len(), "entry {index} blob overruns the file");
        assert_eq!(
            &bytes[start..start + 8],
            b"\x89PNG\r\n\x1a\n",
            "entry {index} blob is not a PNG"
        );
        assert_eq!(
            png_dimensions(&bytes[start..end]),
            (size, size),
            "entry {index} PNG decodes to the wrong dimensions"
        );
        expected_offset = end;
        last_end = end;
    }
    assert_eq!(
        last_end,
        bytes.len(),
        "trailing bytes after the last ico blob"
    );
}
