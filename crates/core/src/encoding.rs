//! Text encodings. Documents are always UTF-8 internally.

use crate::text::Text;
use encoding_rs::{CoderResult, EncoderResult, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};
use std::io::{self, Read, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoding {
    pub charset: &'static encoding_rs::Encoding,
    /// Whether the file starts with a byte order mark.
    pub bom: bool,
}

impl Default for Encoding {
    fn default() -> Self {
        Self { charset: UTF_8, bom: false }
    }
}

/// Encodings offered in menus.
pub const CHOICES: [&str; 19] = [
    "UTF-8",
    "UTF-8 with BOM",
    "UTF-16LE",
    "UTF-16BE",
    "windows-1252",
    "windows-1250",
    "windows-1251",
    "windows-1253",
    "windows-1254",
    "ISO-8859-2",
    "ISO-8859-15",
    "KOI8-R",
    "Shift_JIS",
    "EUC-JP",
    "GBK",
    "gb18030",
    "Big5",
    "EUC-KR",
    "windows-874",
];

impl Encoding {
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "UTF-8 with BOM" {
            return Some(Self { charset: UTF_8, bom: true });
        }
        let charset = encoding_rs::Encoding::for_label(name.as_bytes())?;
        Some(Self { charset, bom: charset == UTF_16LE || charset == UTF_16BE })
    }

    pub fn name(&self) -> &'static str {
        if self.charset == UTF_8 && self.bom { "UTF-8 with BOM" } else { self.charset.name() }
    }

    pub fn is_utf8(&self) -> bool {
        self.charset == UTF_8
    }

    /// Bytes the byte order mark takes at the start of the file.
    pub fn bom_len(&self) -> u64 {
        match (self.bom, self.charset == UTF_8) {
            (false, _) => 0,
            (true, true) => 3,
            (true, false) => 2,
        }
    }

    /// Guesses from the start of a file, or all of it if `complete`.
    pub fn detect(data: &[u8], complete: bool) -> Self {
        if let Some((charset, _)) = encoding_rs::Encoding::for_bom(data) {
            return Self { charset, bom: true };
        }
        let valid = match std::str::from_utf8(data) {
            Ok(_) => true,
            // A sample may end in the middle of a character.
            Err(e) => !complete && e.error_len().is_none(),
        };
        // Binary files stay as they are; windows-1252 can hold any byte.
        if valid || memchr::memchr(0, data).is_some() {
            Self::default()
        } else {
            Self { charset: WINDOWS_1252, bom: false }
        }
    }
}

/// Converts `input` to UTF-8. Returns true if some of it was not valid.
pub fn decode(enc: Encoding, input: &mut dyn Read, out: &mut dyn Write) -> io::Result<bool> {
    let mut decoder = enc.charset.new_decoder_without_bom_handling();
    let (mut buf, mut text) = (vec![0; 64 * 1024], vec![0; 256 * 1024]);
    let mut skip = enc.bom_len() as usize;
    let mut errors = false;
    loop {
        let n = input.read(&mut buf)?;
        let mut data = &buf[skip.min(n)..n];
        skip -= skip.min(n);
        loop {
            let (result, read, written, bad) = decoder.decode_to_utf8(data, &mut text, n == 0);
            errors |= bad;
            out.write_all(&text[..written])?;
            data = &data[read..];
            if result == CoderResult::InputEmpty {
                break;
            }
        }
        if n == 0 {
            return Ok(errors);
        }
    }
}

/// Why a text could not be written in an encoding.
#[derive(Debug)]
pub enum EncodeError {
    /// This character does not exist in the encoding.
    Unencodable(char),
    Io(io::Error),
}

impl From<io::Error> for EncodeError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

pub fn encode(text: &Text, enc: Encoding, out: &mut dyn Write) -> Result<(), EncodeError> {
    if enc.bom {
        out.write_all(match enc.charset {
            c if c == UTF_16LE => b"\xFF\xFE",
            c if c == UTF_16BE => b"\xFE\xFF",
            _ => b"\xEF\xBB\xBF",
        })?;
    }
    let mut encoder = enc.charset.new_encoder();
    let mut result = Ok(());
    let mut carry: Vec<u8> = vec![];
    let mut buf = vec![0; 256 * 1024];
    let mut convert = |s: &str, last: bool, out: &mut dyn Write| -> Result<(), EncodeError> {
        if enc.charset == UTF_16LE || enc.charset == UTF_16BE {
            let little = enc.charset == UTF_16LE;
            let units = s.encode_utf16();
            let bytes: Vec<u8> = units
                .flat_map(|u| if little { u.to_le_bytes() } else { u.to_be_bytes() })
                .collect();
            return Ok(out.write_all(&bytes)?);
        }
        let mut s = s;
        loop {
            let (r, read, written) =
                encoder.encode_from_utf8_without_replacement(s, &mut buf, last);
            out.write_all(&buf[..written])?;
            s = &s[read..];
            match r {
                EncoderResult::InputEmpty => return Ok(()),
                EncoderResult::OutputFull => {}
                EncoderResult::Unmappable(c) => return Err(EncodeError::Unencodable(c)),
            }
        }
    };
    text.slices(0..text.len(), &mut |chunk| {
        if enc.is_utf8() {
            result = out.write_all(chunk).map_err(EncodeError::from);
            return result.is_ok();
        }
        // Slices may split characters: keep an incomplete end for later.
        let joined;
        let mut data = chunk;
        if !carry.is_empty() {
            joined = [&carry[..], chunk].concat();
            data = &joined;
        }
        let mut rest = vec![];
        result = match std::str::from_utf8(data) {
            Ok(s) => convert(s, false, out),
            Err(e) if e.error_len().is_none() => {
                let (ok, tail) = data.split_at(e.valid_up_to());
                rest = tail.to_vec();
                convert(std::str::from_utf8(ok).unwrap(), false, out)
            }
            Err(_) => Err(EncodeError::Unencodable('\u{FFFD}')),
        };
        carry = rest;
        result.is_ok()
    })?;
    result?;
    if !carry.is_empty() {
        return Err(EncodeError::Unencodable('\u{FFFD}'));
    }
    if enc.is_utf8() { Ok(()) } else { convert("", true, out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_choice_round_trips() {
        for name in CHOICES {
            let enc = Encoding::from_name(name).unwrap();
            assert_eq!(enc.name(), name);
            let text = "plain text\r\n".repeat(20_000);
            let mut file = vec![];
            encode(&Text::from_bytes(text.as_bytes()), enc, &mut file).unwrap();
            let mut back = vec![];
            assert!(!decode(enc, &mut &file[..], &mut back).unwrap());
            assert!(back == text.as_bytes(), "{name}");
        }
        for (name, text) in [("UTF-16LE", "é漢😀"), ("Shift_JIS", "漢字"), ("KOI8-R", "Привет")]
        {
            let enc = Encoding::from_name(name).unwrap();
            let (mut file, mut back) = (vec![], vec![]);
            encode(&Text::from_bytes(text.as_bytes()), enc, &mut file).unwrap();
            decode(enc, &mut &file[..], &mut back).unwrap();
            assert_eq!(back, text.as_bytes());
        }
    }

    #[test]
    fn missing_characters_are_an_error_not_a_question_mark() {
        let enc = Encoding::from_name("windows-1252").unwrap();
        let r = encode(&Text::from_bytes("a漢".as_bytes()), enc, &mut vec![]);
        assert!(matches!(r, Err(EncodeError::Unencodable('漢'))));
    }

    #[test]
    fn detection() {
        assert_eq!(Encoding::detect(b"\xEF\xBB\xBFa", true).name(), "UTF-8 with BOM");
        assert_eq!(Encoding::detect(b"\xFF\xFEa\0", true).name(), "UTF-16LE");
        assert_eq!(Encoding::detect("é".as_bytes(), true).name(), "UTF-8");
        assert_eq!(Encoding::detect(b"caf\xE9 ", true).name(), "windows-1252");
        assert_eq!(Encoding::detect(b"abc\xC3", false).name(), "UTF-8");
        assert_eq!(Encoding::detect(b"\x7fELF\0\xE9\xE9", true).name(), "UTF-8");
    }
}
