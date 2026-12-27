//! Counts lines, words and characters the way `wc -lwm` does.

use crate::{search::Cancel, text::Text};
use std::{io, sync::atomic::Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Line breaks.
    pub lines: u64,
    pub words: u64,
    pub chars: u64,
}

#[derive(Default)]
struct Counter {
    counts: Counts,
    in_word: bool,
}

impl Counter {
    fn add(&mut self, c: char) {
        self.counts.chars += 1;
        self.counts.lines += u64::from(c == '\n');
        self.word(!c.is_whitespace());
    }

    fn word(&mut self, inside: bool) {
        self.counts.words += u64::from(inside && !self.in_word);
        self.in_word = inside;
    }

    /// Counts complete characters and returns how many bytes that were. A
    /// character cut off at the end is left, unless this is the end of the text.
    fn feed(&mut self, data: &[u8], last: bool) -> usize {
        let mut rest = data;
        loop {
            let (valid, error) = match std::str::from_utf8(rest) {
                Ok(s) => (s, None),
                Err(e) => {
                    let (valid, _) = rest.split_at(e.valid_up_to());
                    (std::str::from_utf8(valid).unwrap(), Some(e.error_len()))
                }
            };
            valid.chars().for_each(|c| self.add(c));
            rest = &rest[valid.len()..];
            match error {
                None => return data.len(),
                Some(None) if !last => return data.len() - rest.len(),
                // Bytes that are no text belong to a word, but are no character.
                Some(length) => {
                    self.word(true);
                    rest = &rest[length.unwrap_or(rest.len())..];
                }
            }
        }
    }
}

/// Returns None if cancelled.
pub fn count(text: &Text, cancel: &Cancel) -> io::Result<Option<Counts>> {
    let mut counter = Counter::default();
    let mut cut = Vec::new();
    let complete = text.slices(0..text.len(), &mut |data| {
        let mut data = data;
        // Finish the character that the previous slice cut off.
        while !cut.is_empty() && !data.is_empty() {
            cut.push(data[0]);
            data = &data[1..];
            let used = counter.feed(&cut, false);
            cut.drain(..used);
        }
        for part in data.chunks(1 << 20) {
            cut.extend_from_slice(part);
            let used = counter.feed(&cut, false);
            cut.drain(..used);
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
        }
        true
    })?;
    counter.feed(&cut, true);
    Ok(complete.then_some(counter.counts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Edit;
    use std::{io::Write, process::*};

    fn wc(data: &[u8]) -> Counts {
        let mut child = Command::new("wc")
            .args(["-l", "-w", "-m"])
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let out = child.wait_with_output().unwrap().stdout;
        let n: Vec<u64> = String::from_utf8(out)
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        Counts { lines: n[0], words: n[1], chars: n[2] }
    }

    #[test]
    fn counts_are_those_of_wc() {
        let samples: [&[u8]; 8] = [
            b"",
            b"one",
            b"one two\nthree\n",
            b" \t\r\n  a\r\n\r\nb ",
            "héllo 漢字 😀\u{a0}x\u{3000}y — z\n".as_bytes(),
            b"bad \xff\xfe bytes \xe6\xbc",
            b"\xe6\xbc a\xc3",
            b"tab\x0bvertical\x0cform\n\n\n",
        ];
        for s in samples {
            let text = Text::from_bytes(s);
            assert_eq!(count(&text, &Cancel::new(false)).unwrap(), Some(wc(s)), "{s:?}");
        }
    }

    #[test]
    fn characters_may_be_split_between_pieces() {
        let whole = "a漢b😀c d".as_bytes();
        for at in 0..whole.len() {
            let text = Text::from_bytes(&whole[..at])
                .apply(&[Edit::new(at as u64..at as u64, &whole[at..])])
                .unwrap();
            assert_eq!(count(&text, &Cancel::new(false)).unwrap(), Some(wc(whole)), "{at}");
        }
        assert_eq!(count(&Text::from_bytes(whole), &Cancel::new(true)).unwrap(), None);
    }
}
