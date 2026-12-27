//! Finding and replacing in documents and folders. Text is read in windows,
//! so documents of any size can be searched.

use crate::{
    document::{Document, Eol},
    encoding::Encoding,
    file::{self, Expect, LoadOptions, SaveError},
    ops,
    selection::{Caret, Selection},
    store::{self, Dirs},
    text::{Edit, Text},
};
use regex::bytes::{Captures, Regex, RegexBuilder};
use std::{
    collections::HashMap,
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// Text searched in one go.
const WINDOW: u64 = 1 << 20;
/// Text read beyond a window, for matches that cross its end.
const BEYOND: u64 = 64 << 10;
/// Longest line that is matched as a whole.
const LONGEST_LINE: u64 = 8 << 20;
/// Text read before a window, so that `\b` and `^` see what precedes it.
const BEFORE: u64 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub regex: bool,
    pub match_case: bool,
    pub whole_word: bool,
}

#[derive(Clone, Debug)]
pub struct Matcher {
    regex: Regex,
    is_regex: bool,
    beyond: u64,
    longest_line: u64,
}

/// What to put in place of a match.
pub struct Replacement {
    template: Vec<u8>,
    expand: bool,
}

type WindowVisitor<'a> =
    &'a mut dyn FnMut(&[u8], u64, usize, usize, &mut Option<u64>) -> io::Result<bool>;

type MatchVisitor<'a> = &'a mut dyn FnMut(&[u8], usize, Range<u64>) -> bool;

/// Raised to stop a search that nobody waits for any more.
pub type Cancel = AtomicBool;

impl Query {
    /// The error is a message for the user.
    pub fn compile(&self) -> Result<Matcher, String> {
        let pattern = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        let pattern = if self.whole_word {
            format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}")
        } else {
            pattern
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!self.match_case)
            .multi_line(true)
            .crlf(true)
            .size_limit(16 << 20)
            .build()
            .map_err(|e| match e {
                regex::Error::CompiledTooBig(_) => "The expression is too large".to_string(),
                // The first lines only repeat the expression.
                e => {
                    let text = e.to_string();
                    let last = text.lines().last().unwrap_or_default();
                    last.trim_start_matches("error: ").to_string()
                }
            })?;
        Ok(Matcher { regex, is_regex: self.regex, beyond: BEYOND, longest_line: LONGEST_LINE })
    }
}

impl Matcher {
    /// The same search, but reading little text around the wanted range.
    pub fn for_display(&self) -> Self {
        Self { beyond: 4 << 10, longest_line: 16 << 10, ..self.clone() }
    }

    /// `template` may use $1 or ${name}, and \n, \t and \\, if the query is
    /// a regular expression.
    pub fn replacement(&self, template: &str, eol: Eol) -> Replacement {
        if !self.is_regex {
            return Replacement { template: template.into(), expand: false };
        }
        let mut out = String::new();
        let mut chars = template.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push_str(eol.as_str()),
                Some('t') => out.push('\t'),
                Some('\\') | None => out.push('\\'),
                Some(other) => out.extend(['\\', other]),
            }
        }
        Replacement { template: out.into(), expand: true }
    }

    /// Calls `f` for the matches that start in `range`, in order, until it
    /// returns false.
    pub fn matches(
        &self,
        text: &Text,
        range: Range<u64>,
        cancel: &Cancel,
        f: &mut dyn FnMut(Range<u64>) -> bool,
    ) -> io::Result<()> {
        self.each_match(text, range, cancel, &mut |_, _, m| f(m))
    }

    /// The same, but `f` also gets the text around the match, and where in
    /// that text the match starts.
    fn each_match(
        &self,
        text: &Text,
        range: Range<u64>,
        cancel: &Cancel,
        f: MatchVisitor,
    ) -> io::Result<()> {
        self.windows(text, range, cancel, &mut |data, base, from, to, last| {
            let mut at = from;
            while at <= data.len()
                && let Some(m) = self.regex.find_at(data, at)
            {
                let r = base + m.start() as u64..base + m.end() as u64;
                // Like other tools, find no empty match right after a match.
                let empty = m.is_empty();
                if !(empty && *last == Some(r.start)) {
                    if m.start() > to || (m.start() == to && !at_end(text, r.start)) {
                        break;
                    }
                    *last = Some(r.end);
                    if !f(data, m.start(), r) {
                        return Ok(false);
                    }
                }
                at = if empty { m.end() + char_len(data, m.end()) } else { m.end() };
            }
            Ok(true)
        })
    }

    /// Reads `range` window by window. `f` gets the data, its offset in the
    /// document, and where the window starts and ends within the data.
    fn windows(
        &self,
        text: &Text,
        range: Range<u64>,
        cancel: &Cancel,
        f: WindowVisitor,
    ) -> io::Result<()> {
        let end = range.end.min(text.len());
        let mut start = range.start;
        let mut last = None;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let stop = (start + WINDOW).min(end);
            // Include the rest of the last line and some text after it.
            let mut limit = (stop + self.beyond).min(text.len());
            while limit < text.len() && limit < stop + self.longest_line {
                let more = (limit + self.beyond).min(text.len());
                let newline = memchr::memchr(b'\n', &text.read(limit..more)?);
                limit = newline.map_or(more, |p| limit + p as u64 + 1);
                if newline.is_some() {
                    break;
                }
            }
            let base = start.saturating_sub(BEFORE);
            let data = text.read(base..limit)?;
            let (from, to) = ((start - base) as usize, (stop - base) as usize);
            if !f(&data, base, from, to, &mut last)? || stop == end {
                return Ok(());
            }
            // Go on behind a match that reached beyond the window.
            start = stop.max(last.unwrap_or(0));
            if start >= end {
                return Ok(());
            }
        }
    }

    /// The first match at or after `from`, or else the first one of the
    /// document. The flag tells if the search started over.
    pub fn next(
        &self,
        text: &Text,
        from: u64,
        cancel: &Cancel,
    ) -> io::Result<Option<(Range<u64>, bool)>> {
        for (range, wrapped) in [(from..text.len(), false), (0..from, true)] {
            let mut found = None;
            self.matches(text, range, cancel, &mut |m| {
                found = Some(m);
                false
            })?;
            if let Some(m) = found {
                return Ok(Some((m, wrapped)));
            }
        }
        Ok(None)
    }

    /// The last match before `from`, or else the last one of the document.
    pub fn previous(
        &self,
        text: &Text,
        from: u64,
        cancel: &Cancel,
    ) -> io::Result<Option<(Range<u64>, bool)>> {
        for (range, wrapped) in [(0..from, false), (from..text.len(), true)] {
            let mut end = range.end;
            loop {
                // Start at a line, so that matches are found as when
                // searching forwards.
                let mut start = end.saturating_sub(WINDOW).max(range.start);
                if start > range.start && end - start == WINDOW {
                    start = text.line_start(text.line_of(start)?)?.max(range.start);
                }
                let mut found = None;
                self.matches(text, start..end, cancel, &mut |m| {
                    if m.start < range.end || wrapped {
                        found = Some(m);
                    }
                    true
                })?;
                if let Some(m) = found {
                    return Ok(Some((m, wrapped)));
                }
                if start == range.start {
                    break;
                }
                end = start;
            }
        }
        Ok(None)
    }

    /// The edits that replace every match.
    pub fn replace_all(
        &self,
        text: &Text,
        with: &Replacement,
        cancel: &Cancel,
    ) -> io::Result<Vec<Edit>> {
        let mut edits = vec![];
        self.each_match(text, 0..text.len(), cancel, &mut |data, at, m| {
            let new = if with.expand {
                // Groups are looked up at the match that was found.
                self.regex.captures_at(data, at).map_or_else(Vec::new, |c| with.expand(&c))
            } else {
                with.template.clone()
            };
            edits.push(Edit::new(m, new));
            true
        })?;
        Ok(edits)
    }

    /// The edit that replaces exactly the match at `range`, if it is one.
    pub fn replace_one(
        &self,
        text: &Text,
        range: Range<u64>,
        with: &Replacement,
    ) -> io::Result<Option<Edit>> {
        let base = range.start.saturating_sub(BEFORE);
        let data = text.read(base..(range.end + BEYOND).min(text.len()))?;
        let caps = self.regex.captures_at(&data, (range.start - base) as usize);
        Ok(caps.and_then(|caps| {
            let m = caps.get(0).unwrap();
            let found = base + m.start() as u64..base + m.end() as u64;
            (found == range).then(|| Edit::new(range, with.expand(&caps)))
        }))
    }
}

impl Replacement {
    fn expand(&self, caps: &Captures) -> Vec<u8> {
        if !self.expand {
            return self.template.clone();
        }
        let mut out = vec![];
        caps.expand(&self.template, &mut out);
        out
    }
}

fn at_end(text: &Text, offset: u64) -> bool {
    offset == text.len()
}

/// Length of the character at `at`, at least 1.
fn char_len(data: &[u8], at: usize) -> usize {
    let rest = data.get(at + 1..).unwrap_or_default();
    1 + rest.iter().take(3).take_while(|b| **b & 0xC0 == 0x80).count()
}

/// Selects the word at the caret, or adds a caret at the next occurrence of
/// the selected text. Returns the offset to show.
pub fn add_next(doc: &Document, sel: &mut Selection, cancel: &Cancel) -> io::Result<Option<u64>> {
    let Selection::Carets(carets, main) = &*sel else { return Ok(None) };
    let current = carets[*main];
    if current.is_empty() {
        let word = ops::word_at(doc, current.head)?;
        if word.is_empty() {
            return Ok(None);
        }
        let mut carets = carets.clone();
        carets[*main] = Caret::new(word.start, word.end);
        *sel = Selection::carets(carets, *main);
        return Ok(Some(word.end));
    }
    if current.end() - current.start() > BEYOND {
        return Ok(None);
    }
    let selected = doc.text().read(current.start()..current.end())?;
    let Ok(text) = String::from_utf8(selected) else { return Ok(None) };
    let matcher =
        Query { text, match_case: true, ..Query::default() }.compile().map_err(io::Error::other)?;
    let mut from = current.end();
    for _ in 0..=carets.len() {
        let Some((m, _)) = matcher.next(doc.text(), from, cancel)? else { return Ok(None) };
        if carets.iter().all(|c| c.end() <= m.start || c.start() >= m.end) {
            let mut carets = carets.clone();
            carets.push(Caret::new(m.start, m.end));
            let last = carets.len() - 1;
            *sel = Selection::carets(carets, last);
            return Ok(Some(m.end));
        }
        from = m.end;
    }
    Ok(None)
}

// ---- Folders ----

/// A match with its line, for lists of results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub range: Range<u64>,
    /// Counted from 0.
    pub line: u64,
    /// The line, shortened around the match.
    pub preview: String,
    /// The match within `preview`, in bytes.
    pub marked: Range<usize>,
}

/// Longest part of a line shown before a match, and in total.
const PREVIEW_BEFORE: u64 = 60;
const PREVIEW: u64 = 240;

/// All matches of a document, at most `max`. The flag tells if there are more.
pub fn hits(
    matcher: &Matcher,
    text: &Text,
    max: usize,
    cancel: &Cancel,
) -> io::Result<(Vec<Hit>, bool)> {
    let mut ranges = vec![];
    matcher.matches(text, 0..text.len(), cancel, &mut |m| {
        ranges.push(m);
        ranges.len() <= max
    })?;
    let more = ranges.len() > max;
    ranges.truncate(max);
    let hits = ranges.into_iter().map(|range| {
        let line = text.line_of(range.start)?;
        let whole = text.line_range(line)?;
        let start = whole.start.max(range.start.saturating_sub(PREVIEW_BEFORE));
        let end = whole.end.min(start + PREVIEW);
        let clean = |r: Range<u64>| -> io::Result<String> {
            let text = String::from_utf8_lossy(&text.read(r.start..r.end.max(r.start))?)
                .replace(|c: char| c.is_control(), " ");
            Ok(text)
        };
        let before = clean(start..range.start)?;
        let before = if start == whole.start {
            before.trim_start().to_string()
        } else {
            format!("…{}", before.trim_start_matches('\u{FFFD}'))
        };
        let found = clean(range.start..range.end.min(end))?;
        let after = clean(range.end.min(end)..end)?;
        let marked = before.len()..before.len() + found.len();
        Ok(Hit { range, line, preview: before + &found + after.trim_end(), marked })
    });
    Ok((hits.collect::<io::Result<_>>()?, more))
}

pub struct FolderQuery {
    pub folder: PathBuf,
    /// Patterns like `*.rs`; empty for all files.
    pub filter: Vec<String>,
    pub hidden: bool,
}

/// The matches in one file.
pub struct FileHits {
    pub path: PathBuf,
    pub hits: Vec<Hit>,
    pub more: bool,
}

#[derive(Debug, Default)]
pub struct Summary {
    pub files_searched: usize,
    /// Files that could not be read, with the reason.
    pub failed: Vec<(PathBuf, String)>,
    pub limited: bool,
}

/// Files read at the same time.
const WORKERS: usize = 4;
/// Most matches listed for one file.
const MAX_PER_FILE: usize = 1000;
/// Most matches listed in all.
const MAX_HITS: usize = 20_000;
/// Files are binary if the first part contains a zero byte.
const SAMPLE: usize = 8 << 10;

fn walk(q: &FolderQuery, cancel: &Cancel, failed: &mut Vec<(PathBuf, String)>) -> Vec<PathBuf> {
    let (mut files, mut folders) = (vec![], vec![q.folder.clone()]);
    while let Some(folder) = folders.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let entries = match fs::read_dir(&folder) {
            Ok(e) => e,
            Err(e) => {
                failed.push((folder, e.to_string()));
                continue;
            }
        };
        for e in entries.flatten() {
            let name = e.file_name();
            let name = name.as_encoded_bytes();
            if !q.hidden && name.starts_with(b".") {
                continue;
            }
            // Links are not followed: they may lead in circles.
            match e.file_type() {
                Ok(t) if t.is_dir() => folders.push(e.path()),
                Ok(t) if t.is_file() => {
                    let wanted = q.filter.is_empty()
                        || q.filter.iter().any(|p| store::wildcard(p.as_bytes(), name));
                    if wanted {
                        files.push(e.path());
                    }
                }
                _ => {}
            }
        }
    }
    files.sort();
    files
}

/// Reads a file completely enough to search it. None if it is binary.
fn load_text(path: &Path, temp_dir: &Path) -> io::Result<Option<file::Loaded>> {
    let sample = {
        use io::Read;
        let mut sample = vec![];
        fs::File::open(path)?.take(SAMPLE as u64).read_to_end(&mut sample)?;
        sample
    };
    let encoding = Encoding::detect(&sample, false);
    if sample.contains(&0) && !encoding.name().starts_with("UTF-16") {
        return Ok(None);
    }
    let opts =
        LoadOptions { in_memory_max: 32 << 20, cache_bytes: 4 << 20, encoding: None, temp_dir };
    let mut loaded = file::load(path, &opts)?;
    let original = loaded.text.original().clone();
    if original.indexed() < original.len() {
        file::index_all(&original, || true)?;
        loaded.text = Text::new(original, loaded.skip)?;
    }
    Ok(Some(loaded))
}

/// Searches a folder on several threads. `open` holds the current text of
/// documents that may differ from their file. `found` gets the results in
/// any order, from any thread.
pub fn search_folder(
    matcher: &Matcher,
    q: &FolderQuery,
    open: &HashMap<PathBuf, Text>,
    dirs: &Dirs,
    cancel: &Cancel,
    found: &(dyn Fn(FileHits) + Sync),
) -> Summary {
    let mut summary = Summary::default();
    let files = walk(q, cancel, &mut summary.failed);
    let queue = Mutex::new(files.into_iter());
    let total = Mutex::new((summary, 0usize));
    let work = || {
        loop {
            let Some(path) = queue.lock().unwrap().next() else { break };
            if cancel.load(Ordering::Relaxed) || total.lock().unwrap().0.limited {
                break;
            }
            let result = match open.get(&path) {
                Some(text) => hits(matcher, text, MAX_PER_FILE, cancel).map(Some),
                None => load_text(&path, &dirs.recovery()).and_then(|l| {
                    l.map(|l| hits(matcher, &l.text, MAX_PER_FILE, cancel)).transpose()
                }),
            };
            let mut t = total.lock().unwrap();
            match result {
                Ok(None) => {}
                Ok(Some((hits, more))) => {
                    t.0.files_searched += 1;
                    t.1 += hits.len();
                    t.0.limited |= t.1 >= MAX_HITS;
                    drop(t);
                    if !hits.is_empty() {
                        found(FileHits { path, hits, more });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => t.0.failed.push((path, e.to_string())),
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(work);
        }
    });
    total.into_inner().unwrap().0
}

/// Replaces all matches in a file that is not open. The old version is kept
/// as a backup. Returns the number of matches.
pub fn replace_in_file(
    matcher: &Matcher,
    template: &str,
    path: &Path,
    dirs: &Dirs,
    cancel: &Cancel,
) -> io::Result<usize> {
    let Some(loaded) = load_text(path, &dirs.recovery())? else { return Ok(0) };
    if loaded.lossy {
        return Err(io::Error::other("not valid text in its encoding"));
    }
    let edits =
        matcher.replace_all(&loaded.text, &matcher.replacement(template, loaded.eol), cancel)?;
    if edits.is_empty() {
        return Ok(0);
    }
    let text = loaded.text.apply(&edits)?;
    store::back_up(path, dirs)?;
    let expect = Expect::Unchanged(loaded.fingerprint);
    file::save(&text, loaded.encoding, path, expect, &dirs.recovery()).map_err(|e| match e {
        SaveError::Io(e) => e,
        e => io::Error::other(e.to_string()),
    })?;
    Ok(edits.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{original::Original, testing::Rng};

    fn matcher(text: &str, regex: bool) -> Matcher {
        Query { text: text.into(), regex, match_case: true, whole_word: false }.compile().unwrap()
    }

    fn all(m: &Matcher, text: &Text) -> Vec<Range<u64>> {
        let mut out = vec![];
        m.matches(text, 0..text.len(), &Cancel::new(false), &mut |r| {
            out.push(r);
            true
        })
        .unwrap();
        out
    }

    #[test]
    fn options() {
        let t = Text::from_bytes("Foo foo food a.b axb\r\nfoo");
        let count = |text: &str, regex, match_case, whole_word| {
            let q = Query { text: text.into(), regex, match_case, whole_word };
            all(&q.compile().unwrap(), &t).len()
        };
        assert_eq!(count("foo", false, false, false), 4);
        assert_eq!(count("foo", false, true, false), 3);
        assert_eq!(count("foo", false, false, true), 3);
        assert_eq!(count("a.b", false, true, false), 1);
        assert_eq!(count("a.b", true, true, false), 2);
        assert_eq!(count("^foo$", true, true, false), 1);
        assert_eq!(count("b$", true, true, false), 1, "$ must work before CR LF");
        assert_eq!(count("", true, true, false), 26);
        assert!(Query { text: "(".into(), regex: true, ..Query::default() }.compile().is_err());
    }

    /// Windows must not change the result, whatever crosses their borders.
    #[test]
    fn same_as_searching_everything_at_once() {
        let mut random = Rng(5);
        let mut data = vec![];
        while data.len() < 3 * WINDOW as usize {
            let piece: &[u8] =
                [b"ab" as &[u8], b"needle", b"\n", b"\r\n", "é".as_bytes(), b" ", b"aaa"]
                    [random.below(7)];
            data.extend(piece);
        }
        // Make something interesting happen exactly at the borders.
        for border in [WINDOW as usize, 2 * WINDOW as usize] {
            data[border - 3..border + 3].copy_from_slice(b"needle");
        }
        let text = Text::from_bytes(data.clone());
        for pattern in
            ["needle", r"\bab\b", "^a+", r"a+\s+a+", r"(?s)needle.{0,50}ab", "a*", r"\s$"]
        {
            let m = matcher(pattern, true);
            let direct: Vec<_> = m
                .regex
                .find_iter(&data)
                // Never inside a character.
                .filter(|m| data.get(m.start()).is_none_or(|b| b & 0xC0 != 0x80))
                .map(|m| m.start() as u64..m.end() as u64)
                .collect();
            let found = all(&m, &text);
            assert_eq!(found.len(), direct.len(), "{pattern}");
            assert!(found == direct, "{pattern}");
            let none = Cancel::new(false);
            for _ in 0..20 {
                let from = random.below(data.len()) as u64;
                let next = direct.iter().find(|m| m.start >= from).or(direct.first());
                let (got, _) = m.next(&text, from, &none).unwrap().unwrap();
                if pattern == "needle" {
                    assert_eq!(Some(&got), next);
                    let before = direct.iter().rev().find(|m| m.start < from).or(direct.last());
                    let (got, _) = m.previous(&text, from, &none).unwrap().unwrap();
                    assert_eq!(Some(&got), before);
                }
            }
        }
    }

    #[test]
    fn replacing() {
        let none = Cancel::new(false);
        let run = |text: &str, pattern: &str, regex: bool, with: &str, eol: Eol| {
            let t = Text::from_bytes(text);
            let m = matcher(pattern, regex);
            let edits = m.replace_all(&t, &m.replacement(with, eol), &none).unwrap();
            let out = t.apply(&edits).unwrap();
            String::from_utf8(out.read(0..out.len()).unwrap()).unwrap()
        };
        assert_eq!(run("a$1 b", "a", false, "$1\\n", Eol::Lf), "$1\\n$1 b");
        assert_eq!(run("k=v", r"(\w)=(?<x>\w)", true, r"${x}=$1\n\t\\", Eol::CrLf), "v=k\r\n\t\\");
        assert_eq!(run("aaa", "a*", true, "x", Eol::Lf), "x");
        assert_eq!(run("a\nb", "^", true, "> ", Eol::Lf), "> a\n> b");
        assert_eq!(run("a\nb", "$", true, ";", Eol::Lf), "a;\nb;");
        // The same as replacing in all of the text at once, also at the end
        // of a window.
        let text = "key=value é; k=v\n".repeat(WINDOW as usize / 8);
        let pattern = r"(?<k>\b\w+)=(\w*)";
        let whole = regex::Regex::new(pattern).unwrap().replace_all(&text, "$2:${k}");
        assert!(run(&text, pattern, true, "$2:${k}", Eol::Lf) == whole);
        let t = Text::from_bytes("xay");
        let m = matcher("(a)", true);
        let with = m.replacement("<$1>", Eol::Lf);
        assert_eq!(m.replace_one(&t, 1..2, &with).unwrap(), Some(Edit::new(1..2, "<a>")));
        assert_eq!(m.replace_one(&t, 0..2, &with).unwrap(), None);
    }

    #[test]
    fn next_occurrence() {
        let doc = Document::new(Text::from_bytes("foo bar foo baz foo"), Eol::Lf);
        let mut sel = Selection::caret(Caret::at(9));
        let none = Cancel::new(false);
        let ranges = |sel: &mut Selection| {
            add_next(&doc, sel, &none).unwrap();
            match sel {
                Selection::Carets(c, _) => c.iter().map(|c| c.start()).collect::<Vec<_>>(),
                Selection::Block(_) => unreachable!(),
            }
        };
        assert_eq!(ranges(&mut sel), [8]);
        assert_eq!(ranges(&mut sel), [8, 16]);
        assert_eq!(ranges(&mut sel), [0, 8, 16]);
        assert_eq!(ranges(&mut sel), [0, 8, 16]);
    }

    #[test]
    fn results_and_cancelling() {
        let text =
            Text::from_bytes(format!("one\n  {}hit\tx{}\n", "é".repeat(50), "y".repeat(500)));
        let (found, more) = hits(&matcher("hit", false), &text, 10, &Cancel::new(false)).unwrap();
        assert!(!more);
        assert_eq!(found[0].line, 1);
        assert_eq!(&found[0].preview[found[0].marked.clone()], "hit");
        assert!(found[0].preview.starts_with("…é") && found[0].preview.contains("hit x"));
        assert!(found[0].preview.len() < 300);
        let e = hits(&matcher("hit", false), &text, 10, &Cancel::new(true)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        // A large document from disk is searched without loading it.
        let big = Text::new(Original::from_memory(b"ab\n".repeat(1 << 20)), 0).unwrap();
        assert_eq!(all(&matcher("b\na", true), &big).len(), (1 << 20) - 1);
    }

    #[test]
    fn folders() {
        let root = std::env::temp_dir().join(format!("editor-search-{}", std::process::id()));
        let dirs = Dirs::create(root.join("config"), root.join("data")).unwrap();
        let files = root.join("files");
        fs::create_dir_all(files.join("sub/.git")).unwrap();
        fs::write(files.join("a.txt"), "x cat\ncat\n").unwrap();
        fs::write(files.join("sub/b.txt"), b"\xff\xfec\0a\0t\0").unwrap();
        fs::write(files.join("sub/c.md"), "cat").unwrap();
        fs::write(files.join("sub/.git/d.txt"), "cat").unwrap();
        fs::write(files.join("binary.txt"), b"cat\0\x01").unwrap();
        fs::write(files.join("open.txt"), "old").unwrap();
        std::os::unix::fs::symlink(&files, files.join("loop")).unwrap();
        let open = HashMap::from([(files.join("open.txt"), Text::from_bytes("my cat"))]);
        let q = FolderQuery { folder: files.clone(), filter: vec!["*.txt".into()], hidden: false };
        let none = Cancel::new(false);
        let m = matcher("cat", false);
        let found = Mutex::new(vec![]);
        let s = search_folder(&m, &q, &open, &dirs, &none, &|f| {
            let name = f.path.file_name().unwrap().to_string_lossy().into_owned();
            found.lock().unwrap().push((name, f.hits.len()));
        });
        let mut found = found.into_inner().unwrap();
        found.sort();
        assert_eq!(found, [("a.txt".into(), 2), ("b.txt".into(), 1), ("open.txt".into(), 1)]);
        assert_eq!((s.files_searched, s.failed.len(), s.limited), (3, 0, false));

        assert_eq!(replace_in_file(&m, "dog", &files.join("a.txt"), &dirs, &none).unwrap(), 2);
        assert_eq!(fs::read(files.join("a.txt")).unwrap(), b"x dog\ndog\n");
        assert_eq!(replace_in_file(&m, "ox", &files.join("sub/b.txt"), &dirs, &none).unwrap(), 1);
        assert_eq!(fs::read(files.join("sub/b.txt")).unwrap(), b"\xff\xfeo\0x\0");
        // Each backup comes with a note of its origin.
        assert_eq!(fs::read_dir(dirs.backups()).unwrap().count(), 4);
        fs::remove_dir_all(root).unwrap();
    }
}
