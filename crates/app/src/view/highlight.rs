//! Colours for the visible lines. Only the state at every 64th line is
//! remembered; tokens are found again whenever a line is drawn.

use super::{EditorView, VisibleRow};
use editor_core::{document::Document, original::nonblocking, text::Text};
use editor_syntax::{Grammar, Lexer, START, StateId, Token};
use gtk::{glib, prelude::*, subclass::prelude::*};
use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};

const STEP: u64 = 64;
/// Lines that may be read while drawing.
const AT_ONCE: u64 = 1024;
/// Where to start when the state is not known: this far above the view.
const GUESS: u64 = 200;
/// Beginning of a line that is read; the rest gets no colours.
const LONGEST: usize = 16 << 10;
/// Lines together longer than this are read one by one.
const MANY: u64 = 1 << 20;
/// Text read in the background to find a state. Beyond this, the guess stays.
const FARTHEST: u64 = 64 << 20;
/// Longest uninterrupted work in the background.
const SLICE: Duration = Duration::from_millis(4);

pub struct Highlighter {
    lexer: Lexer,
    /// The state before line 0, 64, 128...
    states: Vec<StateId>,
    /// Smallest offset changed since the states were found.
    changed: Option<u64>,
}

impl Highlighter {
    pub fn new(grammar: Arc<Grammar>) -> Self {
        Self { lexer: Lexer::new(grammar), states: vec![START], changed: None }
    }

    /// The document was replaced.
    pub fn forget(&mut self) {
        self.states.truncate(1);
        self.changed = None;
    }

    /// Drops what is out of date since the last edit.
    fn update(&mut self, doc: &Document) -> io::Result<()> {
        if let Some(from) = doc.take_changed_from() {
            self.changed = Some(self.changed.map_or(from, |c| c.min(from)));
        }
        if let Some(from) = self.changed {
            let line = doc.text().line_of(from.min(doc.text().len()))?;
            self.states.truncate((line / STEP) as usize + 1);
            self.changed = None;
        }
        Ok(())
    }

    /// Reads the lines from `line`, where `state` holds, up to `last`.
    fn read(
        &mut self,
        doc: &Document,
        line: u64,
        mut state: StateId,
        exact: bool,
        last: u64,
        f: &mut dyn FnMut(u64, u64, &[Token]),
    ) -> io::Result<()> {
        let mut tokens = vec![];
        for_short_lines(doc.text(), line, last, &mut |line, start, data| {
            if exact && line % STEP == 0 && (line / STEP) as usize == self.states.len() {
                self.states.push(state);
            }
            state = self.lexer.line(state, data, &mut tokens);
            f(line, start, &tokens);
        })
    }

    /// Passes the tokens of the lines `first` to `last` to `f`. Returns
    /// false if they are only a guess.
    fn visible(
        &mut self,
        doc: &Document,
        first: u64,
        last: u64,
        f: &mut dyn FnMut(u64, u64, &[Token]),
    ) -> io::Result<bool> {
        let known = (first / STEP).min(self.states.len() as u64 - 1);
        let exact = first - known * STEP <= AT_ONCE;
        let (from, state) = if exact {
            (known * STEP, self.states[known as usize])
        } else {
            (first.saturating_sub(GUESS), START)
        };
        self.read(doc, from, state, exact, last, &mut |line, start, tokens| {
            if line >= first {
                f(line, start, tokens);
            }
        })?;
        Ok(exact)
    }

    /// Reads on towards `line` for a moment. Returns true when done.
    fn catch_up(&mut self, doc: &Document, line: u64) -> io::Result<bool> {
        self.update(doc)?;
        let end = Instant::now() + SLICE;
        while (self.states.len() as u64) <= line / STEP {
            let known = self.states.len() as u64 - 1;
            let state = self.states[known as usize];
            // The first line of the next step stores its state.
            self.read(doc, known * STEP, state, true, (known + 1) * STEP, &mut |_, _, _| {})?;
            if self.states.len() as u64 == known + 1 {
                return Ok(true); // The document ends here.
            }
            if Instant::now() > end {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether catching up to `line` is worth the work.
    fn is_near(&self, doc: &Document, line: u64) -> io::Result<bool> {
        let known = (self.states.len() as u64 - 1) * STEP;
        Ok(doc.text().line_start(line)? - doc.text().line_start(known)? <= FARTHEST)
    }
}

/// Calls `f` for each line with its start and at most its first `LONGEST`
/// bytes, without reading the rest of very long lines.
fn for_short_lines(
    text: &Text,
    first: u64,
    last: u64,
    f: &mut dyn FnMut(u64, u64, &[u8]),
) -> io::Result<()> {
    let last = last.min(text.lines() - 1);
    let from = text.line_start(first)?;
    let to = text.line_range(last)?.end;
    let clean = |d: &'_ [u8]| -> usize { d.strip_suffix(b"\r").unwrap_or(d).len().min(LONGEST) };
    if to - from <= MANY {
        let data = text.read(from..to)?;
        let mut start = 0;
        for line in first..=last {
            let end = memchr::memchr(b'\n', &data[start..]).map_or(data.len(), |p| start + p);
            let content = &data[start..end];
            f(line, from + start as u64, &content[..clean(content)]);
            start = (end + 1).min(data.len());
        }
        return Ok(());
    }
    for line in first..=last {
        let r = text.line_range(line)?;
        let content = text.read(r.start..r.end.min(r.start + LONGEST as u64))?;
        f(line, r.start, &content);
    }
    Ok(())
}

impl EditorView {
    /// Fills in the styles of the visible rows.
    pub(super) fn highlight(&self, rows: &mut [VisibleRow]) -> io::Result<()> {
        let mut highlighter = self.imp().highlighter.borrow_mut();
        let Some(h) = &mut *highlighter else { return Ok(()) };
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return Ok(()) };
        let (first, last) = (first.row.line, last.row.line);
        let doc = self.document();
        let doc = doc.borrow();
        h.update(&doc)?;
        let mut next = 0;
        let exact = h.visible(&doc, first, last, &mut |line, start, tokens| {
            while next < rows.len() && rows[next].row.line <= line {
                let row = &mut rows[next];
                next += 1;
                if row.row.line == line {
                    let ends = tokens.iter().map(|t| (start + u64::from(t.end), t.style));
                    let (from, to) = (row.start(), row.end());
                    let mut done = false;
                    row.styles = ends
                        .skip_while(|t| t.0 <= from)
                        .take_while(|t| !std::mem::replace(&mut done, t.0 >= to))
                        .collect();
                }
            }
        })?;
        if !exact && !self.imp().catching_up.get() && h.is_near(&doc, first)? {
            self.catch_up();
        }
        Ok(())
    }

    fn catch_up(&self) {
        self.imp().catching_up.set(true);
        let weak = self.downgrade();
        glib::idle_add_local_full(glib::Priority::LOW, move || {
            let Some(view) = weak.upgrade() else { return glib::ControlFlow::Break };
            let imp = view.imp();
            let result = match &mut *imp.highlighter.borrow_mut() {
                Some(h) => {
                    nonblocking(|| h.catch_up(&view.document().borrow(), imp.top.get().line))
                }
                None => Ok(true),
            };
            match result {
                Ok(false) => glib::ControlFlow::Continue,
                // Text that is still being loaded causes another drawing,
                // which starts this again.
                r => {
                    imp.catching_up.set(false);
                    if r.is_ok() {
                        view.queue_draw();
                    }
                    glib::ControlFlow::Break
                }
            }
        });
    }
}
