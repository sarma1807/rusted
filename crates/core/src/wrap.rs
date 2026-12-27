//! Splits lines into screen rows. A view without word wrap uses one row per
//! line. Nothing here is stored: only visible lines are ever laid out.

use crate::{
    cells::{self, LONG_LINE},
    document::Document,
};
use std::io;

/// A screen row: a line, and which part of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Row {
    pub line: u64,
    pub part: u64,
}

/// Start of a row: offset in the document and column in the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowStart {
    pub offset: u64,
    pub col: u64,
}

/// How one line is divided into rows.
pub enum LineRows {
    Listed(Vec<RowStart>),
    /// Very long lines break after a fixed number of bytes.
    Fixed {
        start: u64,
        len: u64,
        cols: u64,
    },
}

impl LineRows {
    pub fn new(doc: &Document, line: u64, wrap: Option<u64>) -> io::Result<Self> {
        let r = doc.text().line_range(line)?;
        let first = RowStart { offset: r.start, col: 0 };
        let Some(cols) = wrap else { return Ok(Self::Listed(vec![first])) };
        let cols = cols.max(8);
        let len = r.end - r.start;
        if len > LONG_LINE {
            return Ok(Self::Fixed { start: r.start, len, cols });
        }
        let data = doc.text().read(r.clone())?;
        let mut rows = vec![first];
        // Where the row could break: after the last space seen.
        let (mut row_col, mut space) = (0, None);
        cells::walk(&data, 0, doc.tab_width, |c| {
            if c.col + c.width > row_col + cols && c.col > row_col {
                let at = space.take().unwrap_or((c.start as u64, c.col));
                rows.push(RowStart { offset: r.start + at.0, col: at.1 });
                row_col = at.1;
            }
            if c.text == " " || c.text == "\t" {
                space = Some((c.end as u64, c.col + c.width));
            }
            true
        });
        Ok(Self::Listed(rows))
    }

    pub fn count(&self) -> u64 {
        match self {
            Self::Listed(r) => r.len() as u64,
            Self::Fixed { len, cols, .. } => len.div_ceil(*cols),
        }
    }

    pub fn start(&self, doc: &Document, part: u64) -> io::Result<RowStart> {
        match self {
            Self::Listed(r) => Ok(r[(part as usize).min(r.len() - 1)]),
            Self::Fixed { start, cols, .. } => {
                let offset = doc.char_boundary(start + part * cols)?;
                Ok(RowStart { offset, col: offset - start })
            }
        }
    }

    /// The row that contains `offset`.
    pub fn part_of(&self, offset: u64) -> u64 {
        match self {
            Self::Listed(r) => r.partition_point(|s| s.offset <= offset).max(1) as u64 - 1,
            Self::Fixed { start, cols, .. } => ((offset - start) / cols).min(self.count() - 1),
        }
    }
}

/// Moves by screen rows, stopping at the start and end of the document.
pub fn step(doc: &Document, from: Row, by: i64, wrap: Option<u64>) -> io::Result<Row> {
    let last = doc.text().lines() - 1;
    let mut row = Row { line: from.line.min(last), ..from };
    if wrap.is_none() {
        let line = if by < 0 {
            row.line.saturating_sub(by.unsigned_abs())
        } else {
            (row.line + by as u64).min(last)
        };
        return Ok(Row { line, part: 0 });
    }
    let mut left = by.unsigned_abs();
    while left > 0 {
        if by > 0 {
            let below = LineRows::new(doc, row.line, wrap)?.count() - 1 - row.part;
            if left <= below {
                row.part += left;
                break;
            }
            if row.line == last {
                row.part += below;
                break;
            }
            left -= below + 1;
            row = Row { line: row.line + 1, part: 0 };
        } else {
            if left <= row.part {
                row.part -= left;
                break;
            }
            if row.line == 0 {
                row.part = 0;
                break;
            }
            left -= row.part + 1;
            let line = row.line - 1;
            row = Row { line, part: LineRows::new(doc, line, wrap)?.count() - 1 };
        }
    }
    Ok(row)
}

/// Row that shows `offset`.
pub fn row_of(doc: &Document, offset: u64, wrap: Option<u64>) -> io::Result<Row> {
    let line = doc.text().line_of(offset)?;
    if wrap.is_none() {
        return Ok(Row { line, part: 0 });
    }
    Ok(Row { line, part: LineRows::new(doc, line, wrap)?.part_of(offset) })
}

/// Offset nearest to `x` columns from the start of a row.
pub fn at_x(doc: &Document, row: Row, x: u64, wrap: Option<u64>) -> io::Result<u64> {
    let rows = LineRows::new(doc, row.line, wrap)?;
    let start = rows.start(doc, row.part)?;
    let (at, _) = doc.at_col(row.line, start.col + x)?;
    if row.part + 1 < rows.count() {
        // The end of a wrapped row belongs to the next one.
        let next = rows.start(doc, row.part + 1)?.offset;
        if at >= next {
            return crate::ops::prev_char(doc, next);
        }
    }
    Ok(at.max(start.offset))
}

/// Up and down movement by screen rows. Returns the new offset and the
/// distance from the row start to remember.
pub fn vertical(
    doc: &Document,
    offset: u64,
    goal: Option<u64>,
    by: i64,
    wrap: Option<u64>,
) -> io::Result<(u64, u64)> {
    let row = row_of(doc, offset, wrap)?;
    let x = match goal {
        Some(g) => g,
        None => {
            let start = LineRows::new(doc, row.line, wrap)?.start(doc, row.part)?;
            doc.col_of(offset)? - start.col
        }
    };
    let to = step(doc, row, by, wrap)?;
    if to == row && by != 0 {
        return Ok((if by < 0 { 0 } else { doc.text().len() }, x));
    }
    Ok((at_x(doc, to, x, wrap)?, x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document::Eol, text::Text};

    fn doc(s: &str) -> Document {
        Document::new(Text::from_bytes(s), Eol::Lf)
    }

    fn rows(d: &Document, line: u64, cols: u64) -> Vec<u64> {
        let r = LineRows::new(d, line, Some(cols)).unwrap();
        (0..r.count()).map(|i| r.start(d, i).unwrap().offset).collect()
    }

    #[test]
    fn breaks_at_spaces_or_inside_long_words() {
        let d = doc("hello wide world\nabcdefghijklmnopqrst\n\nshort");
        assert_eq!(rows(&d, 0, 11), [0, 11]);
        assert_eq!(rows(&d, 0, 8), [0, 6, 11]);
        assert_eq!(rows(&d, 1, 8), [17, 25, 33]);
        assert_eq!(rows(&d, 2, 8), [38]);
    }

    #[test]
    fn stepping_is_reversible() {
        let d = doc("hello wide world\nabcdefghijklmnopqrst\n\nshort");
        let wrap = Some(8);
        let mut seen = vec![Row::default()];
        loop {
            let next = step(&d, *seen.last().unwrap(), 1, wrap).unwrap();
            if next == *seen.last().unwrap() {
                break;
            }
            seen.push(next);
        }
        assert_eq!(seen.len(), 8);
        for (i, a) in seen.iter().enumerate() {
            for (j, b) in seen.iter().enumerate() {
                assert_eq!(step(&d, *a, j as i64 - i as i64, wrap).unwrap(), *b);
            }
        }
    }

    #[test]
    fn vertical_movement_through_wrapped_rows() {
        let d = doc("hello wide world\nxy");
        let go = |at, goal, by| vertical(&d, at, goal, by, Some(8)).unwrap();
        assert_eq!(go(2, None, 1), (8, 2));
        assert_eq!(go(8, Some(2), 1), (13, 2));
        assert_eq!(go(13, Some(2), 1), (19, 2));
        assert_eq!(go(4, None, 1), (10, 4)); // the row's last position
        assert_eq!(go(0, None, -1), (0, 0));
        assert_eq!(go(18, None, 1), (19, 1));
    }

    #[test]
    fn very_long_lines_need_no_full_scan() {
        let d = doc(&"é".repeat(50_000));
        let r = LineRows::new(&d, 0, Some(81)).unwrap();
        assert_eq!(r.count(), 100_000_u64.div_ceil(81));
        for part in 0..r.count() {
            let s = r.start(&d, part).unwrap();
            assert!(s.offset.is_multiple_of(2), "inside a character");
        }
        assert_eq!(r.part_of(100_000), r.count() - 1);
    }
}
