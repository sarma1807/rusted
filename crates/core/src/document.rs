//! An open document: its text, undo history and line-ending style.

use crate::{
    cells::{self, LONG_LINE},
    original::Original,
    selection::Selection,
    text::{Edit, Text},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    io,
    time::{Duration, Instant},
};

/// Oldest undo steps are dropped beyond this many.
const MAX_UNDO: usize = 10_000;
/// A pause this long while typing starts a new undo step.
const TYPING_PAUSE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Eol {
    #[default]
    Lf,
    CrLf,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }

    /// The style most lines of `sample` use.
    pub fn detect(sample: &[u8]) -> Self {
        let crlf = memchr::memmem::find_iter(sample, b"\r\n").count() as u64;
        if crlf * 2 > crate::original::count_newlines(sample) { Self::CrLf } else { Self::Lf }
    }
}

/// Edits of the same kind in a row can share one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Erasing,
    Other,
}

struct Version {
    text: Text,
    revision: u64,
    selection: Selection,
    /// Where the change to or from this version starts.
    changed_from: u64,
}

struct Group {
    kind: EditKind,
    selection: Selection,
    time: Instant,
}

pub struct Document {
    text: Text,
    revision: u64,
    last_revision: u64,
    saved: u64,
    undo: Vec<Version>,
    redo: Vec<Version>,
    group: Option<Group>,
    changed_from: Cell<Option<u64>>,
    pub eol: Eol,
    pub tab_width: u64,
    pub read_only: bool,
}

impl Document {
    pub fn new(text: Text, eol: Eol) -> Self {
        Self {
            text,
            revision: 0,
            last_revision: 0,
            saved: 0,
            undo: vec![],
            redo: vec![],
            group: None,
            changed_from: Cell::new(None),
            eol,
            tab_width: 4,
            read_only: false,
        }
    }

    pub fn text(&self) -> &Text {
        &self.text
    }

    /// Changes with every edit; undo returns to the earlier number.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_modified(&self) -> bool {
        self.revision != self.saved
    }

    pub fn mark_saved(&mut self, revision: u64) {
        self.saved = revision;
        self.group = None;
    }

    /// Makes the document count as changed, whatever its content.
    pub fn mark_unsaved(&mut self) {
        self.saved = u64::MAX;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Smallest offset changed since the last call, for caches that depend
    /// on the text before them.
    pub fn take_changed_from(&self) -> Option<u64> {
        self.changed_from.take()
    }

    fn note_change(&mut self, from: u64) {
        let earlier = self.changed_from.get();
        self.changed_from.set(Some(earlier.map_or(from, |c| c.min(from))));
    }

    /// Applies sorted edits as part of one undo step. `before` is the
    /// selection to restore on undo.
    pub fn edit(&mut self, edits: &[Edit], before: &Selection, kind: EditKind) -> io::Result<()> {
        if self.read_only {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the document is read-only",
            ));
        }
        let Some(first) = edits.first() else { return Ok(()) };
        let from = first.start;
        let text = self.text.apply(edits)?;
        let old = std::mem::replace(&mut self.text, text);
        let continues = kind != EditKind::Other
            && self.group.as_ref().is_some_and(|g| {
                g.kind == kind && g.selection == *before && g.time.elapsed() < TYPING_PAUSE
            });
        if continues && let Some(step) = self.undo.last_mut() {
            step.changed_from = step.changed_from.min(from);
        } else {
            if self.undo.len() >= MAX_UNDO {
                self.undo.drain(..MAX_UNDO / 10);
            }
            self.undo.push(Version {
                text: old,
                revision: self.revision,
                selection: before.clone(),
                changed_from: from,
            });
        }
        self.redo.clear();
        self.last_revision += 1;
        self.revision = self.last_revision;
        self.group = None;
        self.note_change(from);
        Ok(())
    }

    /// Merges the last undo step into the one before it, for operations that
    /// need two edits.
    pub fn merge_last_step(&mut self) {
        if self.undo.len() >= 2 {
            let last = self.undo.pop().unwrap();
            let step = self.undo.last_mut().unwrap();
            step.changed_from = step.changed_from.min(last.changed_from);
        }
    }

    /// Lets the next edit of the same kind join this undo step, if it starts
    /// from `selection`.
    pub fn continue_group(&mut self, kind: EditKind, selection: &Selection) {
        if kind != EditKind::Other {
            self.group = Some(Group { kind, selection: selection.clone(), time: Instant::now() });
        }
    }

    pub fn undo(&mut self, selection: &mut Selection) -> bool {
        let (from, to) = (&mut self.undo, &mut self.redo);
        let changed = Self::step(from, to, &mut self.text, &mut self.revision, selection);
        self.stepped(changed)
    }

    pub fn redo(&mut self, selection: &mut Selection) -> bool {
        let (from, to) = (&mut self.redo, &mut self.undo);
        let changed = Self::step(from, to, &mut self.text, &mut self.revision, selection);
        self.stepped(changed)
    }

    fn stepped(&mut self, changed: Option<u64>) -> bool {
        if let Some(from) = changed {
            self.group = None;
            self.note_change(from);
        }
        changed.is_some()
    }

    fn step(
        from: &mut Vec<Version>,
        to: &mut Vec<Version>,
        text: &mut Text,
        revision: &mut u64,
        selection: &mut Selection,
    ) -> Option<u64> {
        let v = from.pop()?;
        to.push(Version {
            text: std::mem::replace(text, v.text),
            revision: std::mem::replace(revision, v.revision),
            selection: std::mem::replace(selection, v.selection),
            changed_from: v.changed_from,
        });
        Some(v.changed_from)
    }

    /// Replaces the text while a large file is still being indexed.
    pub fn grow(&mut self, original: &std::sync::Arc<Original>, skip: u64) -> io::Result<()> {
        debug_assert!(self.undo.is_empty() && self.redo.is_empty());
        let old = self.text.len();
        self.text = Text::new(original.clone(), skip)?;
        self.note_change(old);
        Ok(())
    }

    /// Line and screen column of `offset`.
    pub fn place_of(&self, offset: u64) -> io::Result<(u64, u64)> {
        let line = self.text.line_of(offset)?;
        let start = self.text.line_start(line)?;
        if offset - start > LONG_LINE {
            return Ok((line, offset - start));
        }
        Ok((line, cells::width(&self.text.read(start..offset)?, self.tab_width)))
    }

    /// Screen column of `offset`.
    pub fn col_of(&self, offset: u64) -> io::Result<u64> {
        Ok(self.place_of(offset)?.1)
    }

    /// Offset of the character boundary nearest to `col`, and its column.
    pub fn at_col(&self, line: u64, col: u64) -> io::Result<(u64, u64)> {
        let r = self.text.line_range(line)?;
        if r.end - r.start > LONG_LINE {
            let at = self.char_boundary((r.start + col).min(r.end))?;
            return Ok((at, at - r.start));
        }
        let (byte, col) = cells::at_col(&self.text.read(r.clone())?, self.tab_width, col);
        Ok((r.start + byte as u64, col))
    }

    /// Moves `offset` back to the start of the UTF-8 character it is in.
    pub fn char_boundary(&self, offset: u64) -> io::Result<u64> {
        let from = offset.saturating_sub(3);
        let bytes = self.text.read(from..offset + 1)?;
        let mut at = offset;
        while at > from && bytes.get((at - from) as usize).is_some_and(|b| b & 0xC0 == 0x80) {
            at -= 1;
        }
        Ok(at)
    }
}
