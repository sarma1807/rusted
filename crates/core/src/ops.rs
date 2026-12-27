//! Cursor movement and editing operations.

use crate::{
    block,
    document::{Document, EditKind},
    original::count_newlines,
    selection::{Caret, Selection, map_offset},
    text::Edit,
};
use bstr::ByteSlice;
use std::{io, ops::Range};

/// Longest line that whole-line operations accept.
pub const MAX_LINE: usize = 16 << 20;
/// How far to look for a matching bracket.
const BRACKET_REACH: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Up(u64),
    Down(u64),
    DocStart,
    DocEnd,
}

fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

pub fn next_char(doc: &Document, at: u64) -> io::Result<u64> {
    let text = doc.text();
    let ahead = text.read(at..at + 128)?;
    Ok(match ahead.first() {
        None => at,
        Some(b'\r') if ahead.get(1) == Some(&b'\n') => at + 2,
        _ => at + ahead.grapheme_indices().next().map_or(1, |g| g.1) as u64,
    })
}

pub fn prev_char(doc: &Document, at: u64) -> io::Result<u64> {
    if at == 0 {
        return Ok(0);
    }
    let from = doc.char_boundary(at.saturating_sub(128))?;
    let behind = doc.text().read(from..at)?;
    if behind.ends_with(b"\r\n") {
        return Ok(at - 2);
    }
    // Only look back to the line start; characters never span lines.
    let line = behind[..behind.len() - 1].rfind_byte(b'\n').map_or(0, |n| n + 1);
    let last = behind[line..].grapheme_indices().next_back().map_or(0, |g| g.0);
    Ok(from + (line + last) as u64)
}

fn word_right(doc: &Document, at: u64) -> io::Result<u64> {
    let ahead = doc.text().read(at..at + 4096)?;
    let mut kind = None;
    for (start, _, c) in ahead.char_indices() {
        let k = class(c);
        match kind {
            None => {
                if c == '\n' {
                    return Ok(at + start as u64 + 1);
                }
                kind = Some(k);
            }
            Some(0) if k == 0 && c != '\n' => {}
            Some(old) if k == old && c != '\n' => {}
            // Skip spaces after a word, but stay on the line.
            Some(old) if old != 0 && k == 0 && c != '\n' && c != '\r' => kind = Some(0),
            Some(_) => return Ok(at + start as u64),
        }
    }
    Ok(at + ahead.len() as u64)
}

fn word_left(doc: &Document, at: u64) -> io::Result<u64> {
    let from = doc.char_boundary(at.saturating_sub(4096))?;
    let behind = doc.text().read(from..at)?;
    if behind.ends_with(b"\n") {
        return prev_char(doc, at);
    }
    let mut kind = None;
    for (start, end, c) in behind.char_indices().rev() {
        let k = class(c);
        if c == '\n' {
            return Ok(from + end as u64);
        }
        match kind {
            None | Some(0) => kind = Some(k),
            Some(old) if old == k => {}
            Some(_) => return Ok(from + end as u64),
        }
        if start == 0 {
            return Ok(from);
        }
    }
    Ok(at)
}

/// Moves a caret; the second value is the column to remember.
fn target(doc: &Document, c: &Caret, m: Motion) -> io::Result<(u64, Option<u64>)> {
    let text = doc.text();
    let at = c.head;
    let vertical = |line: u64| -> io::Result<(u64, Option<u64>)> {
        let goal = match c.goal {
            Some(g) => g,
            None => doc.col_of(at)?,
        };
        Ok((doc.at_col(line, goal)?.0, Some(goal)))
    };
    let to = match m {
        Motion::Left => prev_char(doc, at)?,
        Motion::Right => next_char(doc, at)?,
        Motion::WordLeft => word_left(doc, at)?,
        Motion::WordRight => word_right(doc, at)?,
        Motion::LineStart => {
            // First press goes to the indentation, the next to column 0.
            let r = text.line_range(text.line_of(at)?)?;
            let head = text.read(r.start..r.end.min(r.start + 4096))?;
            let indent = r.start + indent_len(&head) as u64;
            if at == indent { r.start } else { indent }
        }
        Motion::LineEnd => text.line_range(text.line_of(at)?)?.end,
        Motion::DocStart => 0,
        Motion::DocEnd => text.len(),
        Motion::Up(n) => {
            let line = text.line_of(at)?;
            if line == 0 {
                return Ok((0, c.goal));
            }
            return vertical(line.saturating_sub(n));
        }
        Motion::Down(n) => {
            let line = text.line_of(at)?;
            if line + 1 >= text.lines() {
                return Ok((text.len(), c.goal));
            }
            return vertical((line + n).min(text.lines() - 1));
        }
    };
    Ok((to, None))
}

/// Turns a column block into a caret at its moving corner.
pub fn collapse_block(doc: &Document, sel: &mut Selection) -> io::Result<()> {
    if let Selection::Block(b) = sel {
        *sel = Selection::caret(Caret::at(doc.at_col(b.head.0, b.head.1)?.0));
    }
    Ok(())
}

pub fn move_carets(doc: &Document, sel: &mut Selection, m: Motion, extend: bool) -> io::Result<()> {
    collapse_block(doc, sel)?;
    let Selection::Carets(carets, main) = sel else { unreachable!() };
    for c in carets.iter_mut() {
        if !extend && !c.is_empty() && matches!(m, Motion::Left | Motion::Right) {
            *c = Caret::at(if m == Motion::Left { c.start() } else { c.end() });
            continue;
        }
        let (head, goal) = target(doc, c, m)?;
        *c = Caret { anchor: if extend { c.anchor } else { head }, head, goal };
    }
    *sel = Selection::carets(std::mem::take(carets), *main);
    Ok(())
}

/// Adds a caret on the line above or below the outermost one.
pub fn add_caret(doc: &Document, sel: &mut Selection, down: bool) -> io::Result<()> {
    let Selection::Carets(carets, _) = sel else { return Ok(()) };
    let mut all = carets.clone();
    let edge = if down { all[all.len() - 1] } else { all[0] };
    let line = doc.text().line_of(edge.head)?;
    if (down && line + 1 >= doc.text().lines()) || (!down && line == 0) {
        return Ok(());
    }
    let m = if down { Motion::Down(1) } else { Motion::Up(1) };
    let (head, goal) = target(doc, &edge, m)?;
    all.push(Caret { anchor: head, head, goal });
    let main = all.len() - 1;
    *sel = Selection::carets(all, main);
    Ok(())
}

pub fn select_all(doc: &Document) -> Selection {
    Selection::caret(Caret::new(0, doc.text().len()))
}

/// The word, run of spaces or run of symbols around `at`.
pub fn word_at(doc: &Document, at: u64) -> io::Result<Range<u64>> {
    let text = doc.text();
    let line = text.line_range(text.line_of(at)?)?;
    let from = doc.char_boundary(at.saturating_sub(1024))?.max(line.start);
    let to = line.end.min(at + 1024);
    let data = text.read(from..to)?;
    let mid = (at.min(line.end) - from) as usize;
    let Some(k) = data[mid..].chars().next().or_else(|| data[..mid].chars().next_back()).map(class)
    else {
        return Ok(at..at);
    };
    let start = data[..mid].char_indices().rev().take_while(|c| class(c.2) == k).last();
    let end = data[mid..].char_indices().take_while(|c| class(c.2) == k).last();
    Ok(from + start.map_or(mid, |c| c.0) as u64..from + (mid + end.map_or(0, |c| c.1)) as u64)
}

/// Selected text, and whether it is a column block.
pub fn selected_text(doc: &Document, sel: &Selection) -> io::Result<(Vec<u8>, bool)> {
    match sel {
        Selection::Block(b) => Ok((block::copy(doc, b)?, true)),
        Selection::Carets(carets, _) => {
            let mut out = vec![];
            for c in carets.iter().filter(|c| !c.is_empty()) {
                if !out.is_empty() {
                    out.extend_from_slice(doc.eol.as_str().as_bytes());
                }
                out.extend(doc.text().read(c.start()..c.end())?);
            }
            Ok((out, false))
        }
    }
}

/// Replaces a range per caret. `f` returns the range, the new text and where
/// in that text the caret goes.
fn replace_each(
    doc: &mut Document,
    sel: &mut Selection,
    kind: EditKind,
    mut f: impl FnMut(&Document, &Caret) -> io::Result<(Range<u64>, Vec<u8>, usize)>,
) -> io::Result<()> {
    let Selection::Carets(carets, main) = &*sel else { return Ok(()) };
    let (mut edits, mut heads) = (Vec::with_capacity(carets.len()), vec![]);
    let (mut last, mut shift) = (0, 0i64);
    for c in carets {
        let (r, text, caret) = f(doc, c)?;
        let start = r.start.max(last);
        let end = r.end.max(start);
        heads.push(Caret::at((start as i64 + shift) as u64 + caret as u64));
        shift += text.len() as i64 - (end - start) as i64;
        last = end;
        edits.push(Edit { start, end, text });
    }
    if edits.iter().all(|e| e.start == e.end && e.text.is_empty()) {
        return Ok(());
    }
    let after = Selection::carets(heads, *main);
    doc.edit(&edits, sel, kind)?;
    *sel = after;
    doc.continue_group(kind, sel);
    Ok(())
}

/// Inserts the same text at every caret, replacing selections.
pub fn insert(doc: &mut Document, sel: &mut Selection, text: &[u8], typed: bool) -> io::Result<()> {
    if let Selection::Block(b) = *sel {
        return block::insert(doc, sel, b, text, typed);
    }
    let kind = if typed && sel.is_empty() && !text.contains(&b'\n') {
        EditKind::Typing
    } else {
        EditKind::Other
    };
    replace_each(doc, sel, kind, |_, c| Ok((c.start()..c.end(), text.to_vec(), text.len())))?;
    if typed {
        doc.continue_group(EditKind::Typing, sel);
    }
    Ok(())
}

/// Types over the characters after every caret. Line endings stay, so at the
/// end of a line this inserts. Selections are replaced as a whole.
pub fn overwrite(doc: &mut Document, sel: &mut Selection, text: &[u8]) -> io::Result<()> {
    if matches!(sel, Selection::Block(_)) || text.contains(&b'\n') {
        return insert(doc, sel, text, true);
    }
    let kind = if sel.is_empty() { EditKind::Typing } else { EditKind::Other };
    let count = text.graphemes().count();
    replace_each(doc, sel, kind, |doc, c| {
        let mut end = c.end();
        if c.is_empty() {
            let line_end = doc.text().line_range(doc.text().line_of(end)?)?.end;
            for _ in 0..count {
                if end >= line_end {
                    break;
                }
                end = next_char(doc, end)?;
            }
        }
        Ok((c.start()..end, text.to_vec(), text.len()))
    })?;
    doc.continue_group(EditKind::Typing, sel);
    Ok(())
}

/// Pastes text. A copied block goes back in as a block, and one line per
/// caret is distributed over the carets. Line endings follow the document.
pub fn paste(doc: &mut Document, sel: &mut Selection, text: &[u8], block: bool) -> io::Result<()> {
    let lines = split_lines(text);
    let as_block = matches!(sel, Selection::Block(_));
    if as_block || (block && matches!(sel, Selection::Carets(c, _) if c.len() == 1)) {
        return block::paste(doc, sel, &lines);
    }
    if let Selection::Carets(c, _) = sel
        && c.len() > 1
        && c.len() == lines.len()
    {
        let mut next = lines.iter();
        return replace_each(doc, sel, EditKind::Other, |_, c| {
            let l = next.next().unwrap();
            Ok((c.start()..c.end(), l.to_vec(), l.len()))
        });
    }
    let joined = lines.join(doc.eol.as_str().as_bytes());
    replace_each(doc, sel, EditKind::Other, |_, c| {
        Ok((c.start()..c.end(), joined.clone(), joined.len()))
    })
}

/// Deletes selections, or from each caret to where `m` leads.
pub fn delete(doc: &mut Document, sel: &mut Selection, m: Motion) -> io::Result<()> {
    if let Selection::Block(b) = *sel {
        return block::delete(doc, sel, b, m);
    }
    let kind = if sel.is_empty() { EditKind::Erasing } else { EditKind::Other };
    let any_selected = !sel.is_empty();
    replace_each(doc, sel, kind, |doc, c| {
        if any_selected {
            return Ok((c.start()..c.end(), vec![], 0));
        }
        let (to, _) = target(doc, c, m)?;
        Ok((to.min(c.head)..to.max(c.head), vec![], 0))
    })
}

fn indent_len(line: &[u8]) -> usize {
    line.iter().take_while(|b| **b == b' ' || **b == b'\t').count()
}

/// Starts a new line with the current indentation, one level deeper after an
/// opening bracket.
pub fn newline(doc: &mut Document, sel: &mut Selection, unit: &str) -> io::Result<()> {
    collapse_block(doc, sel)?;
    let eol = doc.eol.as_str();
    replace_each(doc, sel, EditKind::Other, |doc, c| {
        let text = doc.text();
        let line = text.line_start(text.line_of(c.start())?)?;
        let head = text.read(line..c.start().min(line + 4096))?;
        let indent = &head[..indent_len(&head)];
        let before = text.read(c.start().saturating_sub(1)..c.start())?;
        let after = text.byte(c.end())?;
        let mut new = [eol.as_bytes(), indent].concat();
        let opens = matches!(before.first(), Some(b'{' | b'[' | b'('));
        if opens {
            new.extend_from_slice(unit.as_bytes());
        }
        let caret = new.len();
        if opens && matches!(after, Some(b'}' | b']' | b')')) {
            new.extend_from_slice(eol.as_bytes());
            new.extend_from_slice(indent);
        }
        Ok((c.start()..c.end(), new, caret))
    })
}

/// Ranges of lines (inclusive) touched by the selection, merged.
pub fn selected_lines(doc: &Document, sel: &Selection) -> io::Result<Vec<(u64, u64)>> {
    let Selection::Carets(carets, _) = sel else {
        let Selection::Block(b) = sel else { unreachable!() };
        return Ok(vec![b.lines()]);
    };
    let mut out: Vec<(u64, u64)> = vec![];
    for c in carets {
        let first = doc.text().line_of(c.start())?;
        let mut last = doc.text().line_of(c.end())?;
        if last > first && doc.text().line_start(last)? == c.end() {
            last -= 1; // the selection only reaches the start of this line
        }
        match out.last_mut() {
            Some(p) if first <= p.1 => p.1 = p.1.max(last),
            _ => out.push((first, last)),
        }
    }
    Ok(out)
}

/// Applies edits made outside the carets and moves the carets along.
fn edit_around(doc: &mut Document, sel: &mut Selection, edits: &[Edit]) -> io::Result<()> {
    if edits.is_empty() {
        return Ok(());
    }
    doc.edit(edits, sel, EditKind::Other)?;
    if let Selection::Block(b) = sel {
        // Joining lines can leave fewer lines than the block covered.
        let last = doc.text().lines() - 1;
        b.anchor.0 = b.anchor.0.min(last);
        b.head.0 = b.head.0.min(last);
    }
    if let Selection::Carets(carets, main) = sel {
        let mapped = carets
            .iter()
            .map(|c| {
                if c.is_empty() {
                    return Caret::at(map_offset(edits, c.head, true));
                }
                let (start, end) =
                    (map_offset(edits, c.start(), false), map_offset(edits, c.end(), true));
                if c.head >= c.anchor { Caret::new(start, end) } else { Caret::new(end, start) }
            })
            .collect();
        *sel = Selection::carets(mapped, *main);
    }
    Ok(())
}

/// Rewrites each selected line. `f` gets the line and returns edits relative
/// to its start.
fn edit_lines(
    doc: &mut Document,
    sel: &mut Selection,
    ranges: &[(u64, u64)],
    mut f: impl FnMut(&[u8]) -> Vec<Edit>,
) -> io::Result<()> {
    let mut edits = vec![];
    for (first, last) in ranges {
        doc.text().for_lines(*first, *last, MAX_LINE, &mut |_, start, line| {
            for e in f(line) {
                edits.push(Edit { start: start + e.start, end: start + e.end, text: e.text });
            }
            Ok(())
        })?;
    }
    edit_around(doc, sel, &edits)
}

pub fn indent(doc: &mut Document, sel: &mut Selection, unit: &str) -> io::Result<()> {
    let lines = selected_lines(doc, sel)?;
    edit_lines(
        doc,
        sel,
        &lines,
        |l| {
            if l.is_empty() { vec![] } else { vec![Edit::new(0..0, unit)] }
        },
    )
}

pub fn outdent(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    let lines = selected_lines(doc, sel)?;
    let tab = doc.tab_width as usize;
    edit_lines(doc, sel, &lines, |l| {
        let spaces = l.iter().take(tab).take_while(|b| **b == b' ').count();
        let cut = if l.get(spaces) == Some(&b'\t') && spaces < tab { spaces + 1 } else { spaces };
        if cut == 0 { vec![] } else { vec![Edit::new(0..cut as u64, "")] }
    })
}

pub fn trim_trailing(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    let all = [(0, doc.text().lines() - 1)];
    edit_lines(doc, sel, &all, |l| {
        let keep = l.trim_end_with(|c| c == ' ' || c == '\t').len();
        if keep == l.len() { vec![] } else { vec![Edit::new(keep as u64..l.len() as u64, "")] }
    })
}

/// Adds or removes a line comment such as `// ` on the selected lines.
pub fn toggle_comment(doc: &mut Document, sel: &mut Selection, mark: &str) -> io::Result<()> {
    let lines = selected_lines(doc, sel)?;
    let (mut all, mut any, mut column) = (true, false, usize::MAX);
    for (first, last) in &lines {
        doc.text().for_lines(*first, *last, MAX_LINE, &mut |_, _, l| {
            let indent = indent_len(l);
            if indent < l.len() {
                any = true;
                all &= l[indent..].starts_with(mark.as_bytes());
                column = column.min(indent);
            }
            Ok(())
        })?;
    }
    edit_lines(doc, sel, &lines, |l| {
        let indent = indent_len(l);
        if !any || indent == l.len() {
            vec![]
        } else if all {
            let mut end = indent + mark.len();
            end += usize::from(l.get(end) == Some(&b' '));
            vec![Edit::new(indent as u64..end as u64, "")]
        } else {
            vec![Edit::new(column as u64..column as u64, format!("{mark} "))]
        }
    })
}

/// Byte range of whole lines, including the final line ending if any.
fn whole_lines(doc: &Document, (first, last): (u64, u64)) -> io::Result<Range<u64>> {
    Ok(doc.text().line_start(first)?..doc.text().line_start(last + 1)?)
}

/// Copies the selected lines. The selection moves to the lower copy.
pub fn duplicate_lines(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    let (mut edits, mut rows) = (vec![], 0);
    for lines in selected_lines(doc, sel)? {
        let r = whole_lines(doc, lines)?;
        let mut text = doc.text().read(r.clone())?;
        if !text.ends_with(b"\n") {
            text.extend_from_slice(doc.eol.as_str().as_bytes());
        }
        rows += lines.1 - lines.0 + 1;
        edits.push(Edit::new(r.start..r.start, text));
    }
    doc.edit(&edits, sel, EditKind::Other)?;
    match sel {
        Selection::Carets(carets, _) => {
            for c in carets {
                *c = Caret::new(
                    map_offset(&edits, c.anchor, true),
                    map_offset(&edits, c.head, true),
                );
            }
        }
        Selection::Block(b) => {
            b.anchor.0 += rows;
            b.head.0 += rows;
        }
    }
    Ok(())
}

pub fn delete_lines(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    let mut edits: Vec<Edit> = vec![];
    for lines in selected_lines(doc, sel)? {
        let mut r = whole_lines(doc, lines)?;
        if r.end == doc.text().len() && lines.0 > 0 {
            r.start = doc.text().line_range(lines.0 - 1)?.end; // also drop the line ending before
        }
        r.start = r.start.max(edits.last().map_or(0, |e| e.end));
        edits.push(Edit::new(r, ""));
    }
    edits.retain(|e| e.start < e.end);
    if let Selection::Block(b) = sel {
        doc.edit(&edits, &Selection::Block(*b), EditKind::Other)?;
        *sel = Selection::caret(Caret::at(edits.first().map_or(0, |e| e.start)));
        return Ok(());
    }
    edit_around(doc, sel, &edits)
}

/// Moves the selected lines past the line above or below them.
pub fn move_lines(doc: &mut Document, sel: &mut Selection, down: bool) -> io::Result<()> {
    let ranges = selected_lines(doc, sel)?;
    let (first, last) = (ranges[0].0, ranges[ranges.len() - 1].1);
    let lines = doc.text().lines();
    if (down && last + 1 >= lines) || (!down && first == 0) {
        return Ok(());
    }
    let (top, bottom) = if down { (first, last + 1) } else { (first - 1, last) };
    let area = whole_lines(doc, (top, bottom))?;
    let cut = doc.text().line_start(if down { bottom } else { first })? - area.start;
    let text = doc.text().read(area.clone())?;
    let (a, b) = text.split_at(cut as usize);
    let mut new = b.to_vec();
    let mut moved_by = b.len() as i64;
    if !b.ends_with(b"\n") {
        // The last line has no ending: hand over the one from the other part.
        let body = a.strip_suffix(b"\n").map_or(a, |s| s.strip_suffix(b"\r").unwrap_or(s));
        new.extend_from_slice(&a[body.len()..]);
        moved_by = new.len() as i64;
        new.extend_from_slice(body);
    } else {
        new.extend_from_slice(a);
    }
    let shift = if down { moved_by } else { -(cut as i64) };
    doc.edit(&[Edit::new(area, new)], sel, EditKind::Other)?;
    let len = doc.text().len();
    match sel {
        Selection::Carets(carets, _) => {
            for c in carets {
                c.anchor = ((c.anchor as i64 + shift) as u64).min(len);
                c.head = ((c.head as i64 + shift) as u64).min(len);
            }
        }
        Selection::Block(b) => {
            let step = |l: u64| if down { l + 1 } else { l - 1 };
            b.anchor.0 = step(b.anchor.0);
            b.head.0 = step(b.head.0);
        }
    }
    Ok(())
}

/// Joins the selected lines, or the current line with the next, by spaces.
pub fn join_lines(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    let mut edits: Vec<Edit> = vec![];
    for (first, last) in selected_lines(doc, sel)? {
        let last = last.max(first + 1).min(doc.text().lines() - 1);
        for line in first..last {
            let end = doc.text().line_range(line)?.end;
            let next = doc.text().line_range(line + 1)?;
            let head = doc.text().read(next.start..next.end.min(next.start + 4096))?;
            let to = next.start + indent_len(&head) as u64;
            if edits.last().is_some_and(|e| end < e.end) {
                continue;
            }
            let space = if to < next.end && end > doc.text().line_start(line)? { " " } else { "" };
            edits.push(Edit::new(end..to, space));
        }
    }
    edit_around(doc, sel, &edits)
}

/// Sorts the selected lines, or the whole document without a selection.
pub fn sort_lines(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    rearrange_lines(doc, sel, |text| {
        let mut lines = split_lines(text);
        if lines.is_sorted() {
            return None;
        }
        lines.sort();
        Some(lines)
    })
}

/// Sorts like `sort_lines`, but regardless of upper and lower case, and keeps
/// only the first of the lines that are then the same.
pub fn remove_duplicate_lines(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    rearrange_lines(doc, sel, |text| {
        // Changing the case adds and removes no line endings.
        let keys = convert_case(text, Case::Lower);
        let mut lines: Vec<_> = split_lines(&keys).into_iter().zip(split_lines(text)).collect();
        if lines.is_sorted_by(|a, b| a.0 < b.0) {
            return None;
        }
        // Equal lines keep their order, so the first one stays the first.
        lines.sort_by(|a, b| a.0.cmp(b.0));
        lines.dedup_by(|b, a| a.0 == b.0);
        Some(lines.into_iter().map(|l| l.1).collect())
    })
}

fn split_lines(text: &[u8]) -> Vec<&[u8]> {
    text.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l)).collect()
}

/// Replaces the selected lines, or all without a selection, by what `f` makes
/// of them. `f` returns `None` if they can stay as they are.
fn rearrange_lines(
    doc: &mut Document,
    sel: &mut Selection,
    f: impl FnOnce(&[u8]) -> Option<Vec<&[u8]>>,
) -> io::Result<()> {
    let mut lines = (0, doc.text().lines() - 1);
    if !sel.is_empty() || matches!(sel, Selection::Block(_)) {
        let ranges = selected_lines(doc, sel)?;
        lines = (ranges[0].0, ranges[ranges.len() - 1].1);
    } else if doc.text().line_start(lines.1)? == doc.text().len() && lines.1 > 0 {
        lines.1 -= 1; // keep the final line ending at the end
    }
    let r = doc.text().line_start(lines.0)?..doc.text().line_range(lines.1)?.end;
    if r.end - r.start > 256 << 20 {
        return Err(io::Error::other("too much text to sort"));
    }
    let text = doc.text().read(r.clone())?;
    let Some(lines) = f(&text) else { return Ok(()) };
    let sorted = lines.join(doc.eol.as_str().as_bytes());
    let end = r.start + sorted.len() as u64;
    doc.edit(&[Edit::new(r.clone(), sorted)], sel, EditKind::Other)?;
    *sel = Selection::caret(Caret::new(r.start, end));
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Case {
    Upper,
    Lower,
    /// The first letter of every word in upper case, the rest in lower case.
    Proper,
}

pub fn change_case(doc: &mut Document, sel: &mut Selection, case: Case) -> io::Result<()> {
    if let Selection::Block(b) = *sel {
        return block::change_case(doc, sel, b, case);
    }
    let Selection::Carets(carets, _) = &*sel else { unreachable!() };
    let mut edits = vec![];
    for c in carets {
        let r = if c.is_empty() { word_at(doc, c.head)? } else { c.start()..c.end() };
        let old = doc.text().read(r.clone())?;
        let new = convert_case(&old, case);
        if new != old {
            edits.push(Edit::new(r, new));
        }
    }
    edits.dedup();
    let text_selected = !sel.is_empty();
    if text_selected { edit_around(doc, sel, &edits) } else { replace_words(doc, sel, &edits) }
}

fn replace_words(doc: &mut Document, sel: &mut Selection, edits: &[Edit]) -> io::Result<()> {
    if edits.windows(2).any(|w| w[1].start < w[0].end) {
        return Ok(());
    }
    edit_around(doc, sel, edits)
}

pub(crate) fn convert_case(text: &[u8], case: Case) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for chunk in text.utf8_chunks() {
        let s = chunk.valid();
        let new = match case {
            Case::Upper => s.to_uppercase(),
            Case::Lower => s.to_lowercase(),
            Case::Proper => proper_case(s),
        };
        out.extend(new.into_bytes());
        out.extend_from_slice(chunk.invalid());
    }
    out
}

fn proper_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_word = false;
    // Lowercasing the whole text keeps rules that depend on neighbouring letters.
    let lower = s.to_lowercase();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if in_word || !c.is_alphanumeric() {
            out.push(c);
        } else {
            out.extend(c.to_uppercase());
        }
        // An apostrophe between letters belongs to the word: "don't", not "Don'T".
        let joins = matches!(c, '\'' | '’') && chars.peek().is_some_and(|n| n.is_alphanumeric());
        // Combining accents (U+0300 to U+036F) do not end a word either.
        let accent = ('\u{300}'..='\u{36f}').contains(&c);
        in_word = class(c) == 1 || (in_word && (joins || accent));
    }
    out
}

/// Positions of the bracket next to `at` and its partner.
pub fn matching_bracket(doc: &Document, at: u64) -> io::Result<Option<(u64, u64)>> {
    const PAIRS: [(u8, u8); 3] = [(b'(', b')'), (b'[', b']'), (b'{', b'}')];
    let text = doc.text();
    let from = at.saturating_sub(1);
    let near = text.read(from..at + 1)?;
    // Prefer the bracket after the caret, then the one before it.
    for (i, b) in near.iter().enumerate().rev() {
        let pos = from + i as u64;
        let mut depth = 0i64;
        let mut found = None;
        if let Some((open, close)) = PAIRS.iter().find(|p| p.0 == *b) {
            let mut here = pos;
            text.slices(pos..(pos + BRACKET_REACH).min(text.len()), &mut |s| {
                for i in memchr::memchr2_iter(*open, *close, s) {
                    depth += if s[i] == *open { 1 } else { -1 };
                    if depth == 0 {
                        found = Some(here + i as u64);
                        return false;
                    }
                }
                here += s.len() as u64;
                true
            })?;
        } else if let Some((open, close)) = PAIRS.iter().find(|p| p.1 == *b) {
            let mut end = pos + 1;
            let limit = end.saturating_sub(BRACKET_REACH);
            while end > limit && found.is_none() {
                let start = end.saturating_sub(16 * 1024).max(limit);
                let data = text.read(start..end)?;
                for i in memchr::memchr2_iter(*open, *close, &data).rev() {
                    depth += if data[i] == *close { 1 } else { -1 };
                    if depth == 0 {
                        found = Some(start + i as u64);
                        break;
                    }
                }
                end = start;
            }
        } else {
            continue;
        }
        return Ok(found.map(|f| (pos, f)));
    }
    Ok(None)
}

/// Text for the Tab key at a given column.
pub fn tab_text(doc: &Document, at: u64, spaces: bool) -> io::Result<String> {
    if !spaces {
        return Ok("\t".into());
    }
    let col = doc.col_of(at)?;
    Ok(" ".repeat((doc.tab_width - col % doc.tab_width) as usize))
}

/// Converts every line ending in the document.
pub fn convert_eol(doc: &mut Document, sel: &mut Selection) -> io::Result<()> {
    if doc.text().original().is_on_disk() {
        return Err(io::Error::other("line endings of very large files cannot be converted"));
    }
    let old = doc.text().read(0..doc.text().len())?;
    let want = doc.eol.as_str().as_bytes();
    let mut new = Vec::with_capacity(old.len() + count_newlines(&old) as usize);
    for (i, l) in old.split(|b| *b == b'\n').enumerate() {
        if i > 0 {
            new.truncate(new.len() - usize::from(new.ends_with(b"\r")));
            new.extend_from_slice(want);
        }
        new.extend_from_slice(l);
    }
    if new == old {
        return Ok(());
    }
    let at = sel.main().map_or(0, |c| c.head);
    let (line, col) = doc.place_of(at)?;
    doc.edit(&[Edit::new(0..old.len() as u64, new)], sel, EditKind::Other)?;
    *sel = Selection::caret(Caret::at(doc.at_col(line, col)?.0));
    Ok(())
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
