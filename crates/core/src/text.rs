//! Document text as an immutable piece tree. Editing returns a new `Text`
//! that shares almost everything with the old one, so undo steps, background
//! saves and searches can each keep their own copy at almost no cost.

use crate::original::{Original, count_newlines};
use std::{io, ops::Range, sync::Arc};

/// Longest piece of inserted text.
const MAX_PIECE: usize = 64 * 1024;
/// Text typed next to a piece this small is merged into it.
const MERGE: usize = 1024;
/// Edits closer together than this become one piece, which takes less memory
/// than separate pieces when thousands of neighbouring lines change.
const GAP: u64 = 128;

/// Replaces `start..end` with `text`. Offsets refer to the text before any
/// edit of the same batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: u64,
    pub end: u64,
    pub text: Vec<u8>,
}

impl Edit {
    pub fn new(range: Range<u64>, text: impl Into<Vec<u8>>) -> Self {
        Self { start: range.start, end: range.end, text: text.into() }
    }
}

#[derive(Clone)]
enum Source {
    Original,
    Added(Arc<[u8]>),
}

#[derive(Clone)]
struct Piece {
    source: Source,
    start: u64,
    len: u64,
    newlines: u64,
}

struct Node {
    left: Tree,
    right: Tree,
    piece: Piece,
    bytes: u64,
    newlines: u64,
    height: u8,
}

type Tree = Option<Arc<Node>>;

/// Receives a line's number, start offset and content.
pub type LineVisitor<'a> = &'a mut dyn FnMut(u64, u64, &[u8]) -> io::Result<()>;

/// Where a stretch of text comes from; used by recovery files.
pub enum Part<'a> {
    Original(Range<u64>),
    Added(&'a [u8]),
}

#[derive(Clone)]
pub struct Text {
    original: Arc<Original>,
    root: Tree,
}

fn height(t: &Tree) -> u8 {
    t.as_ref().map_or(0, |n| n.height)
}

fn bytes(t: &Tree) -> u64 {
    t.as_ref().map_or(0, |n| n.bytes)
}

fn newlines(t: &Tree) -> u64 {
    t.as_ref().map_or(0, |n| n.newlines)
}

fn node(left: Tree, piece: Piece, right: Tree) -> Tree {
    Some(Arc::new(Node {
        bytes: bytes(&left) + piece.len + bytes(&right),
        newlines: newlines(&left) + piece.newlines + newlines(&right),
        height: height(&left).max(height(&right)) + 1,
        left,
        right,
        piece,
    }))
}

/// Builds a node whose sides may differ in height by up to three.
fn balance(l: Tree, p: Piece, r: Tree) -> Tree {
    let (hl, hr) = (height(&l), height(&r));
    if hl > hr + 2 {
        let n = l.unwrap();
        if height(&n.left) >= height(&n.right) {
            node(n.left.clone(), n.piece.clone(), node(n.right.clone(), p, r))
        } else {
            let m = n.right.as_ref().unwrap();
            node(
                node(n.left.clone(), n.piece.clone(), m.left.clone()),
                m.piece.clone(),
                node(m.right.clone(), p, r),
            )
        }
    } else if hr > hl + 2 {
        let n = r.unwrap();
        if height(&n.right) >= height(&n.left) {
            node(node(l, p, n.left.clone()), n.piece.clone(), n.right.clone())
        } else {
            let m = n.left.as_ref().unwrap();
            node(
                node(l, p, m.left.clone()),
                m.piece.clone(),
                node(m.right.clone(), n.piece.clone(), n.right.clone()),
            )
        }
    } else {
        node(l, p, r)
    }
}

/// Joins two trees of any height with `p` between them.
fn join(l: Tree, p: Piece, r: Tree) -> Tree {
    let (hl, hr) = (height(&l), height(&r));
    if hl > hr + 2 {
        let n = l.unwrap();
        balance(n.left.clone(), n.piece.clone(), join(n.right.clone(), p, r))
    } else if hr > hl + 2 {
        let n = r.unwrap();
        balance(join(l, p, n.left.clone()), n.piece.clone(), n.right.clone())
    } else {
        node(l, p, r)
    }
}

fn take_last(t: &Arc<Node>) -> (Tree, Piece) {
    match &t.right {
        None => (t.left.clone(), t.piece.clone()),
        Some(r) => {
            let (rest, last) = take_last(r);
            (join(t.left.clone(), t.piece.clone(), rest), last)
        }
    }
}

fn concat(l: Tree, r: Tree) -> Tree {
    match (l, r) {
        (None, t) | (t, None) => t,
        (Some(l), r) => {
            let (rest, last) = take_last(&l);
            join(rest, last, r)
        }
    }
}

impl Text {
    /// The whole of `original`, or the indexed start of it.
    pub fn new(original: Arc<Original>, skip: u64) -> io::Result<Self> {
        let end = original.indexed();
        let mut text = Self { original, root: None };
        if end > skip {
            let piece = text.original_piece(skip..end)?;
            text.root = node(None, piece, None);
        }
        Ok(text)
    }

    pub fn from_bytes(data: impl Into<Vec<u8>>) -> Self {
        Self::new(Original::from_memory(data.into()), 0).expect("memory reads cannot fail")
    }

    /// Rebuilds a text from recovery parts.
    pub fn from_parts<'a>(
        original: Arc<Original>,
        parts: impl IntoIterator<Item = Part<'a>>,
    ) -> io::Result<Self> {
        let mut text = Self { original, root: None };
        for part in parts {
            match part {
                Part::Original(r) => {
                    if r.start > r.end || r.end > text.original.indexed() {
                        return Err(io::Error::other("recovery data does not match the file"));
                    }
                    if r.start < r.end {
                        let piece = text.original_piece(r)?;
                        text.root = join(text.root.take(), piece, None);
                    }
                }
                Part::Added(data) => text.root = append(text.root.take(), data),
            }
        }
        Ok(text)
    }

    pub fn original(&self) -> &Arc<Original> {
        &self.original
    }

    pub fn len(&self) -> u64 {
        bytes(&self.root)
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// Number of lines; an empty text has one.
    pub fn lines(&self) -> u64 {
        newlines(&self.root) + 1
    }

    fn original_piece(&self, r: Range<u64>) -> io::Result<Piece> {
        let o = &self.original;
        let newlines = o.newlines_before(r.end)? - o.newlines_before(r.start)?;
        Ok(Piece { source: Source::Original, start: r.start, len: r.end - r.start, newlines })
    }

    fn piece_newlines(&self, p: &Piece, len: u64) -> io::Result<u64> {
        match &p.source {
            Source::Original => Ok(self.original.newlines_before(p.start + len)?
                - self.original.newlines_before(p.start)?),
            Source::Added(d) => Ok(count_newlines(&d[p.start as usize..(p.start + len) as usize])),
        }
    }

    fn split(&self, t: &Tree, at: u64) -> io::Result<(Tree, Tree)> {
        let Some(n) = t else { return Ok((None, None)) };
        let left = bytes(&n.left);
        let right = left + n.piece.len;
        if at <= left {
            let (a, b) = self.split(&n.left, at)?;
            return Ok((a, join(b, n.piece.clone(), n.right.clone())));
        }
        if at >= right {
            let (a, b) = self.split(&n.right, at - right)?;
            return Ok((join(n.left.clone(), n.piece.clone(), a), b));
        }
        let cut = at - left;
        let before = self.piece_newlines(&n.piece, cut)?;
        let a = Piece { len: cut, newlines: before, ..n.piece.clone() };
        let b = Piece {
            start: n.piece.start + cut,
            len: n.piece.len - cut,
            newlines: n.piece.newlines - before,
            source: n.piece.source.clone(),
        };
        Ok((join(n.left.clone(), a, None), join(None, b, n.right.clone())))
    }

    /// Applies edits, which must be sorted and must not overlap.
    pub fn apply(&self, edits: &[Edit]) -> io::Result<Self> {
        let (mut out, mut rest, mut done) = (None, self.root.clone(), 0);
        let mut i = 0;
        while i < edits.len() {
            let start = edits[i].start;
            let mut end = edits[i].end;
            let mut merged: Option<Vec<u8>> = None;
            while let Some(next) = edits.get(i + 1) {
                assert!(next.start >= end, "edits overlap or are out of order");
                let size = merged.as_ref().map_or(edits[i].text.len(), Vec::len);
                if next.start - end > GAP || size > MAX_PIECE {
                    break;
                }
                let buf = merged.get_or_insert_with(|| edits[i].text.clone());
                self.append_range(end..next.start, buf)?;
                buf.extend_from_slice(&next.text);
                end = next.end;
                i += 1;
            }
            assert!(start <= end && end <= self.len(), "edit is out of range");
            let (before, from) = self.split(&rest, start - done)?;
            let (_, after) = self.split(&from, end - start)?;
            out = append(concat(out, before), merged.as_deref().unwrap_or(&edits[i].text));
            rest = after;
            done = end;
            i += 1;
        }
        Ok(Self { original: self.original.clone(), root: concat(out, rest) })
    }

    /// Passes `range` to `f` in slices until it returns false.
    pub fn slices(&self, range: Range<u64>, f: &mut dyn FnMut(&[u8]) -> bool) -> io::Result<bool> {
        self.walk(&self.root, range.start, range.end.min(self.len()), f)
    }

    fn walk(
        &self,
        t: &Tree,
        from: u64,
        to: u64,
        f: &mut dyn FnMut(&[u8]) -> bool,
    ) -> io::Result<bool> {
        let Some(n) = t else { return Ok(true) };
        if from >= to {
            return Ok(true);
        }
        let left = bytes(&n.left);
        let right = left + n.piece.len;
        if from < left && !self.walk(&n.left, from, to.min(left), f)? {
            return Ok(false);
        }
        let (a, b) = (from.max(left), to.min(right));
        if a < b {
            let start = n.piece.start + a - left;
            let go_on = match &n.piece.source {
                Source::Original => self.original.slices(start, b - a, f)?,
                Source::Added(d) => f(&d[start as usize..(start + b - a) as usize]),
            };
            if !go_on {
                return Ok(false);
            }
        }
        if to > right {
            return self.walk(&n.right, from.max(right) - right, to - right, f);
        }
        Ok(true)
    }

    fn append_range(&self, range: Range<u64>, out: &mut Vec<u8>) -> io::Result<()> {
        self.slices(range, &mut |s| {
            out.extend_from_slice(s);
            true
        })?;
        Ok(())
    }

    pub fn read(&self, range: Range<u64>) -> io::Result<Vec<u8>> {
        let len = range.end.min(self.len()).saturating_sub(range.start);
        let mut out = Vec::with_capacity(len as usize);
        self.append_range(range, &mut out)?;
        Ok(out)
    }

    pub fn byte(&self, at: u64) -> io::Result<Option<u8>> {
        Ok(self.read(at..at + 1)?.first().copied())
    }

    /// Start of `line`, counting from 0. Past the end, returns the length.
    pub fn line_start(&self, line: u64) -> io::Result<u64> {
        if line == 0 {
            return Ok(0);
        }
        if line >= self.lines() {
            return Ok(self.len());
        }
        let (mut t, mut want, mut base) = (self.root.as_ref().unwrap(), line, 0);
        loop {
            let left = newlines(&t.left);
            if want <= left {
                t = t.left.as_ref().unwrap();
                continue;
            }
            want -= left;
            base += bytes(&t.left);
            if want > t.piece.newlines {
                want -= t.piece.newlines;
                base += t.piece.len;
                t = t.right.as_ref().unwrap();
                continue;
            }
            let p = &t.piece;
            let within = match &p.source {
                Source::Original => {
                    let n = self.original.newlines_before(p.start)? + want;
                    self.original.after_newline(n)? - p.start
                }
                Source::Added(d) => {
                    let d = &d[p.start as usize..(p.start + p.len) as usize];
                    memchr::memchr_iter(b'\n', d).nth(want as usize - 1).unwrap() as u64 + 1
                }
            };
            return Ok(base + within);
        }
    }

    /// Line containing `offset`.
    pub fn line_of(&self, offset: u64) -> io::Result<u64> {
        let (mut t, mut at, mut count) = (&self.root, offset.min(self.len()), 0);
        while let Some(n) = t {
            let left = bytes(&n.left);
            if at <= left {
                t = &n.left;
                continue;
            }
            count += newlines(&n.left);
            at -= left;
            if at <= n.piece.len {
                return Ok(count + self.piece_newlines(&n.piece, at)?);
            }
            count += n.piece.newlines;
            at -= n.piece.len;
            t = &n.right;
        }
        Ok(count)
    }

    /// Range of `line` without its line ending.
    pub fn line_range(&self, line: u64) -> io::Result<Range<u64>> {
        let start = self.line_start(line)?;
        if line + 1 >= self.lines() {
            return Ok(start..self.len());
        }
        let end = self.line_start(line + 1)? - 1;
        let crlf = end > start && self.byte(end - 1)? == Some(b'\r');
        Ok(start..end - u64::from(crlf))
    }

    /// Calls `f(line, start, content)` for each line of the inclusive range.
    /// Lines longer than `max` bytes are an error, since they are copied.
    pub fn for_lines(&self, first: u64, last: u64, max: usize, f: LineVisitor) -> io::Result<()> {
        let last = last.min(self.lines() - 1);
        let mut start = self.line_start(first)?;
        let end = if last + 1 >= self.lines() { self.len() } else { self.line_start(last + 1)? };
        let (mut line, mut partial, mut result) = (first, Vec::new(), Ok(()));
        self.slices(start..end, &mut |mut s| {
            while let Some(nl) = memchr::memchr(b'\n', s) {
                let whole: &[u8] = if partial.is_empty() {
                    &s[..nl]
                } else {
                    partial.extend_from_slice(&s[..nl]);
                    &partial
                };
                result = f(line, start, whole.strip_suffix(b"\r").unwrap_or(whole));
                start += whole.len() as u64 + 1;
                partial.clear();
                line += 1;
                s = &s[nl + 1..];
                if result.is_err() {
                    return false;
                }
            }
            partial.extend_from_slice(s);
            if partial.len() > max {
                result = Err(io::Error::other("a line is too long for this operation"));
            }
            result.is_ok()
        })?;
        result?;
        if line <= last { f(line, start, &partial) } else { Ok(()) }
    }

    /// Visits the pieces in order, for recovery files.
    pub fn parts(&self, f: &mut dyn FnMut(Part) -> io::Result<()>) -> io::Result<()> {
        fn go(t: &Tree, f: &mut dyn FnMut(Part) -> io::Result<()>) -> io::Result<()> {
            let Some(n) = t else { return Ok(()) };
            go(&n.left, f)?;
            let (a, b) = (n.piece.start, n.piece.start + n.piece.len);
            f(match &n.piece.source {
                Source::Original => Part::Original(a..b),
                Source::Added(d) => Part::Added(&d[a as usize..b as usize]),
            })?;
            go(&n.right, f)
        }
        go(&self.root, f)
    }

    #[cfg(test)]
    fn check(&self) -> usize {
        fn go(t: &Tree) -> usize {
            let Some(n) = t else { return 0 };
            assert!(height(&n.left).abs_diff(height(&n.right)) <= 2, "unbalanced");
            assert!(n.piece.len > 0);
            1 + go(&n.left) + go(&n.right)
        }
        go(&self.root)
    }
}

/// Adds inserted text at the end, merging it into a small last piece.
fn append(mut t: Tree, mut text: &[u8]) -> Tree {
    if text.is_empty() {
        return t;
    }
    if text.len() < MERGE
        && let Some(n) = &t
    {
        let (rest, last) = take_last(n);
        if let Source::Added(d) = &last.source
            && last.len as usize + text.len() <= MERGE
        {
            let old = &d[last.start as usize..(last.start + last.len) as usize];
            return join(rest, added([old, text].concat().into()), None);
        }
    }
    while !text.is_empty() {
        let (now, later) = text.split_at(text.len().min(MAX_PIECE));
        t = join(t, added(now.into()), None);
        text = later;
    }
    t
}

fn added(data: Arc<[u8]>) -> Piece {
    let (len, newlines) = (data.len() as u64, count_newlines(&data));
    Piece { source: Source::Added(data), start: 0, len, newlines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;

    fn compare(text: &Text, model: &[u8], rng: &mut Rng) {
        assert_eq!(text.len(), model.len() as u64);
        assert_eq!(text.lines(), count_newlines(model) + 1);
        let a = rng.below(model.len() + 1);
        let b = a + rng.below(model.len() + 1 - a);
        assert_eq!(text.read(a as u64..b as u64).unwrap(), &model[a..b]);
        assert_eq!(text.line_of(a as u64).unwrap(), count_newlines(&model[..a]));
        let line = rng.below(text.lines() as usize);
        let start = if line == 0 {
            0
        } else {
            memchr::memchr_iter(b'\n', model).nth(line - 1).unwrap() + 1
        };
        assert_eq!(text.line_start(line as u64).unwrap(), start as u64);
        let end = memchr::memchr(b'\n', &model[start..]).map_or(model.len(), |n| start + n);
        let content = &model[start..end];
        let had_newline = end < model.len();
        let content =
            if had_newline { content.strip_suffix(b"\r").unwrap_or(content) } else { content };
        let r = text.line_range(line as u64).unwrap();
        assert_eq!(text.read(r).unwrap(), content);
    }

    fn on_disk(data: &[u8]) -> Arc<Original> {
        let mut f = std::fs::File::from(
            rustix::fs::memfd_create("test", rustix::fs::MemfdFlags::CLOEXEC).unwrap(),
        );
        io::Write::write_all(&mut f, data).unwrap();
        let o = Original::from_file(f, data.len() as u64, false, 0);
        while o.index_next().unwrap() {}
        o
    }

    #[test]
    fn random_edits_match_a_plain_vector() {
        let run = |seed: u64| {
            let mut rng = Rng(seed);
            let mut model = rng.text(if seed.is_multiple_of(3) { 300_000 } else { 2_000 });
            let original = if seed.is_multiple_of(2) {
                on_disk(&model)
            } else {
                Original::from_memory(model.clone())
            };
            let mut text = Text::new(original, 0).unwrap();
            let mut history = vec![];
            for step in 0..600 {
                if step % 50 == 0 {
                    history.push((text.clone(), model.clone()));
                }
                let (mut edits, mut pos) = (vec![], 0);
                for _ in 0..1 + rng.below(4) {
                    let start = pos + rng.below(model.len() + 1 - pos);
                    let end = start + rng.below(40.min(model.len() - start) + 1);
                    let size = if rng.below(60) == 0 { 90_000 } else { rng.below(30) };
                    edits.push(Edit::new(start as u64..end as u64, rng.text(size)));
                    pos = end;
                }
                text = text.apply(&edits).unwrap();
                for e in edits.iter().rev() {
                    model.splice(e.start as usize..e.end as usize, e.text.iter().copied());
                }
                compare(&text, &model, &mut rng);
            }
            text.check();
            assert_eq!(text.read(0..text.len()).unwrap(), model);
            for (old, expected) in history {
                assert_eq!(old.read(0..old.len()).unwrap(), expected, "old version changed");
            }
            let mut lines = vec![];
            text.for_lines(0, u64::MAX, usize::MAX, &mut |n, start, l| {
                assert_eq!(n as usize, lines.len());
                assert_eq!(start, text.line_start(n)?);
                lines.push(l.to_vec());
                Ok(())
            })
            .unwrap();
            assert_eq!(lines.len() as u64, text.lines());
        };
        std::thread::scope(|s| {
            for seed in 1..=12 {
                s.spawn(move || run(seed));
            }
        });
    }

    #[test]
    fn typing_and_block_edits_stay_compact() {
        let mut text = Text::from_bytes("line\n".repeat(10_000));
        for i in 0..5_000u64 {
            text = text.apply(&[Edit::new(7 + i..7 + i, "x")]).unwrap();
        }
        assert!(text.check() < 60, "typing made {} pieces", text.check());
        let edits: Vec<_> = (0..text.lines() - 1)
            .map(|l| text.line_start(l).unwrap())
            .map(|s| Edit::new(s..s, "> "))
            .collect();
        text = text.apply(&edits).unwrap();
        assert!(text.check() < 60, "block edit made {} pieces", text.check());
    }

    #[test]
    fn uncached_blocks_load_in_the_background() {
        let data = "0123456789\n".repeat(100_000);
        let o = on_disk(data.as_bytes());
        let (tx, rx) = std::sync::mpsc::channel();
        o.on_block_loaded(move || tx.send(()).unwrap());
        let text = Text::new(o, 0).unwrap();
        let read = || crate::original::nonblocking(|| text.read(500_000..500_010));
        assert_eq!(read().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(read().unwrap(), &data.as_bytes()[500_000..500_010]);
    }
}
