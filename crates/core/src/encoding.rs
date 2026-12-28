//! Bytes to text and back. Detection never loses data: whatever [`decode`] returns, [`encode`]
//! turns into the same bytes.

use std::borrow::Cow;
use std::fmt;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";
const UTF16_LE_BOM: &[u8] = b"\xFF\xFE";
const UTF16_BE_BOM: &[u8] = b"\xFE\xFF";

const WINDOWS_1252_HIGH_START: u8 = 0x80;
/// Bytes 0x80 to 0x9F; every other byte equals its Unicode code point. The five bytes that
/// Windows leaves undefined map to the control character with the same number (WHATWG table).
const WINDOWS_1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16LeBom,
    Utf16Be,
    Utf16BeBom,
    Windows1252,
    Iso8859_1,
}

impl Encoding {
    pub const ALL: [Self; 8] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16LeBom,
        Self::Utf16Be,
        Self::Utf16BeBom,
        Self::Windows1252,
        Self::Iso8859_1,
    ];

    /// The opposite of [`Self::name`].
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|encoding| encoding.name() == name)
    }

    /// Technical name for menus and the status bar; the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16LeBom => "UTF-16 LE BOM",
            Self::Utf16Be => "UTF-16 BE",
            Self::Utf16BeBom => "UTF-16 BE BOM",
            Self::Windows1252 => "Windows-1252 (ANSI)",
            Self::Iso8859_1 => "ISO-8859-1",
        }
    }
}

/// The bytes are not valid in the encoding the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeError {
    pub encoding: Encoding,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "not valid {}", self.encoding.name())
    }
}

impl std::error::Error for DecodeError {}

/// The text has a character that the encoding cannot store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodeError {
    pub character: char,
    pub char_index: usize,
    pub encoding: Encoding,
}

impl fmt::Display for EncodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            character,
            char_index,
            encoding,
        } = self;
        let name = encoding.name();
        write!(
            formatter,
            "{character:?} at {char_index} does not exist in {name}"
        )
    }
}

impl std::error::Error for EncodeError {}

/// Detects the encoding: a BOM whose text is valid, then valid UTF-8, then Windows-1252, which
/// accepts any byte.
pub fn decode(bytes: &[u8]) -> (Cow<'_, str>, Encoding) {
    let guess = if bytes.starts_with(UTF16_LE_BOM) {
        Encoding::Utf16Le
    } else if bytes.starts_with(UTF16_BE_BOM) {
        Encoding::Utf16Be
    } else {
        Encoding::Utf8
    };
    decode_as(bytes, guess).unwrap_or_else(|_| {
        (
            decode_single_byte(bytes, Encoding::Windows1252),
            Encoding::Windows1252,
        )
    })
}

/// Reads the bytes as `encoding`. The returned encoding says whether they really carry a BOM, so
/// that saving neither adds nor drops one.
pub fn decode_as(
    bytes: &[u8],
    encoding: Encoding,
) -> Result<(Cow<'_, str>, Encoding), DecodeError> {
    let error = DecodeError { encoding };
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => {
            let (body, actual) = match bytes.strip_prefix(UTF8_BOM) {
                Some(body) => (body, Encoding::Utf8Bom),
                None => (bytes, Encoding::Utf8),
            };
            let text = std::str::from_utf8(body).map_err(|_| error)?;
            Ok((Cow::Borrowed(text), actual))
        }
        Encoding::Utf16Le | Encoding::Utf16LeBom => {
            let (body, actual) = match bytes.strip_prefix(UTF16_LE_BOM) {
                Some(body) => (body, Encoding::Utf16LeBom),
                None => (bytes, Encoding::Utf16Le),
            };
            let text = decode_utf16(body, u16::from_le_bytes).ok_or(error)?;
            Ok((Cow::Owned(text), actual))
        }
        Encoding::Utf16Be | Encoding::Utf16BeBom => {
            let (body, actual) = match bytes.strip_prefix(UTF16_BE_BOM) {
                Some(body) => (body, Encoding::Utf16BeBom),
                None => (bytes, Encoding::Utf16Be),
            };
            let text = decode_utf16(body, u16::from_be_bytes).ok_or(error)?;
            Ok((Cow::Owned(text), actual))
        }
        Encoding::Windows1252 | Encoding::Iso8859_1 => {
            Ok((decode_single_byte(bytes, encoding), encoding))
        }
    }
}

/// `None` on an odd number of bytes or an unpaired surrogate.
fn decode_utf16(body: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = body.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(pairs.iter().map(|pair| unit(*pair)))
        .collect::<Result<String, _>>()
        .ok()
}

fn decode_single_byte(bytes: &[u8], encoding: Encoding) -> Cow<'_, str> {
    let is_windows = encoding == Encoding::Windows1252;
    let decode_byte = |&byte: &u8| match byte {
        0x80..=0x9F if is_windows => WINDOWS_1252_HIGH[usize::from(byte - WINDOWS_1252_HIGH_START)],
        _ => char::from(byte),
    };
    Cow::Owned(bytes.iter().map(decode_byte).collect())
}

/// Turns the text into bytes, or names the first character that does not fit. Never substitutes.
pub fn encode<'a>(
    chunks: impl Iterator<Item = &'a str>,
    encoding: Encoding,
) -> Result<Vec<u8>, EncodeError> {
    let mut bytes = Vec::new();
    match encoding {
        Encoding::Utf8Bom => bytes.extend_from_slice(UTF8_BOM),
        Encoding::Utf16LeBom => bytes.extend_from_slice(UTF16_LE_BOM),
        Encoding::Utf16BeBom => bytes.extend_from_slice(UTF16_BE_BOM),
        _ => {}
    }
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => {
            chunks.for_each(|chunk| bytes.extend_from_slice(chunk.as_bytes()));
        }
        Encoding::Utf16Le | Encoding::Utf16LeBom => {
            let units = chunks.flat_map(str::encode_utf16);
            bytes.extend(units.flat_map(u16::to_le_bytes));
        }
        Encoding::Utf16Be | Encoding::Utf16BeBom => {
            let units = chunks.flat_map(str::encode_utf16);
            bytes.extend(units.flat_map(u16::to_be_bytes));
        }
        Encoding::Windows1252 | Encoding::Iso8859_1 => {
            for (char_index, character) in chunks.flat_map(str::chars).enumerate() {
                let byte = encode_single_byte(character, encoding).ok_or(EncodeError {
                    character,
                    char_index,
                    encoding,
                })?;
                bytes.push(byte);
            }
        }
    }
    Ok(bytes)
}

fn encode_single_byte(character: char, encoding: Encoding) -> Option<u8> {
    let direct = u8::try_from(character).ok();
    if encoding == Encoding::Iso8859_1 || matches!(direct, Some(0..=0x7F | 0xA0..)) {
        return direct;
    }
    (WINDOWS_1252_HIGH_START..)
        .zip(WINDOWS_1252_HIGH)
        .find_map(|(byte, high)| (high == character).then_some(byte))
}
