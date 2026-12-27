//! Maps bytes of a line to screen columns on a fixed-width grid.

use bstr::ByteSlice;
use unicode_width::UnicodeWidthStr;

/// Lines longer than this use one column per byte, so that finding a column
/// never requires reading a huge line from its start.
pub const LONG_LINE: u64 = 16 * 1024;

/// One user-visible character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell<'a> {
    pub start: usize,
    pub end: usize,
    pub col: u64,
    pub width: u64,
    /// U+FFFD for bytes that are not valid UTF-8.
    pub text: &'a str,
}

/// Visits the characters of `line` until `f` returns false. `col` is the
/// column of the first byte.
pub fn walk<'a>(line: &'a [u8], mut col: u64, tab: u64, mut f: impl FnMut(Cell<'a>) -> bool) {
    let mut at = 0;
    while at < line.len() {
        let simple = line[at].is_ascii() && line.get(at + 1).is_none_or(u8::is_ascii);
        let (end, text) = if simple {
            (at + 1, std::str::from_utf8(&line[at..=at]).unwrap())
        } else {
            let (_, e, g) = line[at..].grapheme_indices().next().unwrap();
            (at + e, g)
        };
        let width = match line[at] {
            b'\t' => tab - col % tab,
            c if simple && c >= b' ' => 1,
            _ => text.width().clamp(1, 2) as u64,
        };
        if !f(Cell { start: at, end, col, width, text }) {
            return;
        }
        at = end;
        col += width;
    }
}

/// Width of `line` in columns.
pub fn width(line: &[u8], tab: u64) -> u64 {
    let mut end = 0;
    walk(line, 0, tab, |c| {
        end = c.col + c.width;
        true
    });
    end
}

/// Byte position and exact column of the character boundary nearest `col`.
pub fn at_col(line: &[u8], tab: u64, col: u64) -> (usize, u64) {
    let mut found = (0, 0);
    walk(line, 0, tab, |c| {
        if c.col + c.width.div_ceil(2) > col {
            return false;
        }
        found = (c.end, c.col + c.width);
        c.col + c.width <= col
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_wide_and_combined_characters() {
        let line = "a\t漢e\u{301}\u{1f468}\u{200d}\u{1f469}z".as_bytes();
        let mut cols = vec![];
        walk(line, 0, 4, |c| {
            cols.push((c.col, c.width));
            true
        });
        assert_eq!(cols, [(0, 1), (1, 3), (4, 2), (6, 1), (7, 2), (9, 1)]);
        assert_eq!(width(line, 4), 10);
        assert_eq!(at_col(line, 4, 4), (2, 4));
        assert_eq!(at_col(line, 4, 2), (1, 1)); // left half of the tab
        assert_eq!(at_col(line, 4, 3), (2, 4)); // right half of the tab
        assert_eq!(at_col(line, 4, 99), (line.len(), 10));
    }

    #[test]
    fn invalid_utf8_advances() {
        assert_eq!(width(b"\xff\xfea", 4), 3);
    }
}
