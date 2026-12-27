#![allow(missing_docs)]

use std::fs::File;
use std::io::Cursor;
use std::io::Write;
use std::path::Path;

use wa_skin::{Archive, MAX_ARCHIVE_BYTES, MAX_ENTRY_BYTES, MAX_TOTAL_BYTES, SkinError, load_file};

fn make_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    buffer.into_inner()
}

fn named(entries: Vec<(&str, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    entries
        .into_iter()
        .map(|(name, data)| (name.to_string(), data))
        .collect()
}

#[test]
fn lookup_is_case_insensitive_and_normalizes_paths() {
    let archive = Archive::open(&make_zip(&named(vec![
        ("Main.BMP", vec![1, 2, 3]),
        ("sub\\dir\\text.bmp", vec![4, 5]),
    ])))
    .unwrap();
    assert_eq!(archive.get("main.bmp"), Some(&[1, 2, 3][..]));
    assert_eq!(archive.get("MAIN.BMP"), Some(&[1, 2, 3][..]));
    assert_eq!(archive.get("sub/dir/text.bmp"), Some(&[4, 5][..]));
    assert_eq!(archive.get("sub\\dir\\text.bmp"), Some(&[4, 5][..]));
    assert_eq!(archive.get("missing.bmp"), None);
}

#[test]
fn names_are_sorted() {
    let archive = Archive::open(&make_zip(&named(vec![
        ("b.bmp", vec![1]),
        ("a.bmp", vec![2]),
        ("c.bmp", vec![3]),
    ])))
    .unwrap();
    assert_eq!(archive.names(), ["a.bmp", "b.bmp", "c.bmp"]);
    assert_eq!(archive.len(), 3);
    assert!(!archive.is_empty());
}

#[test]
fn traversal_entries_are_dropped() {
    let archive = Archive::open(&make_zip(&named(vec![
        ("../evil.bmp", vec![1]),
        ("sub/../../evil.bmp", vec![2]),
        ("ok.bmp", vec![3]),
    ])))
    .unwrap();
    assert_eq!(archive.get("../evil.bmp"), None);
    assert_eq!(archive.get("evil.bmp"), None);
    assert_eq!(archive.get("ok.bmp"), Some(&[3][..]));
}

#[test]
fn too_many_entries_is_an_error() {
    let entries: Vec<(String, Vec<u8>)> = (0..257)
        .map(|index| (format!("e{index}.bmp"), vec![0u8]))
        .collect();
    let result = Archive::open(&make_zip(&entries));
    assert!(matches!(
        result,
        Err(SkinError::TooManyEntries { count: 257, .. })
    ));
}

#[test]
fn entry_too_large_is_an_error() {
    let big = vec![0u8; usize::try_from(MAX_ENTRY_BYTES + 1).unwrap()];
    let result = Archive::open(&make_zip(&named(vec![("big.bmp", big)])));
    assert!(matches!(
        result,
        Err(SkinError::EntryTooLarge { size, .. }) if size == MAX_ENTRY_BYTES + 1
    ));
}

#[test]
fn total_too_large_is_an_error() {
    let chunk = vec![0u8; 14 * 1024 * 1024];
    let result = Archive::open(&make_zip(&named(vec![
        ("a.bmp", chunk.clone()),
        ("b.bmp", chunk.clone()),
        ("c.bmp", chunk.clone()),
        ("d.bmp", chunk.clone()),
        ("e.bmp", chunk),
    ])));
    assert!(matches!(
        result,
        Err(SkinError::TotalTooLarge { size, .. }) if size > MAX_TOTAL_BYTES
    ));
}

#[test]
fn non_zip_bytes_are_an_error() {
    assert!(matches!(
        Archive::open(b"not a zip"),
        Err(SkinError::Zip(_))
    ));
}

#[test]
fn a_skin_file_that_is_too_large_is_refused_before_it_is_read() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("huge.wsz");
    // A sparse file: it has the size of a huge skin without taking the disk
    // space.
    let file = File::create(&path).expect("create the skin file");
    file.set_len(MAX_ARCHIVE_BYTES + 1)
        .expect("size the skin file");
    drop(file);

    let error = load_file(Path::new(&path)).expect_err("a huge skin file must be refused");
    assert!(
        matches!(error, SkinError::ArchiveTooLarge { size, .. } if size == MAX_ARCHIVE_BYTES + 1),
        "unexpected error: {error}"
    );
}
