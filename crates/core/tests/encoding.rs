//! Opening and saving text must never change bytes the user did not touch.

use amate_core::encoding::{Encoding, decode, decode_as, encode};

fn round_trip(bytes: &[u8]) -> (String, Encoding) {
    let (text, encoding) = decode(bytes);
    let saved = encode([text.as_ref()].into_iter(), encoding).expect("detected text must encode");
    assert_eq!(saved, bytes, "{encoding:?} changed the bytes");
    (text.into_owned(), encoding)
}

#[test]
fn detects_each_encoding_and_keeps_its_bytes() {
    let cases: [(&[u8], &str, Encoding); 7] = [
        (b"", "", Encoding::Utf8),
        ("año 日本".as_bytes(), "año 日本", Encoding::Utf8),
        (b"\xEF\xBB\xBFa\xC3\xB1o", "año", Encoding::Utf8Bom),
        (b"\xFF\xFEa\0\xF1\0", "añ", Encoding::Utf16LeBom),
        (b"\xFE\xFF\0a\0\xF1", "añ", Encoding::Utf16BeBom),
        (b"\xFF\xFE\x3D\xD8\x00\xDE", "😀", Encoding::Utf16LeBom),
        (b"a\xF1o \x80", "año €", Encoding::Windows1252),
    ];
    for (bytes, text, encoding) in cases {
        assert_eq!(round_trip(bytes), (text.to_owned(), encoding));
    }
}

#[test]
fn every_byte_value_survives() {
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(round_trip(&all).1, Encoding::Windows1252);
}

#[test]
fn shift_jis_survives_even_if_it_is_not_understood() {
    round_trip(b"\x93\xFA\x96\x7B\x8C\xEA\x0D\x0A");
}

#[test]
fn a_bom_followed_by_broken_text_is_not_trusted() {
    // Odd length, lone surrogate, and invalid UTF-8 after its BOM.
    for bytes in [&b"\xFF\xFEa"[..], b"\xFF\xFE\x00\xD8", b"\xEF\xBB\xBF\xFF"] {
        assert_eq!(round_trip(bytes).1, Encoding::Windows1252);
    }
}

#[test]
fn encoding_reports_the_character_that_does_not_fit() {
    let error = encode(["línea ", "1 €"].into_iter(), Encoding::Iso8859_1).unwrap_err();
    assert_eq!((error.character, error.char_index), ('€', 8));
    assert!(encode(["日"].into_iter(), Encoding::Windows1252).is_err());
    // U+0080 is not a Windows-1252 character: byte 0x80 already means the euro sign.
    assert!(encode(["\u{80}"].into_iter(), Encoding::Windows1252).is_err());
}

#[test]
fn reopening_with_another_encoding_reads_the_same_bytes_differently() {
    let (text, encoding) = decode_as(b"\x80", Encoding::Iso8859_1).unwrap();
    assert_eq!((text.as_ref(), encoding), ("\u{80}", Encoding::Iso8859_1));
    assert!(decode_as(b"\xF1", Encoding::Utf8).is_err());
    assert!(decode_as(b"a", Encoding::Utf16Le).is_err());
}

#[test]
fn reopening_does_not_invent_or_drop_a_bom() {
    for (bytes, asked, got) in [
        (&b"a\0"[..], Encoding::Utf16Le, Encoding::Utf16Le),
        (b"\xFF\xFEa\0", Encoding::Utf16Le, Encoding::Utf16LeBom),
        (b"\xEF\xBB\xBFa", Encoding::Utf8, Encoding::Utf8Bom),
    ] {
        let (text, encoding) = decode_as(bytes, asked).unwrap();
        assert_eq!((text.as_ref(), encoding), ("a", got));
        assert_eq!(
            encode([text.as_ref()].into_iter(), encoding).unwrap(),
            bytes
        );
    }
}

#[test]
fn every_encoding_is_found_by_its_name() {
    for encoding in Encoding::ALL {
        assert_eq!(Encoding::from_name(encoding.name()), Some(encoding));
    }
    assert_eq!(Encoding::from_name("KOI8-R"), None);
}
