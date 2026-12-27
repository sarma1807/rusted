//! Layout and drawing of the visible rows.

use super::{EditorView, MARGIN, VisibleRow};
use crate::palette::Palette;
use editor_core::{
    cells::{self, LONG_LINE},
    document::Document,
    hidden,
    original::nonblocking,
    search::Cancel,
    selection::Selection,
    wrap::{LineRows, Row},
};
use editor_syntax::Style;
use gtk::{gdk::RGBA, graphene, pango, prelude::*, subclass::prelude::*};
use std::io;

pub(super) fn rect(x: f64, y: f64, w: f64, h: f64) -> graphene::Rect {
    graphene::Rect::new(x as f32, y as f32, w as f32, h as f32)
}

impl VisibleRow {
    pub(super) fn start(&self) -> u64 {
        self.spots[0].0
    }

    pub(super) fn end(&self) -> u64 {
        self.spots[self.spots.len() - 1].0
    }

    /// Column of an offset, clamped to the visible part of the row.
    pub(super) fn col(&self, offset: u64) -> u64 {
        let i = self.spots.partition_point(|s| s.0 < offset);
        self.spots[i.min(self.spots.len() - 1)].1
    }

    /// Columns of the character at an offset; one column at the end of a row.
    fn cell(&self, offset: u64) -> (u64, u64) {
        let col = self.col(offset);
        let next = self.spots.iter().map(|s| s.1).find(|c| *c > col);
        (col, next.unwrap_or(col + 1))
    }

    fn has_caret(&self, offset: u64) -> bool {
        (self.start()..self.end()).contains(&offset) || (self.ends_line && offset == self.end())
    }
}

impl EditorView {
    /// Finds the rows on screen. Returns false if some text is still being
    /// loaded; the view is drawn again when it arrives.
    fn lay_out(&self) -> bool {
        let doc = self.document();
        let doc = doc.borrow();
        let mut rows = vec![];
        let result = nonblocking(|| self.collect_rows(&doc, &mut rows));
        let m = self.metrics();
        let widest = rows
            .iter()
            .map(|r| (r.spots[r.spots.len() - 1].1 - r.base) as f64 * m.width)
            .fold(0.0, f64::max);
        let imp = self.imp();
        if !imp.wrap.get() && widest + 4.0 * m.width > imp.widest.get() {
            imp.widest.set(widest + 4.0 * m.width);
        }
        let _ = nonblocking(|| self.highlight(&mut rows));
        imp.rows.replace(rows);
        !matches!(result, Err(e) if e.kind() == io::ErrorKind::WouldBlock)
    }

    fn collect_rows(&self, doc: &Document, rows: &mut Vec<VisibleRow>) -> io::Result<()> {
        let imp = self.imp();
        let m = self.metrics();
        let wrap = self.wrap_cols();
        let wanted = ((f64::from(self.height()) + imp.top_offset.get()) / m.height).ceil() as usize;
        let first_col = (imp.left.get() / m.width) as u64;
        let cols = (self.text_width() / m.width) as u64 + 3;
        let text = doc.text();
        let Row { mut line, mut part } = imp.top.get();
        while rows.len() < wanted && line < text.lines() {
            let range = text.line_range(line)?;
            if wrap.is_none() {
                let long = range.end - range.start > LONG_LINE;
                let (start, end) = if long {
                    let start = doc.char_boundary((range.start + first_col).min(range.end))?;
                    (start, range.end.min(start + cols * 4))
                } else {
                    (range.start, range.end)
                };
                let data = text.read(start..end)?;
                let col = if long { start - range.start } else { 0 };
                let last = first_col + cols;
                let row = visible_row(data, start, col, doc.tab_width, (first_col, last));
                let ends = row.0.last().unwrap().0 == range.end;
                rows.push(VisibleRow {
                    row: Row { line, part: 0 },
                    base: 0,
                    spots: row.0,
                    text: row.1,
                    styles: vec![],
                    ends_line: ends,
                });
            } else {
                let parts = LineRows::new(doc, line, wrap)?;
                let count = parts.count();
                part = part.min(count - 1);
                while part < count && rows.len() < wanted {
                    let start = parts.start(doc, part)?;
                    let end = if part + 1 < count {
                        parts.start(doc, part + 1)?.offset
                    } else {
                        range.end
                    };
                    let data = text.read(start.offset..end)?;
                    let all = (0, u64::MAX);
                    let row = visible_row(data, start.offset, start.col, doc.tab_width, all);
                    rows.push(VisibleRow {
                        row: Row { line, part },
                        base: start.col,
                        spots: row.0,
                        text: row.1,
                        styles: vec![],
                        ends_line: part + 1 == count,
                    });
                    part += 1;
                }
                part = 0;
            }
            line += 1;
        }
        Ok(())
    }

    pub(super) fn row_y(&self, index: usize) -> f64 {
        index as f64 * self.metrics().height - self.imp().top_offset.get()
    }

    pub(super) fn col_x(&self, row: &VisibleRow, col: u64) -> f64 {
        self.text_x() - self.imp().left.get()
            + (col as f64 - row.base as f64) * self.metrics().width
    }

    pub(super) fn draw(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let palette = imp.palette.borrow();
        let (width, height) = (f64::from(self.width()), f64::from(self.height()));
        snapshot.append_color(&palette.background, &rect(0.0, 0.0, width, height));
        self.lay_out();
        let m = self.metrics();
        let rows = imp.rows.borrow();
        let focused = self.has_focus();
        snapshot.push_clip(&rect(0.0, 0.0, width, height));

        let sel = imp.selection.borrow();
        let caret_line = match &*sel {
            Selection::Block(b) => Some(b.head.0),
            Selection::Carets(..) => {
                let head = sel.main().unwrap().head;
                rows.iter().find(|r| r.has_caret(head)).map(|r| r.row.line)
            }
        };
        if imp.highlight_line.get() && sel.is_empty() {
            for (i, _) in rows.iter().enumerate().filter(|(_, r)| Some(r.row.line) == caret_line) {
                let area = rect(0.0, self.row_y(i), width, m.height);
                snapshot.append_color(&palette.current_line, &area);
            }
        }

        self.draw_diff_lines(snapshot, &rows, &palette);

        let text_x = self.text_x();
        let (_, sign, right) = self.diff_space(m);
        snapshot.push_clip(&rect(text_x - 2.0, 0.0, width - right - text_x + 2.0, height));
        self.draw_matches(snapshot, &rows, &sel, &palette);
        self.draw_selection(snapshot, &rows, &sel, &palette, focused);
        let layout = imp.layout.borrow().as_ref().unwrap().0.clone();
        for (i, row) in rows.iter().enumerate() {
            if let Some((a, b)) = imp.brackets.get() {
                for at in [a, b] {
                    if row.start() <= at && at < row.end() {
                        let x = self.col_x(row, row.col(at));
                        let area = rect(x, self.row_y(i), m.width, m.height);
                        snapshot.append_color(&palette.bracket, &area);
                    }
                }
            }
            self.draw_text(snapshot, &layout, row, self.row_y(i), &palette);
        }
        if imp.show_hidden.get() {
            self.draw_hidden(snapshot, &layout, &rows, &palette);
        }
        if focused && imp.caret_shown.get() {
            self.draw_carets(snapshot, &rows, &sel, &palette);
        }
        self.draw_preedit(snapshot, &layout, &rows, &sel, &palette);
        snapshot.pop();

        if imp.line_numbers.get() {
            for (i, row) in rows.iter().enumerate().filter(|(_, r)| r.row.part == 0) {
                layout.set_attributes(None);
                layout.set_text(&(row.row.line + 1).to_string());
                let w = f64::from(layout.pixel_size().0);
                let current = Some(row.row.line) == caret_line;
                let color = if current { palette.current_line_number } else { palette.line_number };
                self.put_layout(
                    snapshot,
                    &layout,
                    text_x - MARGIN - sign - w,
                    self.row_y(i),
                    &color,
                );
            }
        }
        self.draw_diff_signs(snapshot, &layout, &rows, &palette);
        snapshot.pop();
    }

    pub(super) fn put_layout(
        &self,
        s: &gtk::Snapshot,
        l: &pango::Layout,
        x: f64,
        y: f64,
        color: &RGBA,
    ) {
        s.save();
        s.translate(&graphene::Point::new(x as f32, y as f32));
        s.append_layout(l, color);
        s.restore();
    }

    fn draw_selection(
        &self,
        snapshot: &gtk::Snapshot,
        rows: &[VisibleRow],
        sel: &Selection,
        palette: &Palette,
        focused: bool,
    ) {
        let m = self.metrics();
        let color = if focused { &palette.selection } else { &palette.selection_unfocused };
        if self.imp().matcher.borrow().is_some() && !focused {
            // The current match is marked already.
            return;
        }
        for (i, row) in rows.iter().enumerate() {
            let fill = |from: u64, to: u64, extra: f64| {
                let (a, b) = (self.col_x(row, from), self.col_x(row, to) + extra);
                if b > a {
                    snapshot.append_color(color, &rect(a, self.row_y(i), b - a, m.height));
                }
            };
            match sel {
                Selection::Block(b) => {
                    let ((l0, l1), (c0, c1)) = (b.lines(), b.cols());
                    if (l0..=l1).contains(&row.row.line) {
                        let end =
                            if row.ends_line { u64::MAX } else { row.spots.last().unwrap().1 };
                        fill(c0.max(row.base), c1.min(end).max(row.base), 0.0);
                    }
                }
                Selection::Carets(carets, _) => {
                    // The line ending is shown as half a character.
                    let first = carets.partition_point(|c| c.end() <= row.start());
                    for c in &carets[first..] {
                        if c.start() > row.end() {
                            break;
                        }
                        let past_end = c.end() > row.end() && row.ends_line;
                        let extra =
                            if past_end && c.start() <= row.end() { m.width / 2.0 } else { 0.0 };
                        fill(row.col(c.start().max(row.start())), row.col(c.end()), extra);
                    }
                }
            }
        }
    }

    /// Draws a row on the character grid. Plain characters are drawn in one
    /// go; wide and unusual ones each at their own place, since a fallback
    /// font may not have the expected width.
    fn draw_text(
        &self,
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        row: &VisibleRow,
        y: f64,
        palette: &Palette,
    ) {
        let mut run = Run::default();
        let mut styles = row.styles.iter().peekable();
        let flush = |run: &mut Run| {
            if !run.text.trim_end().is_empty() {
                layout.set_attributes(Some(&run.colors(palette)));
                layout.set_text(&run.text);
                self.put_layout(snapshot, layout, self.col_x(row, run.col), y, &palette.text);
                layout.set_attributes(None);
            }
            run.text.clear();
            run.styles.clear();
        };
        for pair in row.spots.windows(2) {
            let (from, to) = (pair[0].0 - row.start(), pair[1].0 - row.start());
            let bytes = &row.text[from as usize..to as usize];
            let (col, width) = (pair[0].1, pair[1].1 - pair[0].1);
            while styles.next_if(|s| s.0 <= pair[0].0).is_some() {}
            let style = styles.peek().map_or(Style::Text, |s| s.1);
            if run.text.is_empty() {
                run.col = col;
            }
            match bytes {
                [b'\t'] => run.text.extend(std::iter::repeat_n(' ', width as usize)),
                [b @ b' '..=b'~'] => run.push(*b as char, style),
                [b @ (0..=31 | 127)] => {
                    // Control characters are shown as symbols, or by
                    // `draw_hidden` with their codes.
                    flush(&mut run);
                    if self.imp().show_hidden.get() {
                        continue;
                    }
                    let symbol = if *b == 127 { 0x2421 } else { 0x2400 + u32::from(*b) };
                    layout.set_text(&char::from_u32(symbol).unwrap().to_string());
                    let x = self.col_x(row, col);
                    self.put_layout(snapshot, layout, x, y, &palette.line_number);
                }
                _ => {
                    let text = String::from_utf8_lossy(bytes);
                    let mut chars = text.chars();
                    let first = chars.next().unwrap_or(' ');
                    let common = ('\u{a0}'..'\u{500}').contains(&first) && chars.next().is_none();
                    let marked = self.imp().show_hidden.get() && hidden::name(first).is_some();
                    if marked {
                        // Its mark takes the whole place; see `draw_hidden`.
                        flush(&mut run);
                    } else if common && width == 1 && first != '\u{ad}' {
                        run.push(first, style);
                    } else {
                        flush(&mut run);
                        layout.set_text(&text);
                        let x = self.col_x(row, col);
                        self.put_layout(snapshot, layout, x, y, &palette.token(style));
                    }
                }
            }
        }
        flush(&mut run);
    }

    /// Marks spaces, tabs, line ends and characters that cannot be seen. Each
    /// mark stays within the place of its character, so nothing moves.
    fn draw_hidden(
        &self,
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        rows: &[VisibleRow],
        palette: &Palette,
    ) {
        let m = self.metrics();
        let doc = self.document();
        let doc = doc.borrow();
        let faint = palette.line_number.with_alpha(0.7);
        let strong = palette.token(Style::Escape);
        let dot = (m.width / 5.0).round().max(2.0);
        let (mut tabs, mut ends) = (vec![], [vec![], vec![]]);
        for (i, row) in rows.iter().enumerate() {
            let y = self.row_y(i);
            for pair in row.spots.windows(2) {
                let (from, to) = (pair[0].0 - row.start(), pair[1].0 - row.start());
                let x = self.col_x(row, pair[0].1);
                match &row.text[from as usize..to as usize] {
                    b" " => {
                        let (x, y) = (x + (m.width - dot) / 2.0, y + (m.height - dot) / 2.0);
                        snapshot.append_color(&faint, &rect(x.round(), y.round(), dot, dot));
                    }
                    b"\t" => tabs.push((x, y)),
                    [b'!'..=b'~'] => {}
                    bytes => {
                        let text = String::from_utf8_lossy(bytes);
                        let Some(c) = hidden::find(&text) else { continue };
                        let area = rect(x, y, (pair[1].1 - pair[0].1) as f64 * m.width, m.height);
                        snapshot.append_color(&strong.with_alpha(0.25), &area);
                        // A letter with a hidden character attached stays readable.
                        if text.starts_with(c) {
                            self.draw_code(snapshot, layout, c, &area, &strong);
                        }
                    }
                }
            }
            if row.ends_line && row.row.line + 1 < doc.text().lines() {
                let end = row.end();
                let next = nonblocking(|| doc.text().byte(end));
                let windows = matches!(next, Ok(Some(b'\r')));
                let x = self.col_x(row, row.spots[row.spots.len() - 1].1);
                ends[usize::from(windows)].push((x, y));
            }
        }
        for (mark, places) in [("→", &tabs), ("↵", &ends[0]), ("␍↵", &ends[1])] {
            if !places.is_empty() {
                layout.set_text(mark);
                for (x, y) in places {
                    self.put_layout(snapshot, layout, *x, *y, &faint);
                }
            }
        }
    }

    /// The code of a character in two lines of small digits.
    fn draw_code(
        &self,
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        c: char,
        area: &graphene::Rect,
        color: &RGBA,
    ) {
        let m = self.metrics();
        let code = format!("{:04X}", u32::from(c));
        let (upper, lower) = code.split_at(code.len() / 2);
        let scale = 0.92 / lower.len() as f64;
        let small = pango::AttrList::new();
        small.insert(pango::AttrFloat::new_scale(scale));
        layout.set_attributes(Some(&small));
        for (digits, from_middle) in [(upper, -1.0), (lower, 0.0)] {
            layout.set_text(digits);
            let (_, size) = layout.pixel_extents();
            let x = f64::from(area.x()) + (f64::from(area.width()) - f64::from(size.width())) / 2.0;
            let middle = f64::from(area.y()) + m.height / 2.0;
            let y = middle + from_middle * f64::from(size.height());
            self.put_layout(snapshot, layout, x, y, color);
        }
        layout.set_attributes(None);
    }

    /// Marks what the search finds in the visible text.
    fn draw_matches(
        &self,
        snapshot: &gtk::Snapshot,
        rows: &[VisibleRow],
        sel: &Selection,
        palette: &Palette,
    ) {
        let matcher = self.imp().matcher.borrow();
        let Some(matcher) = &*matcher else { return };
        let doc = self.document();
        let doc = doc.borrow();
        let main = sel.main().map(|c| c.start()..c.end());
        let m = self.metrics();
        let mut first = 0;
        while first < rows.len() {
            // Rows that follow each other closely are searched together; long
            // lines may be visible only in part.
            let mut last = first;
            while last + 1 < rows.len() && rows[last + 1].start() - rows[last].end() < 4096 {
                last += 1;
            }
            let part = &rows[first..=last];
            let range = part[0].start()..part[part.len() - 1].end() + 1;
            let mut mark = |found: std::ops::Range<u64>| {
                let current = main.as_ref() == Some(&found);
                let color = if current { &palette.current_match } else { &palette.search_match };
                let from = part.partition_point(|r| r.end() < found.start);
                for (i, row) in part.iter().enumerate().skip(from) {
                    if row.start() >= found.end {
                        break;
                    }
                    let a = self.col_x(row, row.col(found.start.max(row.start())));
                    let b = self.col_x(row, row.col(found.end));
                    let area = rect(a, self.row_y(first + i), b - a, m.height);
                    snapshot.append_color(color, &area);
                }
                true
            };
            let _ =
                nonblocking(|| matcher.matches(doc.text(), range, &Cancel::new(false), &mut mark));
            first = last + 1;
        }
    }

    fn draw_carets(
        &self,
        snapshot: &gtk::Snapshot,
        rows: &[VisibleRow],
        sel: &Selection,
        palette: &Palette,
    ) {
        let m = self.metrics();
        for (i, row) in rows.iter().enumerate() {
            let caret = |col: u64| {
                let x = (self.col_x(row, col) - 1.0).round();
                snapshot.append_color(&palette.caret, &rect(x, self.row_y(i), 2.0, m.height));
            };
            match sel {
                Selection::Block(b) => {
                    let ((l0, l1), col) = (b.lines(), b.head.1);
                    let end = if row.ends_line { u64::MAX } else { row.spots.last().unwrap().1 };
                    if (l0..=l1).contains(&row.row.line) && (row.base..end).contains(&col) {
                        caret(col);
                    }
                }
                Selection::Carets(carets, _) => {
                    let first = carets.partition_point(|c| c.end() < row.start());
                    for c in carets[first..].iter().take_while(|c| c.start() <= row.end()) {
                        if !row.has_caret(c.head) {
                            continue;
                        }
                        // Typing replaces a selection as a whole, in any mode.
                        if self.imp().overwrite.get() && c.is_empty() {
                            let (from, to) = row.cell(c.head);
                            let x = self.col_x(row, from);
                            let area = rect(x, self.row_y(i), self.col_x(row, to) - x, m.height);
                            snapshot.append_color(&palette.caret.with_alpha(0.5), &area);
                        } else {
                            caret(row.col(c.head));
                        }
                    }
                }
            }
        }
    }

    /// Text being composed by an input method, shown at the main caret.
    fn draw_preedit(
        &self,
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        rows: &[VisibleRow],
        sel: &Selection,
        palette: &Palette,
    ) {
        let Some((x, y)) = self.caret_position(rows, sel) else { return };
        let m = self.metrics();
        self.imp().im.set_cursor_location(&gtk::gdk::Rectangle::new(
            x as i32,
            y as i32,
            1,
            m.height as i32,
        ));
        let preedit = self.imp().preedit.borrow();
        if preedit.is_empty() {
            return;
        }
        layout.set_attributes(None);
        layout.set_text(&preedit);
        let w = f64::from(layout.pixel_size().0);
        snapshot.append_color(&palette.background, &rect(x, y, w, m.height));
        self.put_layout(snapshot, layout, x, y, &palette.text);
        snapshot.append_color(&palette.text, &rect(x, y + m.height - 2.0, w, 1.0));
    }

    fn caret_position(&self, rows: &[VisibleRow], sel: &Selection) -> Option<(f64, f64)> {
        match sel {
            Selection::Block(b) => {
                let i = rows.iter().position(|r| r.row.line == b.head.0)?;
                Some((self.col_x(&rows[i], b.head.1), self.row_y(i)))
            }
            Selection::Carets(..) => {
                let head = sel.main()?.head;
                let i = rows.iter().position(|r| r.has_caret(head))?;
                Some((self.col_x(&rows[i], rows[i].col(head)), self.row_y(i)))
            }
        }
    }
}

/// Characters drawn together, with their colours.
#[derive(Default)]
struct Run {
    text: String,
    col: u64,
    /// Style of each part, with its first byte.
    styles: Vec<(u32, Style)>,
}

impl Run {
    fn push(&mut self, c: char, style: Style) {
        if self.styles.last().map_or(Style::Text, |s| s.1) != style {
            self.styles.push((self.text.len() as u32, style));
        }
        self.text.push(c);
    }

    fn colors(&self, palette: &Palette) -> pango::AttrList {
        let list = pango::AttrList::new();
        for (i, (start, style)) in self.styles.iter().enumerate() {
            if *style == Style::Text {
                continue;
            }
            let c = palette.token(*style);
            let part = |v: f32| (v * 65535.0) as u16;
            let mut a =
                pango::AttrColor::new_foreground(part(c.red()), part(c.green()), part(c.blue()));
            a.set_start_index(*start);
            a.set_end_index(self.styles.get(i + 1).map_or(self.text.len() as u32, |s| s.0));
            list.insert(a);
        }
        list
    }
}

/// Keeps the characters between two columns, with their positions.
fn visible_row(
    data: Vec<u8>,
    start: u64,
    col: u64,
    tab: u64,
    (first, last): (u64, u64),
) -> (Vec<(u64, u64)>, Vec<u8>) {
    let mut spots = Vec::with_capacity(data.len().min(512) + 1);
    let (mut end, mut from) = ((0, col), None);
    cells::walk(&data, col, tab, |c| {
        end = (c.end, c.col + c.width);
        if c.col + c.width > first {
            from.get_or_insert(c.start);
            spots.push((start + c.start as u64, c.col));
        }
        c.col + c.width < last
    });
    spots.push((start + end.0 as u64, end.1));
    let text = data[from.unwrap_or(end.0)..end.0].to_vec();
    (spots, text)
}
