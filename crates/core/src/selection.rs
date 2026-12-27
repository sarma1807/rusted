//! Cursors and selections. They belong to a view, not to the document, so
//! one document can be shown in several views.

use crate::text::Edit;

/// A cursor (`head`) with the other end of its selection (`anchor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub anchor: u64,
    pub head: u64,
    /// Column to return to when moving through shorter lines.
    pub goal: Option<u64>,
}

impl Caret {
    pub fn at(offset: u64) -> Self {
        Self { anchor: offset, head: offset, goal: None }
    }

    pub fn new(anchor: u64, head: u64) -> Self {
        Self { anchor, head, goal: None }
    }

    pub fn start(&self) -> u64 {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> u64 {
        self.anchor.max(self.head)
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
}

/// Rectangle of lines and columns. It may extend past the ends of lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub anchor: (u64, u64),
    pub head: (u64, u64),
}

impl Block {
    /// First line, last line (inclusive).
    pub fn lines(&self) -> (u64, u64) {
        (self.anchor.0.min(self.head.0), self.anchor.0.max(self.head.0))
    }

    /// First column, end column (exclusive).
    pub fn cols(&self) -> (u64, u64) {
        (self.anchor.1.min(self.head.1), self.anchor.1.max(self.head.1))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Sorted, never overlapping, never empty. The number is the main caret.
    Carets(Vec<Caret>, usize),
    Block(Block),
}

impl Default for Selection {
    fn default() -> Self {
        Self::caret(Caret::at(0))
    }
}

impl Selection {
    pub fn caret(c: Caret) -> Self {
        Self::Carets(vec![c], 0)
    }

    /// Sorts carets and merges those that overlap or touch.
    pub fn carets(carets: Vec<Caret>, main: usize) -> Self {
        let main_head = carets[main].head;
        let mut sorted = carets;
        sorted.sort_by_key(|c| (c.start(), c.end()));
        let mut out: Vec<Caret> = Vec::with_capacity(sorted.len());
        for c in sorted {
            match out.last_mut() {
                Some(p)
                    if c.start() < p.end()
                        || (c.start() == p.end() && (c.is_empty() || p.is_empty())) =>
                {
                    let (start, end) = (p.start(), p.end().max(c.end()));
                    let forward =
                        if p.is_empty() { c.head >= c.anchor } else { p.head >= p.anchor };
                    *p = if forward { Caret::new(start, end) } else { Caret::new(end, start) };
                }
                _ => out.push(c),
            }
        }
        let main = out
            .iter()
            .position(|c| (c.start()..=c.end()).contains(&main_head))
            .unwrap_or(out.len() - 1);
        Self::Carets(out, main)
    }

    pub fn main(&self) -> Option<Caret> {
        match self {
            Self::Carets(c, main) => Some(c[*main]),
            Self::Block(_) => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Carets(c, _) => c.iter().all(Caret::is_empty),
            Self::Block(b) => b.anchor.1 == b.head.1,
        }
    }
}

/// Where `offset` ends up after `edits`. Text inserted exactly at the offset
/// goes before it if `after` is true.
pub fn map_offset(edits: &[Edit], offset: u64, after: bool) -> u64 {
    let mut shift = 0i64;
    for e in edits {
        if e.start > offset || (e.start == offset && e.end == offset && !after) {
            break;
        }
        if e.end > offset || (e.end == offset && e.start < offset && !after) {
            // Inside the replaced text: keep the distance where possible.
            let kept = (offset - e.start).min(e.text.len() as u64);
            return (e.start as i64 + shift) as u64 + kept;
        }
        shift += e.text.len() as i64 - (e.end - e.start) as i64;
    }
    (offset as i64 + shift) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_carets_merge() {
        let s = Selection::carets(vec![Caret::new(5, 9), Caret::at(20), Caret::new(2, 6)], 1);
        assert_eq!(s, Selection::Carets(vec![Caret::new(2, 9), Caret::at(20)], 1));
        let s = Selection::carets(vec![Caret::at(3), Caret::at(3)], 0);
        assert_eq!(s, Selection::caret(Caret::at(3)));
    }

    #[test]
    fn offsets_follow_edits() {
        let edits = [Edit::new(2..4, "xyz"), Edit::new(10..10, "ab")];
        assert_eq!(map_offset(&edits, 1, true), 1);
        assert_eq!(map_offset(&edits, 5, true), 6);
        assert_eq!(map_offset(&edits, 10, true), 13);
        assert_eq!(map_offset(&edits, 10, false), 11);
        assert_eq!(map_offset(&edits, 20, false), 23);
    }
}
