//! Compares two texts line by line, and copies single lines between them.
//! Line endings are not compared: "\n" and "\r\n" are the same.

use crate::{
    document::{Document, EditKind},
    search::Cancel,
    selection::{Caret, Selection, map_offset},
    text::{Edit, Text},
};
use std::{collections::HashMap, io, ops::Range, sync::atomic::Ordering::Relaxed};

/// More changes than this in one place are not looked at in detail.
const MAX_STEPS: usize = 1000;
/// Larger changes pair their lines in order, not by likeness.
const MAX_PAIRS: usize = 10_000;
/// Only this much of a line counts for its likeness to others.
const LIKENESS_BYTES: usize = 500;

/// Lines `a` of the first text stand where the second one has lines `b`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub a: Range<usize>,
    pub b: Range<usize>,
}

/// How a line differs from the other text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// `other` is its counterpart; the bytes in `part` differ.
    Changed { other: usize, part: Range<usize> },
    /// The other text lacks it; it would stand before line `at` there.
    Extra { at: usize },
}

/// The marked lines of one text, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub marks: Vec<(usize, Mark)>,
    /// The other text has extra lines before these lines.
    pub gaps: Vec<usize>,
}

impl Side {
    pub fn mark(&self, line: usize) -> Option<&Mark> {
        let i = self.marks.binary_search_by_key(&line, |m| m.0).ok()?;
        Some(&self.marks[i].1)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub hunks: Vec<Hunk>,
    pub a: Side,
    pub b: Side,
    /// Not even the line endings differ.
    pub same_bytes: bool,
}

impl Comparison {
    /// Lines that differ; a changed line and its counterpart count once.
    pub fn lines(&self) -> usize {
        let extra = self.b.marks.iter().filter(|m| matches!(m.1, Mark::Extra { .. })).count();
        self.a.marks.len() + extra
    }

    /// The place in the other text that belongs to `line`, which may lie
    /// between two lines. `forward` goes from the first text to the second.
    pub fn map(&self, line: f64, forward: bool) -> f64 {
        let sides = |h: &Hunk| {
            let (a, b) = (h.a.clone(), h.b.clone());
            if forward { (a, b) } else { (b, a) }
        };
        let next = self.hunks.partition_point(|h| sides(h).0.end as f64 <= line);
        if let Some((from, to)) = self.hunks.get(next).map(sides)
            && line >= from.start as f64
        {
            return to.start as f64 + (line - from.start as f64).min(to.len() as f64);
        }
        match next.checked_sub(1).map(|i| sides(&self.hunks[i])) {
            Some((from, to)) => line - from.end as f64 + to.end as f64,
            None => line,
        }
    }
}

/// Lines as `Text` counts them: one more than there are line endings.
fn split(data: &[u8]) -> Vec<&[u8]> {
    let mut lines: Vec<&[u8]> = data.split(|b| *b == b'\n').collect();
    let last = lines.len() - 1;
    for l in &mut lines[..last] {
        *l = l.strip_suffix(b"\r").unwrap_or(l);
    }
    lines
}

/// Compares two texts. None if it was cancelled.
pub fn compare<'t>(a: &'t [u8], b: &'t [u8], cancel: &Cancel) -> Option<Comparison> {
    let (lines_a, lines_b) = (split(a), split(b));
    // Equal lines get equal numbers, which are quick to compare.
    let mut numbers: HashMap<&[u8], u32> = HashMap::new();
    let mut number = |lines: &[&'t [u8]]| -> Vec<u32> {
        let mut id = |l| {
            let next = numbers.len() as u32;
            *numbers.entry(l).or_insert(next)
        };
        lines.iter().map(|l| id(*l)).collect()
    };
    let (ids_a, ids_b) = (number(&lines_a), number(&lines_b));
    let mut hunks = vec![];
    find_hunks(&ids_a, &ids_b, cancel, &mut hunks);
    if cancel.load(Relaxed) {
        return None;
    }
    let mut result = Comparison { same_bytes: a == b, ..Comparison::default() };
    for h in &hunks {
        mark_hunk(h, &lines_a, &lines_b, &mut result);
    }
    result.hunks = hunks;
    Some(result)
}

fn push(hunks: &mut Vec<Hunk>, a: Range<usize>, b: Range<usize>) {
    if a.is_empty() && b.is_empty() {
        return;
    }
    match hunks.last_mut() {
        Some(h) if h.a.end == a.start && h.b.end == b.start => {
            h.a.end = a.end;
            h.b.end = b.end;
        }
        _ => hunks.push(Hunk { a, b }),
    }
}

/// Lines that occur once in both texts cut the work into small parts, which
/// are then compared exactly.
fn find_hunks(a: &[u32], b: &[u32], cancel: &Cancel, hunks: &mut Vec<Hunk>) {
    let mut work = vec![(0..a.len(), 0..b.len())];
    while let Some((mut ra, mut rb)) = work.pop() {
        if cancel.load(Relaxed) {
            return;
        }
        while !ra.is_empty() && !rb.is_empty() && a[ra.start] == b[rb.start] {
            ra.start += 1;
            rb.start += 1;
        }
        while !ra.is_empty() && !rb.is_empty() && a[ra.end - 1] == b[rb.end - 1] {
            ra.end -= 1;
            rb.end -= 1;
        }
        if ra.is_empty() || rb.is_empty() {
            push(hunks, ra, rb);
            continue;
        }
        let anchors = anchors(a, b, &ra, &rb);
        if anchors.is_empty() {
            exact(a, b, ra, rb, hunks);
            continue;
        }
        let (mut from_a, mut from_b) = (ra.start, rb.start);
        let mut parts = vec![];
        for (x, y) in anchors {
            parts.push((from_a..x, from_b..y));
            (from_a, from_b) = (x + 1, y + 1);
        }
        parts.push((from_a..ra.end, from_b..rb.end));
        work.extend(parts.into_iter().rev());
    }
}

/// The longest series of lines that are unique in both parts and in the same
/// order.
fn anchors(a: &[u32], b: &[u32], ra: &Range<usize>, rb: &Range<usize>) -> Vec<(usize, usize)> {
    let mut seen: HashMap<u32, (u32, u32, usize)> = HashMap::new();
    for id in &a[ra.clone()] {
        seen.entry(*id).or_default().0 += 1;
    }
    for i in rb.clone() {
        if let Some(s) = seen.get_mut(&b[i]) {
            s.1 += 1;
            s.2 = i;
        }
    }
    let pairs: Vec<(usize, usize)> = ra
        .clone()
        .filter_map(|i| match seen[&a[i]] {
            (1, 1, j) => Some((i, j)),
            _ => None,
        })
        .collect();
    // Longest increasing series of the places in `b`.
    let mut ends: Vec<usize> = vec![];
    let mut before = vec![usize::MAX; pairs.len()];
    for (i, p) in pairs.iter().enumerate() {
        let at = ends.partition_point(|e| pairs[*e].1 < p.1);
        if at > 0 {
            before[i] = ends[at - 1];
        }
        if at == ends.len() {
            ends.push(i);
        } else {
            ends[at] = i;
        }
    }
    let mut out = vec![];
    let mut at = ends.last().copied().unwrap_or(usize::MAX);
    while at != usize::MAX {
        out.push(pairs[at]);
        at = before[at];
    }
    out.reverse();
    out
}

/// Myers' algorithm: the fewest inserted and removed lines.
fn exact(a: &[u32], b: &[u32], ra: Range<usize>, rb: Range<usize>, hunks: &mut Vec<Hunk>) {
    let (n, m) = (ra.len() as isize, rb.len() as isize);
    let most = ((n + m) as usize).min(MAX_STEPS) as isize;
    let equal = |x: isize, y: isize| a[ra.start + x as usize] == b[rb.start + y as usize];
    // trace[d][(k + d) / 2] is how far diagonal k gets with d steps.
    let mut trace: Vec<Vec<isize>> = vec![];
    let step = |last: &[isize], d: isize, k: isize| -> isize {
        let get = |k: isize| last[((k + d - 1) / 2) as usize];
        if k == -d || (k != d && get(k - 1) < get(k + 1)) { get(k + 1) } else { get(k - 1) + 1 }
    };
    let mut found = false;
    for d in 0..=most {
        let mut row = Vec::with_capacity(d as usize + 1);
        for k in (-d..=d).step_by(2) {
            let mut x = if d == 0 { 0 } else { step(&trace[d as usize - 1], d, k) };
            // Diagonals may leave the texts; they never come back.
            while x < n && x - k < m && x - k >= 0 && equal(x, x - k) {
                x += 1;
            }
            found |= x >= n && x - k >= m && k == n - m;
            row.push(x);
        }
        trace.push(row);
        if found {
            break;
        }
    }
    if !found {
        return push(hunks, ra, rb);
    }
    // Walk back and collect the equal lines.
    let (mut x, mut y) = (n, m);
    let mut same = vec![];
    for d in (0..trace.len() as isize).rev() {
        let k = x - y;
        let from = if d == 0 { 0 } else { step(&trace[d as usize - 1], d, k) };
        while x > from {
            x -= 1;
            y -= 1;
            same.push((x as usize, y as usize));
        }
        if d > 0 {
            let get = |k: isize| trace[d as usize - 1][((k + d - 1) / 2) as usize];
            let down = k == -d || (k != d && get(k - 1) < get(k + 1));
            if down { y -= 1 } else { x -= 1 }
        }
    }
    let (mut from_a, mut from_b) = (ra.start, rb.start);
    for (x, y) in same.into_iter().rev() {
        let (x, y) = (ra.start + x, rb.start + y);
        push(hunks, from_a..x, from_b..y);
        (from_a, from_b) = (x + 1, y + 1);
    }
    push(hunks, from_a..ra.end, from_b..rb.end);
}

fn common(a: &[u8], b: &[u8]) -> (usize, usize) {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    (start, a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count())
}

/// The bytes of both lines that differ, as whole characters.
fn changed_parts(a: &[u8], b: &[u8]) -> (Range<usize>, Range<usize>) {
    let (mut start, mut end) = common(a, b);
    let inside = |s: &[u8], at: usize| s.get(at).is_some_and(|c| c & 0xC0 == 0x80);
    while start > 0 && (inside(a, start) || inside(b, start)) {
        start -= 1;
    }
    while end > 0 && (inside(a, a.len() - end) || inside(b, b.len() - end)) {
        end -= 1;
    }
    (start..a.len() - end, start..b.len() - end)
}

/// Decides which lines of a hunk are versions of each other.
fn mark_hunk(h: &Hunk, a: &[&[u8]], b: &[&[u8]], out: &mut Comparison) {
    let (n, m) = (h.a.len(), h.b.len());
    let mut pairs = vec![];
    if n == m || n * m > MAX_PAIRS {
        pairs.extend((0..n.min(m)).map(|i| (i, i)));
    } else if n * m > 0 {
        // As many pairs as possible, and the most similar ones.
        let likeness = |x: usize, y: usize| {
            let cut = |l: &[u8]| l.trim_ascii().len().min(LIKENESS_BYTES);
            let (x, y) = (a[h.a.start + x].trim_ascii(), b[h.b.start + y].trim_ascii());
            let (x, y) = (&x[..cut(x)], &y[..cut(y)]);
            let (start, end) = common(x, y);
            1000 + ((start + end) * 1000 / x.len().max(y.len()).max(1)) as u32
        };
        let width = m + 1;
        let mut best = vec![0u32; (n + 1) * width];
        for x in (0..n).rev() {
            for y in (0..m).rev() {
                let pair = likeness(x, y) + best[(x + 1) * width + y + 1];
                best[x * width + y] =
                    pair.max(best[(x + 1) * width + y]).max(best[x * width + y + 1]);
            }
        }
        let (mut x, mut y) = (0, 0);
        while x < n && y < m {
            let here = best[x * width + y];
            if here == best[(x + 1) * width + y] {
                x += 1;
            } else if here == best[x * width + y + 1] {
                y += 1;
            } else {
                pairs.push((x, y));
                (x, y) = (x + 1, y + 1);
            }
        }
    }
    pairs.push((n, m));
    let (mut x, mut y) = (0, 0);
    for (to_x, to_y) in pairs {
        if x < to_x {
            out.b.gaps.push(h.b.start + y);
        }
        if y < to_y {
            out.a.gaps.push(h.a.start + to_x);
        }
        for i in x..to_x {
            out.a.marks.push((h.a.start + i, Mark::Extra { at: h.b.start + y }));
        }
        for i in y..to_y {
            out.b.marks.push((h.b.start + i, Mark::Extra { at: h.a.start + to_x }));
        }
        if to_x < n && to_y < m {
            let (i, j) = (h.a.start + to_x, h.b.start + to_y);
            let (part_a, part_b) = changed_parts(a[i], b[j]);
            out.a.marks.push((i, Mark::Changed { other: j, part: part_a }));
            out.b.marks.push((j, Mark::Changed { other: i, part: part_b }));
        }
        (x, y) = (to_x + 1, to_y + 1);
    }
}

/// Makes the other document `to` have this line of `from` as well.
pub fn copy_line(
    from: &Text,
    line: usize,
    mark: &Mark,
    to: &mut Document,
    selection: &mut Selection,
) -> io::Result<()> {
    let mut content = from.read(from.line_range(line as u64)?)?;
    let text = to.text();
    let edit = match mark {
        Mark::Changed { other, .. } => Edit::new(text.line_range(*other as u64)?, content),
        Mark::Extra { at } if (*at as u64) < text.lines() => {
            let start = text.line_start(*at as u64)?;
            content.extend_from_slice(to.eol.as_str().as_bytes());
            Edit::new(start..start, content)
        }
        Mark::Extra { .. } => {
            content.splice(0..0, to.eol.as_str().bytes());
            Edit::new(text.len()..text.len(), content)
        }
    };
    apply(to, edit, selection)
}

/// Removes a line together with its line ending.
pub fn delete_line(doc: &mut Document, line: usize, selection: &mut Selection) -> io::Result<()> {
    let text = doc.text();
    let line = line as u64;
    let range = if line + 1 < text.lines() {
        text.line_start(line)?..text.line_start(line + 1)?
    } else if line > 0 {
        text.line_range(line - 1)?.end..text.len()
    } else {
        0..text.len()
    };
    apply(doc, Edit::new(range, ""), selection)
}

fn apply(doc: &mut Document, edit: Edit, selection: &mut Selection) -> io::Result<()> {
    let edits = [edit];
    doc.edit(&edits, selection, EditKind::Other)?;
    if let Selection::Carets(carets, main) = selection {
        let to = |at| map_offset(&edits, at, true);
        let moved = carets.iter().map(|c| Caret::new(to(c.anchor), to(c.head))).collect();
        *selection = Selection::carets(moved, *main);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document::Eol, testing::Rng};

    fn cmp(a: &str, b: &str) -> Comparison {
        compare(a.as_bytes(), b.as_bytes(), &Cancel::new(false)).unwrap()
    }

    fn doc(data: &[u8]) -> Document {
        Document::new(Text::from_bytes(data), Eol::detect(data))
    }

    fn all(d: &Document) -> Vec<u8> {
        d.text().read(0..d.text().len()).unwrap()
    }

    #[test]
    fn finds_changed_extra_and_missing_lines() {
        let c = cmp("one\ntwo\nthree\nfour\n", "one\ntwo!\nnew\nthree\n");
        assert_eq!(c.hunks, [Hunk { a: 1..2, b: 1..3 }, Hunk { a: 3..4, b: 4..4 }]);
        assert_eq!(c.a.mark(1), Some(&Mark::Changed { other: 1, part: 3..3 }));
        assert_eq!(c.b.mark(1), Some(&Mark::Changed { other: 1, part: 3..4 }));
        assert_eq!(c.b.mark(2), Some(&Mark::Extra { at: 2 }));
        assert_eq!(c.a.mark(3), Some(&Mark::Extra { at: 4 }));
        assert_eq!((c.a.gaps, c.b.gaps), (vec![2], vec![4]));
        assert_eq!(c.a.marks.len(), 2);
    }

    #[test]
    fn similar_lines_belong_together() {
        let c = cmp("let total = 1;\n", "// a new comment\nlet total = 2;\n");
        assert_eq!(c.b.mark(0), Some(&Mark::Extra { at: 0 }));
        assert_eq!(c.a.mark(0), Some(&Mark::Changed { other: 1, part: 12..13 }));
        assert_eq!(c.lines(), 2);
    }

    #[test]
    fn whole_characters_are_marked() {
        let c = cmp("aéb", "aèb");
        assert_eq!(c.a.mark(0), Some(&Mark::Changed { other: 0, part: 1..3 }));
    }

    #[test]
    fn line_endings_do_not_count() {
        let c = cmp("a\r\nb\r\n", "a\nb\n");
        assert!(c.hunks.is_empty() && !c.same_bytes);
        assert!(cmp("a\n", "a\n").same_bytes);
        // A missing last line ending is a missing empty line.
        assert_eq!(cmp("a", "a\n").lines(), 1);
    }

    #[test]
    fn places_match_around_a_hunk() {
        let c = cmp("a\nb\nc\nd\n", "a\nX\nY\nZ\nb\nc\nd\n");
        assert_eq!(c.map(0.5, true), 0.5);
        assert_eq!(c.map(1.0, true), 4.0);
        assert_eq!(c.map(2.0, false), 1.0);
        assert_eq!(c.map(5.5, false), 2.5);
    }

    /// Copying every marked line, or deleting it where it is extra, makes any
    /// two texts equal, one line at a time.
    #[test]
    fn copying_lines_makes_texts_equal() {
        let mut rng = Rng(7);
        for round in 0..400 {
            let size = rng.below(80);
            let a = rng.text(size);
            let mut b = a.clone();
            for _ in 0..rng.below(4) {
                let at = rng.below(b.len());
                let end = (at + rng.below(12)).min(b.len());
                let size = rng.below(8);
                b.splice(at..end, rng.text(size));
            }
            let (from, mut to) = (doc(&a), doc(&b));
            let mut selection = Selection::default();
            for step in 0.. {
                assert!(step < 300, "does not end");
                let other = all(&to);
                let c = compare(&a, &other, &Cancel::new(false)).unwrap();
                let left = c.lines();
                if let Some((line, mark)) = c.a.marks.first() {
                    copy_line(from.text(), *line, mark, &mut to, &mut selection).unwrap();
                } else if let Some((line, _)) = c.b.marks.last() {
                    delete_line(&mut to, *line, &mut selection).unwrap();
                } else {
                    break;
                }
                let now = compare(&a, &all(&to), &Cancel::new(false)).unwrap().lines();
                assert!(now < left, "round {round}: {left} lines, then {now}");
            }
            assert_eq!(split(&all(&to)), split(&a));
            // Each copy is one undo step.
            while to.undo(&mut selection) {}
            assert_eq!(all(&to), b);
        }
    }

    #[test]
    fn hunks_cover_exactly_what_differs() {
        let mut rng = Rng(3);
        for _ in 0..500 {
            let (x, y) = (rng.below(60), rng.below(60));
            let (a, b) = (rng.text(x), rng.text(y));
            let (la, lb) = (split(&a), split(&b));
            let c = compare(&a, &b, &Cancel::new(false)).unwrap();
            let (mut x, mut y) = (0, 0);
            for h in &c.hunks {
                assert_eq!(la[x..h.a.start], lb[y..h.b.start]);
                (x, y) = (h.a.end, h.b.end);
            }
            assert_eq!(la[x..], lb[y..]);
            let marked: usize = c.hunks.iter().map(|h| h.a.len()).sum();
            assert_eq!(c.a.marks.len(), marked);
            assert!(c.b.marks.is_sorted_by_key(|m| m.0));
        }
    }

    #[test]
    fn large_and_unrelated_texts_end_soon() {
        let text = |f: &dyn Fn(usize) -> String| (0..200_000).map(f).collect::<String>();
        let a = text(&|i| format!("line {i} of the first text\n"));
        let b = text(&|i| format!("line {} of the first text\n", i + i / 1000));
        let c = text(&|i| format!("{}\n", i % 7));
        let d = text(&|i| format!("{}\n", (i * i) % 5));
        let start = std::time::Instant::now();
        assert!(!cmp(&a, &b).hunks.is_empty());
        cmp(&a, &c);
        cmp(&c, &d);
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
        eprintln!("3 comparisons of 200,000 lines: {:?}", start.elapsed());
    }
}
