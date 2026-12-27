//! Compares the files in the columns of the split view, each with the one
//! next to it, and copies single lines between them.

use crate::{
    files::blocking,
    properties::plural,
    tab::Tab,
    view::{DiffAction, DiffMarks, LineMark},
    window::Window,
};
use editor_core::{
    diff::{self, Comparison, Mark, Side},
    search::Cancel,
    selection::Selection,
    settings::COMPARE_MAX_BYTES,
};
use gtk::{glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ops::Range,
    rc::{Rc, Weak},
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

/// Wait this long after a change, so that quick typing is not slowed down.
const DELAY: Duration = Duration::from_millis(60);

struct Compared {
    /// The files from left to right, and which version of each was compared.
    columns: Vec<(Weak<Tab>, u64)>,
    /// One for each two neighbours. None if a file is too large.
    pairs: Vec<Option<Comparison>>,
}

#[derive(Default)]
pub struct Compare {
    on: Cell<bool>,
    /// Split view was off before, so it is turned off again afterwards.
    opened_split: Cell<bool>,
    result: RefCell<Option<Compared>>,
    timer: RefCell<Option<glib::SourceId>>,
    running: Cell<bool>,
    cancel: RefCell<Arc<Cancel>>,
    /// Commands that wait for a comparison of the newest text.
    commands: RefCell<VecDeque<&'static str>>,
    working: Cell<bool>,
    /// The other columns are being scrolled.
    following: Cell<bool>,
    /// The column that was scrolled last, if the others still have to follow.
    scrolled: RefCell<Option<Weak<Tab>>>,
    /// A line to put at the same height in all columns.
    align: Cell<Option<u64>>,
}

fn revision(tab: &Tab) -> u64 {
    tab.doc().borrow().revision()
}

/// Adds the marks of one comparison to a column.
fn add_marks(out: &mut DiffMarks, side: &Side, to_left: bool) {
    out.gaps.extend(side.gaps.iter().map(|l| *l as u64));
    for (line, mark) in &side.marks {
        let m: &mut LineMark = out.lines.entry(*line as u64).or_default();
        match mark {
            Mark::Extra { .. } => m.extra = true,
            Mark::Changed { part, .. } => {
                m.part = Some(match m.part.take() {
                    Some(p) => p.start.min(part.start)..p.end.max(part.end),
                    None => part.clone(),
                });
            }
        }
        if to_left {
            m.left = true;
        } else {
            m.right = true;
        }
    }
}

impl Window {
    pub fn comparing(&self) -> bool {
        self.compare.on.get()
    }

    pub fn toggle_compare(self: &Rc<Self>) {
        let c = &self.compare;
        if c.on.get() {
            let close = c.opened_split.get();
            self.end_compare();
            if close && self.split.is_on() {
                self.toggle_split();
            }
            return;
        }
        if self.tabs.borrow().len() < 2 {
            self.toast("Comparing needs at least 2 open files");
            self.sync_action_states();
            return;
        }
        c.opened_split.set(!self.split.is_on());
        if !self.split.is_on() {
            self.toggle_split();
        }
        c.on.set(true);
        self.sync_action_states();
        self.compare_columns();
    }

    /// Also called when split view ends.
    pub fn end_compare(&self) {
        let c = &self.compare;
        if !c.on.replace(false) {
            return;
        }
        c.cancel.borrow().store(true, Ordering::Relaxed);
        if let Some(t) = c.timer.take() {
            t.remove();
        }
        c.result.take();
        c.commands.borrow_mut().clear();
        c.following.set(true);
        self.tabs.borrow().iter().for_each(|t| t.view.set_diff(None));
        c.following.set(false);
        self.sync_action_states();
        self.update_status();
    }

    /// Call when the columns may show other files.
    pub fn compare_columns(self: &Rc<Self>) {
        if self.compare.on.get() && !self.is_compared() {
            for t in self.split.tabs() {
                self.leave_preview(&t);
            }
            self.compare_soon(Duration::ZERO);
        }
    }

    /// Call when the text of a tab changed.
    pub fn compare_changed(self: &Rc<Self>, tab: &Rc<Tab>) {
        if self.compare.on.get() && self.split.tabs().iter().any(|t| Rc::ptr_eq(t, tab)) {
            self.compare_soon(DELAY);
        }
    }

    fn compare_soon(self: &Rc<Self>, delay: Duration) {
        if let Some(t) = self.compare.timer.take() {
            t.remove();
        }
        let w = self.clone();
        let id = glib::timeout_add_local_once(delay, move || {
            w.compare.timer.take();
            glib::spawn_future_local(async move { w.compare_now().await });
        });
        self.compare.timer.replace(Some(id));
    }

    /// Whether the result belongs to the files on screen as they are now.
    fn is_compared(&self) -> bool {
        let result = self.compare.result.borrow();
        let tabs = self.split.tabs();
        result.as_ref().is_some_and(|r| {
            r.columns.len() == tabs.len()
                && r.columns.iter().zip(&tabs).all(|((weak, version), t)| {
                    std::ptr::eq(weak.as_ptr(), Rc::as_ptr(t)) && *version == revision(t)
                })
        })
    }

    async fn compare_now(self: &Rc<Self>) {
        let c = &self.compare;
        if c.running.replace(true) {
            // The run that has started looks for newer changes at its end.
            return;
        }
        while c.on.get() {
            let tabs = self.split.tabs();
            let columns: Vec<_> = tabs.iter().map(|t| (Rc::downgrade(t), revision(t))).collect();
            let texts: Vec<_> = tabs
                .iter()
                .map(|t| t.doc().borrow().text().clone())
                .map(|t| (t.len() <= COMPARE_MAX_BYTES).then_some(t))
                .collect();
            let cancel = Arc::new(Cancel::new(false));
            c.cancel.replace(cancel.clone());
            let pairs = blocking(move || {
                let read = |t: &Option<editor_core::text::Text>| {
                    t.as_ref().map(|t| t.read(0..t.len())).transpose()
                };
                let texts = texts.iter().map(read).collect::<std::io::Result<Vec<_>>>()?;
                let compare = |two: &[Option<Vec<u8>>]| {
                    diff::compare(two[0].as_ref()?, two[1].as_ref()?, &cancel)
                };
                std::io::Result::Ok(texts.windows(2).map(compare).collect::<Vec<_>>())
            })
            .await;
            if !c.on.get() {
                break;
            }
            let pairs = pairs.unwrap_or_else(|e| {
                self.toast(&format!("Comparing failed: {e}"));
                tabs.windows(2).map(|_| None).collect()
            });
            c.result.replace(Some(Compared { columns, pairs }));
            if self.is_compared() {
                self.show_comparison(&tabs);
                break;
            }
        }
        c.running.set(false);
    }

    fn show_comparison(self: &Rc<Self>, tabs: &[Rc<Tab>]) {
        let c = &self.compare;
        c.following.set(true);
        for t in self.tabs.borrow().iter() {
            let Some(i) = tabs.iter().position(|s| Rc::ptr_eq(s, t)) else {
                t.view.set_diff(None);
                continue;
            };
            let mut marks =
                DiffMarks { left: i > 0, right: i + 1 < tabs.len(), ..DiffMarks::default() };
            let result = c.result.borrow();
            let pairs = &result.as_ref().unwrap().pairs;
            if let Some(Some(p)) = i.checked_sub(1).map(|i| &pairs[i]) {
                add_marks(&mut marks, &p.b, true);
            }
            if let Some(Some(p)) = pairs.get(i) {
                add_marks(&mut marks, &p.a, false);
            }
            t.view.set_diff(Some(marks));
        }
        c.following.set(false);
        self.update_status();
        if let Some(t) = self.current() {
            self.columns_follow(&t);
        }
    }

    /// The result in words, for the column in use.
    pub fn compare_info(&self) -> Option<String> {
        let result = self.compare.result.borrow();
        let result = result.as_ref()?;
        let current = self.current()?;
        let i = result.columns.iter().position(|c| c.0.as_ptr() == Rc::as_ptr(&current))?;
        let pairs = &result.pairs[i.saturating_sub(1)..(i + 1).min(result.pairs.len())];
        let Some(pairs) = pairs.iter().map(Option::as_ref).collect::<Option<Vec<_>>>() else {
            return Some(format!("Not compared: over {} MB", COMPARE_MAX_BYTES >> 20));
        };
        let count: usize = pairs.iter().map(|p| p.hunks.len()).sum();
        Some(if count > 0 {
            let lines = pairs.iter().map(|p| p.lines()).sum();
            format!("{} in {}", plural(count, "difference"), plural(lines, "line"))
        } else if pairs.iter().any(|p| !p.same_bytes) {
            "Only the line endings differ".into()
        } else if result.columns.len() == 2 || pairs.len() == 2 {
            "Files are identical".into()
        } else {
            "Identical to the middle file".into()
        })
    }

    // ---- Commands ----

    /// Runs a command of the comparison once the newest text is compared.
    pub fn run_compare(self: &Rc<Self>, id: &'static str) {
        let c = &self.compare;
        if !c.on.get() {
            self.toast("Turn on Compare Files first");
            return;
        }
        c.commands.borrow_mut().push_back(id);
        if c.working.replace(true) {
            return;
        }
        let w = self.clone();
        glib::spawn_future_local(async move {
            let c = &w.compare;
            loop {
                while c.on.get() && !w.is_compared() {
                    w.compare_now().await;
                    if c.running.get() {
                        glib::timeout_future(Duration::from_millis(5)).await;
                    }
                }
                let next = c.commands.borrow_mut().pop_front();
                let (Some(id), Some(tab)) = (next, w.current()) else { break };
                match id {
                    "search.next-difference" => w.go_to_difference(&tab, true),
                    "search.previous-difference" => w.go_to_difference(&tab, false),
                    _ => {
                        let action = if id == "edit.copy-left" {
                            DiffAction::CopyLeft
                        } else {
                            DiffAction::CopyRight
                        };
                        w.diff_action(&tab, w.caret_line(&tab), action);
                    }
                }
            }
            c.working.set(false);
        });
    }

    fn caret_line(&self, tab: &Tab) -> u64 {
        match tab.view.selection() {
            Selection::Block(b) => b.head.0,
            Selection::Carets(c, main) => {
                tab.doc().borrow().text().line_of(c[main].head).unwrap_or(0)
            }
        }
    }

    /// Copies one line to the file next to it, or deletes it.
    pub fn diff_action(self: &Rc<Self>, tab: &Rc<Tab>, line: u64, action: DiffAction) {
        if !self.is_compared() {
            return;
        }
        let tabs = self.split.tabs();
        let Some(i) = tabs.iter().position(|t| Rc::ptr_eq(t, tab)) else { return };
        let line = line as usize;
        let target = match action {
            DiffAction::Delete => {
                tab.view.edit_in_place(|d, s| diff::delete_line(d, line, s));
                return self.compare_soon(Duration::ZERO);
            }
            DiffAction::CopyLeft => i.checked_sub(1),
            DiffAction::CopyRight => Some(i + 1).filter(|i| *i < tabs.len()),
        };
        let Some(target) = target else {
            return self.toast("There is no file on that side");
        };
        let mark = {
            let result = self.compare.result.borrow();
            let Some(pair) = &result.as_ref().unwrap().pairs[i.min(target)] else { return };
            let side = if target > i { &pair.a } else { &pair.b };
            side.mark(line).cloned()
        };
        let Some(mark) = mark else {
            return self.toast("This line is the same in both files");
        };
        let from = tab.doc().borrow().text().clone();
        tabs[target].view.edit_in_place(|d, s| diff::copy_line(&from, line, &mark, d, s));
        self.compare_soon(Duration::ZERO);
    }

    fn go_to_difference(self: &Rc<Self>, tab: &Rc<Tab>, forward: bool) {
        let place = tabs_index(&self.split.tabs(), tab);
        let Some(i) = place else { return };
        let last = tab.doc().borrow().text().lines() - 1;
        let mut starts: Vec<u64> = {
            let result = self.compare.result.borrow();
            let pairs = &result.as_ref().unwrap().pairs;
            let start = |r: &Range<usize>| (r.start as u64).min(last);
            let left = i.checked_sub(1).and_then(|i| pairs[i].as_ref());
            let right = pairs.get(i).and_then(Option::as_ref);
            let left = left.into_iter().flat_map(|p| p.hunks.iter().map(|h| start(&h.b)));
            left.chain(right.into_iter().flat_map(|p| p.hunks.iter().map(|h| start(&h.a))))
                .collect()
        };
        starts.sort_unstable();
        let line = self.caret_line(tab);
        // After the last difference comes the first one again.
        let to = if forward {
            starts.iter().find(|s| **s > line).or(starts.first())
        } else {
            starts.iter().rev().find(|s| **s < line).or(starts.last())
        };
        let Some(to) = to.copied() else {
            return self.toast("There are no differences");
        };
        let at = tab.doc().borrow().text().line_start(to);
        if let Ok(at) = at {
            tab.view.reveal(at, at);
            self.compare.align.set(Some(to));
            self.columns_follow(tab);
        }
    }

    // ---- Scrolling together ----

    /// Call when a column was scrolled. The others follow before the next
    /// frame, not at once, because the column may be changing its size.
    pub fn columns_follow(self: &Rc<Self>, tab: &Rc<Tab>) {
        let c = &self.compare;
        if !c.on.get() || c.following.get() {
            return;
        }
        if c.scrolled.replace(Some(Rc::downgrade(tab))).is_none() {
            let w = self.clone();
            glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
                w.follow_now();
                glib::ControlFlow::Break
            });
        }
    }

    fn follow_now(&self) {
        let c = &self.compare;
        let source = c.scrolled.take().and_then(|t| t.upgrade());
        let align = c.align.take();
        let tabs = self.split.tabs();
        let result = c.result.borrow();
        let (Some(source), Some(result)) = (source, &*result) else { return };
        let Some(i) = tabs_index(&tabs, &source) else { return };
        if result.pairs.len() + 1 != tabs.len() {
            return;
        }
        let from = source.view.vertical();
        let hidden = (from.upper() - from.page_size()).max(0.0);
        // Matching lines are put at the same height. Which line that is moves
        // from the top of the window at the start of the file to its bottom
        // at the end, so that all columns reach both ends.
        let part = if hidden > 0.0 { from.value() / hidden } else { 0.0 };
        let line = align.map_or(from.value() + part * from.page_size(), |l| l as f64);
        let height = line - from.value();
        c.following.set(true);
        for (j, tab) in tabs.iter().enumerate().filter(|(j, _)| *j != i) {
            let mut place = line;
            let steps: Vec<usize> = if j > i { (i..j).collect() } else { (j..i).rev().collect() };
            for p in steps {
                if let Some(pair) = &result.pairs[p] {
                    place = pair.map(place, j > i);
                }
            }
            let to = tab.view.vertical();
            let value = (place - height).clamp(0.0, (to.upper() - to.page_size()).max(0.0));
            if (value - to.value()).abs() > 0.05 {
                to.set_value(value);
            }
        }
        c.following.set(false);
    }
}

fn tabs_index(tabs: &[Rc<Tab>], tab: &Rc<Tab>) -> Option<usize> {
    tabs.iter().position(|t| Rc::ptr_eq(t, tab))
}
