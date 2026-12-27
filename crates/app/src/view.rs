//! The text area. Lays out and draws only what is visible.

mod diff;
mod draw;
mod highlight;
mod input;

use crate::palette::Palette;
pub use diff::{DiffAction, DiffMarks, LineMark};
use editor_core::{
    document::Document,
    ops::{self, Motion},
    search::Matcher,
    selection::{Caret, Selection},
    settings::Settings,
    wrap::{self, LineRows, Row},
};
use editor_syntax::{Language, Style};
use gtk::{gdk, gio, glib, pango, prelude::*, subclass::prelude::*};
use highlight::Highlighter;
use std::{
    cell::{Cell, OnceCell, RefCell},
    io,
    rc::Rc,
    time::Duration,
};

/// Space between the line numbers and the text.
const MARGIN: f64 = 8.0;
/// The caret stops blinking after this long without input, to save power.
const BLINKS: u32 = 20;
const BLINK: Duration = Duration::from_millis(550);
/// Longest text handled by the clipboard.
const CLIPBOARD_MAX: u64 = 256 << 20;

pub type SharedDocument = Rc<RefCell<Document>>;

#[derive(Clone, Copy, Default)]
struct Metrics {
    width: f64,
    height: f64,
}

/// A row on screen, with the positions of its characters.
struct VisibleRow {
    row: Row,
    /// Columns are shown relative to this one.
    base: u64,
    /// Offset and column of each character, plus the end.
    spots: Vec<(u64, u64)>,
    text: Vec<u8>,
    /// Where each colour ends, as document offsets.
    styles: Vec<(u64, Style)>,
    /// The end of the row is the end of the line.
    ends_line: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Chars,
    Words(u64, u64),
    Lines(u64),
    Block,
}

mod imp {
    use super::*;

    pub struct EditorView {
        pub(super) doc: RefCell<Option<SharedDocument>>,
        pub(super) selection: RefCell<Selection>,
        pub(super) top: Cell<Row>,
        /// Pixels of the top row that are scrolled out of view.
        pub(super) top_offset: Cell<f64>,
        pub(super) left: Cell<f64>,
        pub(super) widest: Cell<f64>,
        pub(super) wrap: Cell<bool>,
        pub(super) line_numbers: Cell<bool>,
        pub(super) show_hidden: Cell<bool>,
        pub(super) highlight_line: Cell<bool>,
        pub(super) insert_spaces: Cell<bool>,
        pub(super) overwrite: Cell<bool>,
        pub(super) palette: RefCell<Palette>,
        pub(super) font: RefCell<pango::FontDescription>,
        pub(super) layout: RefCell<Option<(pango::Layout, Metrics)>>,
        pub(super) rows: RefCell<Vec<VisibleRow>>,
        pub(super) hadj: gtk::Adjustment,
        pub(super) vadj: gtk::Adjustment,
        pub(super) syncing: Cell<bool>,
        pub(super) im: gtk::IMMulticontext,
        pub(super) preedit: RefCell<String>,
        /// The input method is detached while Ctrl and Shift are held.
        pub(super) im_paused: Cell<bool>,
        pub(super) caret_shown: Cell<bool>,
        pub(super) blinks_left: Cell<u32>,
        pub(super) blink: RefCell<Option<glib::SourceId>>,
        pub(super) brackets: Cell<Option<(u64, u64)>>,
        pub(super) drag: Cell<Drag>,
        pub(super) drag_scroll: RefCell<Option<gtk::TickCallbackId>>,
        pub(super) pointer: Cell<(f64, f64)>,
        pub(super) menu: OnceCell<gtk::PopoverMenu>,
        pub(super) comment: RefCell<Option<String>>,
        pub(super) highlighter: RefCell<Option<Highlighter>>,
        pub(super) catching_up: Cell<bool>,
        pub(super) matcher: RefCell<Option<Matcher>>,
        pub(super) diff: RefCell<Option<DiffMarks>>,
        pub(super) diff_hover: Cell<Option<(u64, DiffAction)>>,
    }

    impl Default for EditorView {
        fn default() -> Self {
            Self {
                doc: RefCell::default(),
                selection: RefCell::default(),
                top: Cell::default(),
                top_offset: Cell::default(),
                left: Cell::default(),
                widest: Cell::default(),
                wrap: Cell::default(),
                line_numbers: Cell::new(true),
                show_hidden: Cell::default(),
                highlight_line: Cell::new(true),
                insert_spaces: Cell::new(true),
                overwrite: Cell::default(),
                palette: Palette::load(false, false).into(),
                font: pango::FontDescription::from_string(&Settings::default().font).into(),
                layout: RefCell::default(),
                rows: RefCell::default(),
                hadj: gtk::Adjustment::default(),
                vadj: gtk::Adjustment::default(),
                syncing: Cell::default(),
                im: gtk::IMMulticontext::new(),
                preedit: RefCell::default(),
                im_paused: Cell::default(),
                caret_shown: Cell::new(true),
                blinks_left: Cell::default(),
                blink: RefCell::default(),
                brackets: Cell::default(),
                drag: Cell::new(Drag::None),
                drag_scroll: RefCell::default(),
                pointer: Cell::default(),
                menu: OnceCell::new(),
                comment: RefCell::default(),
                highlighter: RefCell::default(),
                catching_up: Cell::default(),
                matcher: RefCell::default(),
                diff: RefCell::default(),
                diff_hover: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EditorView {
        const NAME: &'static str = "EditorView";
        type Type = super::EditorView;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::AccessibleText,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_accessible_role(gtk::AccessibleRole::TextBox);
            klass.set_css_name("editorview");
        }
    }

    impl ObjectImpl for EditorView {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| {
                let signal = glib::subclass::Signal::builder;
                vec![
                    signal("text-changed").build(),
                    signal("selection-changed").build(),
                    signal("failed").param_types([String::static_type()]).build(),
                    signal("diff-action")
                        .param_types([u64::static_type(), i32::static_type()])
                        .build(),
                    signal("zoom").param_types([i32::static_type()]).build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_up();
        }

        fn dispose(&self) {
            if let Some(m) = self.menu.get() {
                m.unparent();
            }
            if let Some(b) = self.blink.take() {
                b.remove();
            }
        }
    }

    impl WidgetImpl for EditorView {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }

        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // Small enough for three columns in the narrowest window.
            (60, 60, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            if let Some(m) = self.menu.get() {
                m.present();
            }
            self.obj().sync_scrollbars();
        }

        fn root(&self) {
            self.parent_root();
            self.im.set_client_widget(Some(&*self.obj()));
        }

        fn unroot(&self) {
            self.im.set_client_widget(gtk::Widget::NONE);
            self.parent_unroot();
        }
    }

    impl AccessibleImpl for EditorView {}

    /// Screen readers see the line with the caret. Exposing a whole document
    /// would mean copying all of it.
    impl AccessibleTextImpl for EditorView {
        fn caret_position(&self) -> u32 {
            self.obj().spoken_line().1
        }

        fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
            let (line, _) = self.obj().spoken_line();
            let part: String = line
                .chars()
                .skip(start as usize)
                .take(end.saturating_sub(start) as usize)
                .collect();
            Some(glib::Bytes::from_owned([part.as_bytes(), b"\0"].concat()))
        }

        fn contents_at(
            &self,
            offset: u32,
            granularity: gtk::AccessibleTextGranularity,
        ) -> Option<(u32, u32, glib::Bytes)> {
            let chars: Vec<char> = self.obj().spoken_line().0.chars().collect();
            let at = (offset as usize).min(chars.len());
            let (start, end) = match granularity {
                gtk::AccessibleTextGranularity::Character => (at, (at + 1).min(chars.len())),
                gtk::AccessibleTextGranularity::Word => {
                    let word = |c: &char| c.is_alphanumeric() || *c == '_';
                    let start = chars[..at].iter().rposition(|c| !word(c)).map_or(0, |p| p + 1);
                    let end =
                        chars[at..].iter().position(|c| !word(c)).map_or(chars.len(), |p| at + p);
                    (start, end)
                }
                _ => (0, chars.len()),
            };
            let part: String = chars[start..end].iter().collect();
            let bytes = glib::Bytes::from_owned([part.as_bytes(), b"\0"].concat());
            Some((start as u32, end as u32, bytes))
        }

        fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
            vec![]
        }

        fn attributes(
            &self,
            _: u32,
        ) -> Vec<(gtk::AccessibleTextRange, glib::GString, glib::GString)> {
            vec![]
        }

        fn default_attributes(&self) -> Vec<(glib::GString, glib::GString)> {
            vec![]
        }
    }
}

glib::wrapper! {
    pub struct EditorView(ObjectSubclass<imp::EditorView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget;
}

impl EditorView {
    pub fn new(doc: SharedDocument) -> Self {
        let view: Self = glib::Object::builder()
            .property("focusable", true)
            .property("hexpand", true)
            .property("vexpand", true)
            .build();
        view.set_document(doc);
        view
    }

    /// The view with its scrollbars.
    pub fn with_scrollbars(&self) -> gtk::Grid {
        let grid = gtk::Grid::new();
        let v = gtk::Scrollbar::new(gtk::Orientation::Vertical, Some(&self.imp().vadj));
        let h = gtk::Scrollbar::new(gtk::Orientation::Horizontal, Some(&self.imp().hadj));
        let needed = |adj: &gtk::Adjustment| adj.upper() > adj.page_size() + 0.5;
        self.imp().hadj.connect_changed(glib::clone!(
            #[weak]
            h,
            move |adj| h.set_visible(needed(adj))
        ));
        h.set_visible(false);
        grid.attach(self, 0, 0, 1, 1);
        grid.attach(&v, 1, 0, 1, 1);
        grid.attach(&h, 0, 1, 1, 1);
        grid
    }

    pub fn set_document(&self, doc: SharedDocument) {
        let imp = self.imp();
        let weak = glib::SendWeakRef::from(self.downgrade());
        doc.borrow().text().original().on_block_loaded(move || {
            let weak = weak.clone();
            glib::MainContext::default().invoke(move || {
                if let Some(v) = weak.upgrade() {
                    v.queue_draw();
                }
            });
        });
        imp.doc.replace(Some(doc));
        imp.selection.take();
        imp.top.take();
        imp.top_offset.take();
        imp.left.take();
        imp.widest.take();
        if let Some(h) = &mut *imp.highlighter.borrow_mut() {
            h.forget();
        }
        self.sync_scrollbars();
        self.moved(false);
    }

    pub fn document(&self) -> SharedDocument {
        self.imp().doc.borrow().clone().expect("view without a document")
    }

    pub fn selection(&self) -> Selection {
        self.imp().selection.borrow().clone()
    }

    pub fn set_selection(&self, s: Selection) {
        self.imp().selection.replace(s);
        self.moved(true);
    }

    /// Scroll position, in lines.
    pub fn vertical(&self) -> gtk::Adjustment {
        self.imp().vadj.clone()
    }

    pub fn top_line(&self) -> u64 {
        self.imp().top.get().line
    }

    pub fn set_top_line(&self, line: u64) {
        let last = self.document().borrow().text().lines() - 1;
        self.imp().top.set(Row { line: line.min(last), part: 0 });
        self.imp().top_offset.set(0.0);
        self.sync_scrollbars();
        self.queue_draw();
    }

    /// Whether typing replaces the text after the cursor.
    pub fn set_overwrite(&self, on: bool) {
        self.imp().overwrite.set(on);
        self.restart_blink();
        self.queue_draw();
    }

    pub fn set_wrap(&self, on: bool) {
        self.imp().wrap.set(on);
        self.imp().left.set(0.0);
        let top = self.imp().top.get();
        self.imp().top.set(Row { part: 0, ..top });
        self.sync_scrollbars();
        self.queue_draw();
    }

    pub fn set_options(&self, line_numbers: bool, highlight_line: bool, insert_spaces: bool) {
        self.imp().line_numbers.set(line_numbers);
        self.imp().highlight_line.set(highlight_line);
        self.imp().insert_spaces.set(insert_spaces);
        self.queue_draw();
    }

    /// Whether spaces, line ends and invisible characters are marked.
    pub fn set_show_hidden(&self, on: bool) {
        self.imp().show_hidden.set(on);
        self.queue_draw();
    }

    pub fn set_font(&self, font: &pango::FontDescription) {
        self.imp().font.replace(font.clone());
        self.imp().layout.take();
        self.imp().widest.set(0.0);
        self.sync_scrollbars();
        self.queue_draw();
    }

    pub fn set_palette(&self, p: Palette) {
        self.imp().palette.replace(p);
        self.queue_draw();
    }

    pub fn set_language(&self, language: Option<&Language>) {
        self.imp().comment.replace(language.and_then(|l| l.comment()).map(String::from));
        self.imp().highlighter.replace(language.map(|l| Highlighter::new(l.grammar())));
        self.queue_draw();
    }

    /// Marks everything that `matcher` finds.
    pub fn set_matcher(&self, matcher: Option<&Matcher>) {
        self.imp().matcher.replace(matcher.map(Matcher::for_display));
        self.queue_draw();
    }

    /// Selects a range and makes it visible, with some text around it if it
    /// was not on screen.
    pub fn reveal(&self, start: u64, end: u64) {
        let visible = self.imp().rows.borrow().iter().any(|r| r.start() <= end && end <= r.end());
        self.imp().selection.replace(Selection::caret(Caret::new(start, end)));
        if !visible {
            self.center_on(end);
        }
        self.moved(true);
    }

    pub fn set_context_menu(&self, model: &gio::Menu) {
        let menu = gtk::PopoverMenu::from_model(Some(model));
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);
        menu.set_parent(self);
        let _ = self.imp().menu.set(menu);
    }

    fn fail(&self, e: &io::Error) {
        self.emit_by_name::<()>("failed", &[&e.to_string()]);
    }

    /// Runs an editing operation and updates everything that depends on it.
    pub fn edit(&self, f: impl FnOnce(&mut Document, &mut Selection) -> io::Result<()>) {
        self.edit_and(true, f);
    }

    /// The same, without scrolling to the caret.
    pub fn edit_in_place(&self, f: impl FnOnce(&mut Document, &mut Selection) -> io::Result<()>) {
        self.edit_and(false, f);
    }

    fn edit_and(
        &self,
        show_caret: bool,
        f: impl FnOnce(&mut Document, &mut Selection) -> io::Result<()>,
    ) {
        let doc = self.document();
        let before = doc.borrow().revision();
        let result = f(&mut doc.borrow_mut(), &mut self.imp().selection.borrow_mut());
        if let Err(e) = result {
            self.fail(&e);
        }
        if doc.borrow().revision() != before {
            self.emit_by_name::<()>("text-changed", &[]);
        }
        self.moved(show_caret);
    }

    /// Call after the document changed by other means.
    pub fn refresh(&self) {
        let doc = self.document();
        let len = doc.borrow().text().len();
        let clamped = match &*self.imp().selection.borrow() {
            Selection::Carets(c, m) => {
                let fix = |c: &Caret| Caret::new(c.anchor.min(len), c.head.min(len));
                Some(Selection::carets(c.iter().map(fix).collect(), *m))
            }
            Selection::Block(_) => None,
        };
        if let Some(s) = clamped {
            self.imp().selection.replace(s);
        }
        self.sync_scrollbars();
        self.queue_draw();
    }

    fn moved(&self, show: bool) {
        let doc = self.document();
        let head = {
            let doc = doc.borrow();
            let sel = self.imp().selection.borrow();
            let single = matches!(&*sel, Selection::Carets(c, _) if c.len() == 1);
            let main = sel.main();
            // Never wait for the disk just to mark brackets.
            self.imp().brackets.set(main.filter(|c| single && c.is_empty()).and_then(|c| {
                editor_core::original::nonblocking(|| ops::matching_bracket(&doc, c.head))
                    .ok()
                    .flatten()
            }));
            match &*sel {
                Selection::Block(b) => doc.at_col(b.head.0, b.head.1).map(|x| x.0),
                Selection::Carets(..) => Ok(main.unwrap().head),
            }
        };
        self.sync_scrollbars();
        match head {
            Ok(h) if show => self.show_offset(h),
            Ok(_) => {}
            Err(e) => self.fail(&e),
        }
        self.restart_blink();
        self.queue_draw();
        self.update_caret_position();
        self.emit_by_name::<()>("selection-changed", &[]);
    }

    fn spoken_line(&self) -> (String, u32) {
        let doc = self.document();
        let doc = doc.borrow();
        let Some(head) = self.selection().main().map(|c| c.head) else {
            return (String::new(), 0);
        };
        let read = || -> io::Result<(String, u32)> {
            let text = doc.text();
            let r = text.line_range(text.line_of(head)?)?;
            let from = r.start.max(head.saturating_sub(4096));
            let from = if from > r.start { doc.char_boundary(from)? } else { from };
            let data = text.read(from..r.end.min(head + 4096))?;
            let before = (head - from) as usize;
            let count = String::from_utf8_lossy(&data[..before.min(data.len())]).chars().count();
            Ok((String::from_utf8_lossy(&data).into_owned(), count as u32))
        };
        read().unwrap_or_default()
    }

    // ---- Geometry ----

    fn metrics(&self) -> Metrics {
        if let Some((_, m)) = &*self.imp().layout.borrow() {
            return *m;
        }
        let context = self.create_pango_context();
        let layout = pango::Layout::new(&context);
        layout.set_font_description(Some(&self.imp().font.borrow()));
        layout.set_auto_dir(false);
        layout.set_single_paragraph_mode(true);
        layout.set_text(&"0".repeat(64));
        let (w, h) = layout.size();
        let m = Metrics {
            width: f64::from(w) / 64.0 / f64::from(pango::SCALE),
            height: (f64::from(h) / f64::from(pango::SCALE)).ceil().max(1.0),
        };
        self.imp().layout.replace(Some((layout, m)));
        m
    }

    /// Where the text starts, after the line numbers.
    fn text_x(&self) -> f64 {
        let (buttons, sign, _) = self.diff_space(self.metrics());
        if !self.imp().line_numbers.get() {
            return MARGIN + buttons + sign;
        }
        let lines = self.document().borrow().text().lines();
        let digits = lines.ilog10().max(2) + 1;
        (f64::from(digits) * self.metrics().width).ceil() + 2.0 * MARGIN + buttons + sign
    }

    fn text_width(&self) -> f64 {
        let right = self.diff_space(self.metrics()).2;
        (f64::from(self.width()) - self.text_x() - MARGIN - right).max(1.0)
    }

    fn wrap_cols(&self) -> Option<u64> {
        self.imp().wrap.get().then(|| ((self.text_width() / self.metrics().width) as u64).max(8))
    }

    /// Rows that fit completely.
    fn page(&self) -> i64 {
        ((f64::from(self.height()) / self.metrics().height) as i64).max(1)
    }

    fn sync_scrollbars(&self) {
        if self.height() == 0 || self.imp().doc.borrow().is_none() {
            return;
        }
        let imp = self.imp();
        let m = self.metrics();
        let lines = self.document().borrow().text().lines() as f64;
        let page = f64::from(self.height()) / m.height;
        let wrap = imp.wrap.get();
        let upper = if wrap { lines + page - 1.0 } else { lines.max(page) };
        let mut top = imp.top.get();
        let mut value = top.line as f64 + imp.top_offset.get() / m.height;
        if !wrap && value > upper - page {
            value = upper - page;
            top = Row { line: value as u64, part: 0 };
            imp.top.set(top);
            imp.top_offset.set((value.fract() * m.height).round());
        } else if top.line as f64 >= lines {
            imp.top.set(Row { line: lines as u64 - 1, part: 0 });
        }
        imp.syncing.set(true);
        imp.vadj.configure(value, 0.0, upper, 3.0, page - 1.0, page);
        let width = self.text_width();
        let widest = if wrap { width } else { imp.widest.get().max(imp.left.get() + width) };
        imp.hadj.configure(imp.left.get(), 0.0, widest, m.width * 4.0, width, width);
        imp.syncing.set(false);
    }

    fn scroll_to(&self, value: f64) {
        let imp = self.imp();
        let m = self.metrics();
        let doc = self.document();
        let doc = doc.borrow();
        let line = (value as u64).min(doc.text().lines() - 1);
        let mut row = Row { line, part: 0 };
        if let Some(cols) = self.wrap_cols() {
            let count = LineRows::new(&doc, line, Some(cols)).map_or(1, |r| r.count());
            row.part = (value.fract() * count as f64) as u64;
            imp.top_offset.set(0.0);
        } else {
            imp.top_offset.set((value.fract() * m.height).round());
        }
        imp.top.set(row);
        self.queue_draw();
    }

    fn scroll_by(&self, dx: f64, dy: f64) {
        let imp = self.imp();
        let m = self.metrics();
        if self.wrap_cols().is_none() {
            let max = (imp.hadj.upper() - imp.hadj.page_size()).max(0.0);
            imp.left.set((imp.left.get() + dx).clamp(0.0, max));
        }
        let total = imp.top_offset.get() + dy;
        let rows = (total / m.height).floor();
        let before = imp.top.get();
        let to = wrap::step(&self.document().borrow(), before, rows as i64, self.wrap_cols());
        let Ok(to) = to else { return };
        imp.top.set(to);
        let at_start = to == Row::default() && rows < 0.0 && {
            before.line as f64 + before.part as f64 + rows < 0.0
        };
        imp.top_offset.set(if at_start { 0.0 } else { total - rows * m.height });
        self.sync_scrollbars();
        self.queue_draw();
    }

    fn show_offset(&self, offset: u64) {
        let imp = self.imp();
        if self.height() == 0 {
            return;
        }
        let wrap = self.wrap_cols();
        let m = self.metrics();
        let doc = self.document();
        let doc = doc.borrow();
        let find = || -> io::Result<()> {
            let row = wrap::row_of(&doc, offset, wrap)?;
            let top = imp.top.get();
            let full = self.page();
            let bottom = wrap::step(&doc, top, full - 1, wrap)?;
            if row < top || (row == top && imp.top_offset.get() > 0.0) {
                imp.top.set(row);
                imp.top_offset.set(0.0);
            } else if row > bottom || (row == bottom && imp.top_offset.get() > 0.0) {
                imp.top.set(wrap::step(&doc, row, 1 - full, wrap)?);
                imp.top_offset.set(0.0);
            }
            if wrap.is_none() {
                let x = match &*imp.selection.borrow() {
                    Selection::Block(b) => b.head.1,
                    Selection::Carets(..) => doc.col_of(offset)?,
                } as f64
                    * m.width;
                let (left, width) = (imp.left.get(), self.text_width());
                let margin = (m.width * 4.0).min(width / 4.0);
                if x < left + margin {
                    imp.left.set((x - margin).max(0.0));
                } else if x > left + width - margin {
                    imp.left.set(x - width + margin);
                    imp.widest.set(imp.widest.get().max(x + margin));
                }
            }
            Ok(())
        };
        if let Err(e) = find() {
            self.fail(&e);
        }
        self.sync_scrollbars();
    }

    /// Shows an offset in the middle of the view, for jumps.
    pub fn center_on(&self, offset: u64) {
        let wrap = self.wrap_cols();
        let doc = self.document();
        let to = wrap::row_of(&doc.borrow(), offset, wrap)
            .and_then(|r| wrap::step(&doc.borrow(), r, -self.page() / 2, wrap));
        if let Ok(row) = to {
            self.imp().top.set(row);
            self.imp().top_offset.set(0.0);
        }
        self.show_offset(offset);
        self.queue_draw();
    }

    // ---- Caret ----

    fn restart_blink(&self) {
        let imp = self.imp();
        imp.caret_shown.set(true);
        imp.blinks_left.set(BLINKS);
        if imp.blink.borrow().is_some() || !self.has_focus() {
            return;
        }
        let blink = glib::timeout_add_local(
            BLINK,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    let imp = view.imp();
                    let left = imp.blinks_left.get();
                    let go_on = left > 0 && view.has_focus();
                    imp.caret_shown.set(!go_on || !imp.caret_shown.get());
                    imp.blinks_left.set(left.saturating_sub(1));
                    view.queue_draw();
                    if go_on {
                        return glib::ControlFlow::Continue;
                    }
                    imp.blink.take();
                    glib::ControlFlow::Break
                }
            ),
        );
        imp.blink.replace(Some(blink));
    }

    // ---- Commands ----

    /// Runs an `edit.` command. Returns false if it is not one of them.
    pub fn run(&self, id: &str) -> bool {
        let unit = self.indent_unit();
        match id {
            "edit.undo" => self.edit(|d, s| {
                d.undo(s);
                Ok(())
            }),
            "edit.redo" => self.edit(|d, s| {
                d.redo(s);
                Ok(())
            }),
            "edit.cut" => self.copy(true),
            "edit.copy" => self.copy(false),
            "edit.paste" => self.paste(&self.clipboard()),
            "edit.select-all" => {
                let all = ops::select_all(&self.document().borrow());
                self.imp().selection.replace(all);
                self.moved(false);
            }
            "edit.duplicate" => self.edit(ops::duplicate_lines),
            "edit.delete-lines" => self.edit(ops::delete_lines),
            "edit.move-up" => self.edit(|d, s| ops::move_lines(d, s, false)),
            "edit.move-down" => self.edit(|d, s| ops::move_lines(d, s, true)),
            "edit.join" => self.edit(ops::join_lines),
            "edit.sort" => self.edit(ops::sort_lines),
            "edit.remove-duplicates" => self.edit(ops::remove_duplicate_lines),
            "edit.indent" => self.edit(|d, s| ops::indent(d, s, &unit)),
            "edit.outdent" => self.edit(ops::outdent),
            "edit.comment" => {
                let mark = self.imp().comment.borrow().clone();
                match mark {
                    Some(m) => self.edit(|d, s| ops::toggle_comment(d, s, &m)),
                    None => {
                        self.fail(&io::Error::other("This language has no line comments."));
                    }
                }
            }
            "edit.uppercase" => self.edit(|d, s| ops::change_case(d, s, ops::Case::Upper)),
            "edit.lowercase" => self.edit(|d, s| ops::change_case(d, s, ops::Case::Lower)),
            "edit.propercase" => self.edit(|d, s| ops::change_case(d, s, ops::Case::Proper)),
            "edit.trim" => self.edit(ops::trim_trailing),
            "edit.caret-up" => self.edit(|d, s| ops::add_caret(d, s, false)),
            "edit.caret-down" => self.edit(|d, s| ops::add_caret(d, s, true)),
            "edit.bracket" => {
                if let Some((_, to)) = self.imp().brackets.get() {
                    self.set_selection(Selection::caret(Caret::at(to)));
                }
            }
            _ => return false,
        }
        true
    }

    fn indent_unit(&self) -> String {
        if self.imp().insert_spaces.get() {
            " ".repeat(self.document().borrow().tab_width as usize)
        } else {
            "\t".into()
        }
    }

    fn copy(&self, cut: bool) {
        let doc = self.document();
        if self.imp().selection.borrow().is_empty()
            && let Some(c) = self.selection().main()
        {
            // Without a selection, copy the whole line.
            let line = || -> io::Result<Caret> {
                let doc = doc.borrow();
                let n = doc.text().line_of(c.head)?;
                Ok(Caret::new(doc.text().line_start(n)?, doc.text().line_start(n + 1)?))
            };
            match line() {
                Ok(l) if cut => {
                    self.imp().selection.replace(Selection::caret(l));
                }
                Ok(l) => {
                    self.put_on_clipboard(&self.clipboard(), &Selection::caret(l));
                    return;
                }
                Err(e) => return self.fail(&e),
            }
        }
        if self.put_on_clipboard(&self.clipboard(), &self.selection()) && cut {
            self.edit(|d, s| ops::delete(d, s, Motion::Right));
        }
    }

    fn put_on_clipboard(&self, clipboard: &gdk::Clipboard, sel: &Selection) -> bool {
        if let Selection::Carets(c, _) = sel
            && c.iter().map(|c| c.end() - c.start()).sum::<u64>() > CLIPBOARD_MAX
        {
            self.fail(&io::Error::other("The selection is too large to copy."));
            return false;
        }
        match ops::selected_text(&self.document().borrow(), sel) {
            Ok((data, _)) if data.is_empty() => false,
            Ok((data, block)) => {
                let text = String::from_utf8_lossy(&data).replace('\0', "\u{FFFD}");
                let slot = self.block_slot(clipboard);
                COPIED_BLOCKS.with_borrow_mut(|b| b[slot] = block.then(|| text.clone()));
                clipboard.set_text(&text);
                true
            }
            Err(e) => {
                self.fail(&e);
                false
            }
        }
    }

    /// Which of `COPIED_BLOCKS` belongs to a clipboard.
    fn block_slot(&self, clipboard: &gdk::Clipboard) -> usize {
        usize::from(*clipboard == self.primary_clipboard())
    }

    fn paste(&self, clipboard: &gdk::Clipboard) {
        let (view, clipboard) = (self.clone(), clipboard.clone());
        glib::spawn_future_local(async move {
            let Ok(Some(text)) = clipboard.read_text_future().await else { return };
            let slot = view.block_slot(&clipboard);
            let block = COPIED_BLOCKS.with_borrow(|b| b[slot].as_deref() == Some(text.as_str()));
            view.edit(|d, s| ops::paste(d, s, text.as_bytes(), block));
        });
    }
}

thread_local! {
    /// The text of the clipboard, and that of the selection for the middle
    /// button, if they were copied as a column block.
    static COPIED_BLOCKS: RefCell<[Option<String>; 2]> = const { RefCell::new([None, None]) };
}
