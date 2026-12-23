//! The embedded default skin fixture: it must load, carry the expected
//! assets, and yield usable sprite fonts.

#![allow(missing_docs)]

use wa_skin::{FontKind, MAIN_WINDOW_SIZE, embedded_default};

#[test]
fn embedded_default_loads_as_classic() {
    let skin = embedded_default().expect("embedded default skin loads");
    let wa_skin::Skin::Classic(classic) = &skin else {
        panic!("embedded default should be a classic skin");
    };
    assert!(
        classic.defects().is_empty(),
        "defects: {:?}",
        classic.defects()
    );
    assert_eq!(
        classic
            .sprite("main.bmp")
            .map(|bmp| (bmp.width, bmp.height)),
        Some(MAIN_WINDOW_SIZE)
    );
    assert!(classic.sprite("titlebar.bmp").is_some());
    assert!(classic.sprite("eqmain.bmp").is_some());
    assert!(classic.sprite("plext.bmp").is_some());
}

#[test]
fn embedded_default_yields_text_and_numbers_fonts() {
    let skin = embedded_default().expect("embedded default skin loads");
    let wa_skin::Skin::Classic(classic) = &skin else {
        panic!("embedded default should be a classic skin");
    };
    let text = classic.font(FontKind::Text).expect("text font extracts");
    assert!(text.glyph('A').is_some());
    assert!(text.glyph('z').is_some());
    assert!(text.glyph('5').is_some());
    let numbers = classic
        .font(FontKind::Numbers)
        .expect("numbers font extracts");
    assert!(numbers.glyph('7').is_some());
    assert!(numbers.glyph('-').is_some());
    let ex = classic
        .font(FontKind::NumbersEx)
        .expect("nums_ex font extracts");
    assert!(ex.glyph('3').is_some());
}
