//! Marks of a comparison with the files in the columns next to this one:
//! coloured lines, a sign beside the line number, and buttons for one line.

use super::{EditorView, MARGIN, Metrics, VisibleRow, draw::rect};
use crate::palette::Palette;
use editor_core::original::nonblocking;
use gtk::{glib, pango, prelude::*, subclass::prelude::*};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// Clicks this close to the edge of a column move the divider instead.
const EDGE: f64 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffAction {
    CopyLeft,
    CopyRight,
    Delete,
}

impl DiffAction {
    const ALL: [Self; 3] = [Self::CopyLeft, Self::CopyRight, Self::Delete];

    /// From the value that the `diff-action` signal carries.
    pub fn from_signal(value: i32) -> Self {
        Self::ALL[value as usize]
    }
}

#[derive(Default)]
pub struct LineMark {
    /// A file next to this one does not have the line.
    pub extra: bool,
    /// Bytes of the line that differ from its counterpart.
    pub part: Option<Range<usize>>,
    /// It differs from the file on the left, or on the right.
    pub left: bool,
    pub right: bool,
}

#[derive(Default)]
pub struct DiffMarks {
    pub lines: BTreeMap<u64, LineMark>,
    /// A file next to this one has more lines before these.
    pub gaps: BTreeSet<u64>,
    /// Whether there is a file on the left, and on the right.
    pub left: bool,
    pub right: bool,
}

impl EditorView {
    pub fn set_diff(&self, marks: Option<DiffMarks>) {
        if marks.is_none() && self.imp().diff.borrow().is_none() {
            return;
        }
        self.imp().diff.replace(marks);
        self.hover_diff(None);
        self.sync_scrollbars();
        self.queue_draw();
    }

    /// Space for the buttons on the left, the sign, and the button on the right.
    pub(super) fn diff_space(&self, m: Metrics) -> (f64, f64, f64) {
        match &*self.imp().diff.borrow() {
            Some(d) => {
                let button = m.width * 2.0;
                let left = if d.left { button * 2.0 } else { button };
                (EDGE + left, m.width * 1.5, if d.right { button } else { 0.0 })
            }
            None => (0.0, 0.0, 0.0),
        }
    }

    /// The buttons of a line, with their places from the left edge.
    fn diff_buttons(&self, mark: &LineMark, m: Metrics) -> Vec<(DiffAction, &'static str, f64)> {
        let button = m.width * 2.0;
        let mut out = vec![];
        if mark.extra {
            out.push((DiffAction::Delete, "×", EDGE));
        }
        if mark.left {
            out.push((DiffAction::CopyLeft, "←", EDGE + button));
        }
        if mark.right {
            out.push((DiffAction::CopyRight, "→", f64::from(self.width()) - button));
        }
        out
    }

    pub(super) fn diff_button_at(&self, x: f64, y: f64) -> Option<(u64, DiffAction)> {
        let diff = self.imp().diff.borrow();
        let m = self.metrics();
        let index = ((y + self.imp().top_offset.get()) / m.height).floor();
        let rows = self.imp().rows.borrow();
        let row = rows.get(index as usize).filter(|r| index >= 0.0 && r.row.part == 0)?.row;
        let mark = diff.as_ref()?.lines.get(&row.line)?;
        let hit = |b: &(DiffAction, &str, f64)| (b.2..b.2 + m.width * 2.0).contains(&x);
        Some((row.line, self.diff_buttons(mark, m).into_iter().find(hit)?.0))
    }

    pub(super) fn diff_clicked(&self, (line, action): (u64, DiffAction)) {
        self.emit_by_name::<()>("diff-action", &[&line, &(action as i32)]);
    }

    fn hover_diff(&self, over: Option<(u64, DiffAction)>) {
        if self.imp().diff_hover.replace(over) != over {
            self.set_cursor_from_name(Some(if over.is_some() { "pointer" } else { "text" }));
            self.queue_draw();
        }
    }

    pub(super) fn set_up_diff(&self) {
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, x, y| view.hover_diff(view.diff_button_at(x, y))
        ));
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.hover_diff(None)
        ));
        self.add_controller(motion);
    }

    pub(super) fn draw_diff_lines(
        &self,
        snapshot: &gtk::Snapshot,
        rows: &[VisibleRow],
        palette: &Palette,
    ) {
        let diff = self.imp().diff.borrow();
        let Some(diff) = &*diff else { return };
        let (m, width) = (self.metrics(), f64::from(self.width()));
        let doc = self.document();
        let doc = doc.borrow();
        for (i, row) in rows.iter().enumerate() {
            let y = self.row_y(i);
            let Some(mark) = diff.lines.get(&row.row.line) else { continue };
            let color = if mark.extra { &palette.diff_extra } else { &palette.diff_changed };
            snapshot.append_color(color, &rect(0.0, y, width, m.height));
            let start = nonblocking(|| doc.text().line_start(row.row.line));
            if let (false, Some(part), Ok(start)) = (mark.extra, &mark.part, start) {
                let place = |at: usize| {
                    let at = (start + at as u64).clamp(row.start(), row.end());
                    self.col_x(row, row.col(at))
                };
                let (a, b) = (place(part.start).max(self.text_x()), place(part.end));
                if b > a {
                    snapshot.append_color(&palette.diff_part, &rect(a, y, b - a, m.height));
                }
            }
        }
    }

    pub(super) fn draw_diff_signs(
        &self,
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        rows: &[VisibleRow],
        palette: &Palette,
    ) {
        let diff = self.imp().diff.borrow();
        let Some(diff) = &*diff else { return };
        let (m, width) = (self.metrics(), f64::from(self.width()));
        let lines = self.document().borrow().text().lines();
        layout.set_attributes(None);
        for (i, row) in rows.iter().enumerate() {
            let y = self.row_y(i);
            let line = row.row.line;
            let gap = |y: f64| {
                snapshot.append_color(&palette.diff_missing, &rect(0.0, y, width, 2.0));
            };
            if row.row.part == 0 && diff.gaps.contains(&line) {
                gap(y);
            }
            if row.ends_line && line + 1 == lines && diff.gaps.contains(&lines) {
                gap(y + m.height - 2.0);
            }
            let Some(mark) = diff.lines.get(&line).filter(|_| row.row.part == 0) else { continue };
            layout.set_text(if mark.extra { "+" } else { "~" });
            let x = self.text_x() - MARGIN / 2.0 - m.width;
            self.put_layout(snapshot, layout, x, y, &palette.text);
            for (action, symbol, x) in self.diff_buttons(mark, m) {
                if self.imp().diff_hover.get() == Some((line, action)) {
                    let area = rect(x, y, m.width * 2.0, m.height);
                    snapshot.append_color(&palette.selection, &area);
                }
                layout.set_text(symbol);
                let inner = (m.width * 2.0 - f64::from(layout.pixel_size().0)) / 2.0;
                self.put_layout(snapshot, layout, x + inner, y, &palette.text);
            }
        }
    }
}
