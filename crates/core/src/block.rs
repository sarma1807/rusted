//! Column (rectangular) editing.

use crate::{
    cells,
    document::{Document, EditKind},
    ops::{self, Case, Motion, convert_case},
    selection::{Block, Selection},
    text::Edit,
};
use std::io;

/// What column insert writes on each line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fill {
    Text(String),
    /// One entry per line, starting over at the end of the list.
    List(Vec<String>),
    Numbers(Numbers),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Numbers {
    pub start: i64,
    pub step: i64,
    /// Lines that get the same number.
    pub repeat: u32,
    /// Minimum number of digits, filled with zeros.
    pub digits: usize,
    pub base: Base,
    pub uppercase: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Base {
    Binary,
    Octal,
    #[default]
    Decimal,
    Hex,
}

impl Fill {
    pub fn row(&self, row: u64) -> String {
        match self {
            Self::Text(t) => t.clone(),
            Self::List(l) if l.is_empty() => String::new(),
            Self::List(l) => l[(row % l.len() as u64) as usize].clone(),
            Self::Numbers(n) => n.row(row),
        }
    }
}

impl Numbers {
    fn row(&self, row: u64) -> String {
        let steps = i128::from(row / u64::from(self.repeat.max(1)));
        let value = i128::from(self.start) + i128::from(self.step) * steps;
        let abs = value.unsigned_abs();
        let digits = match self.base {
            Base::Binary => format!("{abs:b}"),
            Base::Octal => format!("{abs:o}"),
            Base::Decimal => format!("{abs}"),
            Base::Hex if self.uppercase => format!("{abs:X}"),
            Base::Hex => format!("{abs:x}"),
        };
        let sign = if value < 0 { "-" } else { "" };
        format!("{sign}{digits:0>width$}", width = self.digits)
    }
}

/// The part of one line inside a block.
struct Cut {
    start: usize,
    end: usize,
    /// Spaces that stay when a tab is only partly inside the block.
    before: u64,
    after: u64,
    /// Spaces needed to reach the block on a shorter line.
    missing: u64,
}

fn cut(line: &[u8], tab: u64, c0: u64, c1: u64) -> Cut {
    let mut r = Cut { start: line.len(), end: line.len(), before: 0, after: 0, missing: 0 };
    let (mut width, mut started) = (0, false);
    cells::walk(line, 0, tab, |c| {
        let end = c.col + c.width;
        width = end;
        let is_tab = c.text == "\t";
        if end <= c0 {
            return true;
        }
        if !started {
            if c.col < c0 && !is_tab {
                return true; // a wide character cut by the left edge stays
            }
            started = true;
            r.start = c.start;
            r.before = c0.saturating_sub(c.col);
            if c.col >= c1 && r.before == 0 {
                r.end = c.start;
                return false;
            }
        }
        if c.col >= c1 && c.start > r.start {
            r.end = c.start;
            return false;
        }
        r.end = c.end;
        if end > c1 && is_tab {
            r.after = end - c1.max(c.col);
        }
        end < c1
    });
    if !started {
        r.missing = c0.saturating_sub(width);
    }
    r
}

fn spaces(n: u64) -> Vec<u8> {
    vec![b' '; n as usize]
}

/// The selected columns of each line, joined by newlines.
pub fn copy(doc: &Document, b: &Block) -> io::Result<Vec<u8>> {
    let ((l0, l1), (c0, c1)) = (b.lines(), b.cols());
    let mut out = vec![];
    doc.text().for_lines(l0, l1, ops::MAX_LINE, &mut |n, _, line| {
        if n > l0 {
            out.push(b'\n');
        }
        cells::walk(line, 0, doc.tab_width, |c| {
            let end = c.col + c.width;
            if c.text == "\t" && (c.col < c0 || end > c1) {
                // A partly selected tab is copied as the spaces it covers.
                out.extend(spaces(end.min(c1).saturating_sub(c.col.max(c0))));
            } else if c.col >= c0 && c.col < c1 {
                out.extend_from_slice(&line[c.start..c.end]);
            }
            end < c1
        });
        Ok(())
    })?;
    Ok(out)
}

/// Replaces the block on every line with `row(i)`. Lines too short to reach
/// it are padded, unless there is nothing to insert.
fn replace(
    doc: &mut Document,
    sel: &Selection,
    b: &Block,
    kind: EditKind,
    row: &mut dyn FnMut(u64) -> Vec<u8>,
) -> io::Result<()> {
    let ((l0, l1), (c0, c1)) = (b.lines(), b.cols());
    let tab = doc.tab_width;
    let mut edits = vec![];
    doc.text().for_lines(l0, l1, ops::MAX_LINE, &mut |n, start, line| {
        let c = cut(line, tab, c0, c1);
        let new = row(n - l0);
        if new.is_empty() && (c.missing > 0 || c0 == c1) {
            return Ok(());
        }
        let text = [spaces(c.missing + c.before), new, spaces(c.after)].concat();
        if !text.is_empty() || c.end > c.start {
            edits.push(Edit::new(start + c.start as u64..start + c.end as u64, text));
        }
        Ok(())
    })?;
    // Rows past the last line become new lines.
    let last = doc.text().lines() - 1;
    let mut extra = vec![];
    for n in l0.max(last + 1)..=l1 {
        let new = row(n - l0);
        extra.extend_from_slice(doc.eol.as_str().as_bytes());
        if !new.is_empty() {
            extra.extend(spaces(c0));
            extra.extend(new);
        }
    }
    if !extra.is_empty() {
        let end = doc.text().len();
        edits.push(Edit::new(end..end, extra));
    }
    doc.edit(&edits, sel, kind)
}

fn thin(b: &Block, col: u64) -> Selection {
    Selection::Block(Block { anchor: (b.anchor.0, col), head: (b.head.0, col) })
}

/// Types or pastes the same text on every line of the block.
pub fn insert(
    doc: &mut Document,
    sel: &mut Selection,
    b: Block,
    text: &[u8],
    typed: bool,
) -> io::Result<()> {
    if text.contains(&b'\n') {
        let lines: Vec<&[u8]> = text.split(|c| *c == b'\n').collect();
        return paste(doc, sel, &lines);
    }
    let (c0, c1) = b.cols();
    let kind = if typed && c0 == c1 { EditKind::Typing } else { EditKind::Other };
    replace(doc, sel, &b, kind, &mut |_| text.to_vec())?;
    *sel = thin(&b, c0 + cells::width(text, doc.tab_width));
    if typed {
        doc.continue_group(EditKind::Typing, sel);
    }
    Ok(())
}

/// Pastes lines as a block, or one line on every row of the selected block.
pub fn paste(doc: &mut Document, sel: &mut Selection, lines: &[&[u8]]) -> io::Result<()> {
    let mut deleted = false;
    let mut b = match sel {
        Selection::Block(b) => *b,
        Selection::Carets(c, main) => {
            let at = c[*main].start();
            if !c[*main].is_empty() {
                ops::delete(doc, sel, Motion::Left)?;
                deleted = true;
            }
            let pos = doc.place_of(at)?;
            Block { anchor: pos, head: pos }
        }
    };
    let (l0, l1) = b.lines();
    let (c0, c1) = b.cols();
    let repeat = lines.len() == 1;
    let before = doc.revision();
    let bottom = if repeat { l1 } else { l1.max(l0 + lines.len() as u64 - 1) };
    b = Block { anchor: (l0, c0), head: (bottom, c1) };
    let tab = doc.tab_width;
    let width = lines.iter().map(|l| cells::width(l, tab)).max().unwrap_or(0);
    replace(doc, sel, &b, EditKind::Other, &mut |i| {
        let line = if repeat { lines[0] } else { lines.get(i as usize).copied().unwrap_or(b"") };
        line.to_vec()
    })?;
    if deleted && doc.revision() != before {
        doc.merge_last_step();
    }
    *sel = thin(&b, c0 + width);
    Ok(())
}

/// Column insert: fills the block, or `rows` lines down from the caret.
pub fn fill(doc: &mut Document, sel: &mut Selection, fill: &Fill, rows: u64) -> io::Result<()> {
    if let Selection::Carets(carets, _) = &*sel
        && carets.len() > 1
    {
        let text: Vec<String> = (0..carets.len() as u64).map(|i| fill.row(i)).collect();
        let lines: Vec<&[u8]> = text.iter().map(|t| t.as_bytes()).collect();
        return ops::paste(doc, sel, &lines.join(&b'\n'), false);
    }
    let b = match &*sel {
        Selection::Block(b) => *b,
        Selection::Carets(c, main) => {
            let at = c[*main].start();
            let (line, col) = doc.place_of(at)?;
            let last = (line + rows.max(1) - 1).min(doc.text().lines() - 1);
            Block { anchor: (line, col), head: (last, col) }
        }
    };
    let mut width = 0;
    replace(doc, sel, &b, EditKind::Other, &mut |i| {
        let text = fill.row(i).into_bytes();
        width = width.max(cells::width(&text, 1));
        text
    })?;
    *sel = thin(&b, b.cols().0 + width);
    Ok(())
}

/// Deletes the block's content; a zero-width block deletes one character
/// per line in the direction of `m`.
pub fn delete(doc: &mut Document, sel: &mut Selection, mut b: Block, m: Motion) -> io::Result<()> {
    let (c0, c1) = b.cols();
    if c0 != c1 {
        replace(doc, sel, &b, EditKind::Other, &mut |_| vec![])?;
        *sel = thin(&b, c0);
        return Ok(());
    }
    let back = matches!(m, Motion::Left | Motion::WordLeft | Motion::LineStart);
    if back && c0 == 0 {
        return Ok(());
    }
    if back {
        // The caret's own line decides how wide the deleted column is.
        let line = doc.text().line_range(b.head.0)?;
        let data = doc.text().read(line)?;
        let mut to = c0 - 1;
        cells::walk(&data, 0, doc.tab_width, |c| {
            if c.col < c0 && c.col + c.width >= c0 {
                to = c.col;
            }
            c.col + c.width < c0
        });
        b.anchor.1 = to;
        b.head.1 = c0;
    } else {
        b.head.1 = c0 + 1;
    }
    let left = b.cols().0;
    replace(doc, sel, &b, EditKind::Erasing, &mut |_| vec![])?;
    *sel = thin(&b, left);
    doc.continue_group(EditKind::Erasing, sel);
    Ok(())
}

pub fn change_case(
    doc: &mut Document,
    sel: &mut Selection,
    b: Block,
    case: Case,
) -> io::Result<()> {
    let ((l0, l1), (c0, c1)) = (b.lines(), b.cols());
    let mut edits = vec![];
    doc.text().for_lines(l0, l1, ops::MAX_LINE, &mut |_, start, line| {
        let c = cut(line, doc.tab_width, c0, c1);
        let new = convert_case(&line[c.start..c.end], case);
        if new != line[c.start..c.end] {
            edits.push(Edit::new(start + c.start as u64..start + c.end as u64, new));
        }
        Ok(())
    })?;
    doc.edit(&edits, sel, EditKind::Other)
}

/// Moves or extends a block selection from the keyboard.
pub fn extend(doc: &Document, sel: &mut Selection, m: Motion) -> io::Result<()> {
    let mut b = match sel {
        Selection::Block(b) => *b,
        Selection::Carets(c, main) => {
            let c = c[*main];
            Block { anchor: doc.place_of(c.anchor)?, head: doc.place_of(c.head)? }
        }
    };
    let last = doc.text().lines() - 1;
    match m {
        Motion::Left | Motion::WordLeft => b.head.1 = b.head.1.saturating_sub(1),
        Motion::Right | Motion::WordRight => b.head.1 += 1,
        Motion::Up(n) => b.head.0 = b.head.0.saturating_sub(n),
        Motion::Down(n) => b.head.0 = (b.head.0 + n).min(last),
        Motion::LineStart => b.head.1 = 0,
        Motion::LineEnd => {
            let end = doc.text().line_range(b.head.0)?.end;
            b.head.1 = doc.col_of(end)?;
        }
        Motion::DocStart => b.head.0 = 0,
        Motion::DocEnd => b.head.0 = last,
    }
    *sel = Selection::Block(b);
    Ok(())
}
