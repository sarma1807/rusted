//! One open document with its view and everything known about its file.

use crate::preview::Preview;
use crate::view::{EditorView, SharedDocument};
use editor_core::{encoding::Encoding, file::Fingerprint, store::TabState, text::Text};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

/// Why auto-save must not write the real file at the moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Changed or deleted by another program.
    Conflict,
    /// The last save failed; the text says why.
    Failed(String),
    /// The encoding cannot store the text.
    Encoding(String),
    /// Opened with bytes that would be lost by saving.
    Lossy,
}

pub struct Tab {
    /// None before the tab is shown and after it was closed.
    pub page: RefCell<Option<adw::TabPage>>,
    /// The content of the page. Empty while a column of the split view shows
    /// `root` instead.
    pub holder: adw::Bin,
    pub root: gtk::Box,
    pub banner: adw::Banner,
    pub view: EditorView,
    pub path: RefCell<PathBuf>,
    /// The file is in our own folder; the user has not chosen a place yet.
    pub unsaved: Cell<bool>,
    pub encoding: Cell<Encoding>,
    /// None if there is no file yet.
    pub fingerprint: Cell<Option<Fingerprint>>,
    pub trouble: RefCell<Option<Trouble>>,
    pub backed_up: Cell<bool>,
    pub saving: Cell<bool>,
    /// Percent of a large file indexed so far.
    pub loading: Cell<Option<u8>>,
    /// The text view with its scroll bars, hidden while the preview is open.
    pub editor: gtk::Grid,
    pub preview: RefCell<Option<Rc<Preview>>>,
    pub recovery: RefCell<Option<PathBuf>>,
    pub recovered_revision: Cell<Option<u64>>,
    pub monitor: RefCell<Option<gio::FileMonitor>>,
    pub check_pending: Cell<bool>,
    pub first_save: RefCell<Option<glib::SourceId>>,
    /// Chosen by the user; None to detect it.
    pub language: RefCell<Option<String>>,
    pub shown_language: Cell<Option<&'static str>>,
}

impl Tab {
    pub fn new(doc: SharedDocument, path: PathBuf, unsaved: bool) -> Rc<Self> {
        let view = EditorView::new(doc);
        let banner = adw::Banner::new("");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&banner);
        let editor = view.with_scrollbars();
        root.append(&editor);
        Rc::new(Self {
            page: RefCell::default(),
            holder: adw::Bin::builder().child(&root).build(),
            root,
            banner,
            view,
            editor,
            preview: RefCell::default(),
            path: path.into(),
            unsaved: Cell::new(unsaved),
            encoding: Cell::default(),
            fingerprint: Cell::default(),
            trouble: RefCell::default(),
            backed_up: Cell::default(),
            saving: Cell::default(),
            loading: Cell::default(),
            recovery: RefCell::default(),
            recovered_revision: Cell::default(),
            monitor: RefCell::default(),
            check_pending: Cell::default(),
            first_save: RefCell::default(),
            language: RefCell::default(),
            shown_language: Cell::default(),
        })
    }

    pub fn doc(&self) -> SharedDocument {
        self.view.document()
    }

    /// Work in the background may end after the tab was closed.
    pub fn is_open(&self) -> bool {
        self.page.borrow().is_some()
    }

    /// The text as it is now, and its number.
    pub fn snapshot(&self) -> (Text, u64) {
        let doc = self.doc();
        let doc = doc.borrow();
        (doc.text().clone(), doc.revision())
    }

    /// Waits until a save that is running has ended.
    pub async fn save_done(&self) {
        while self.saving.get() {
            glib::timeout_future(Duration::from_millis(20)).await;
        }
    }

    pub fn grab_focus(&self) {
        match &*self.preview.borrow() {
            Some(p) => p.grab_focus(),
            None => {
                self.view.grab_focus();
            }
        }
    }

    /// Whether the focus is on the text or anything around it.
    pub fn has_focus(&self) -> bool {
        self.root.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN)
    }

    pub fn path(&self) -> PathBuf {
        self.path.borrow().clone()
    }

    pub fn name(&self) -> String {
        self.path.borrow().file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub fn is_modified(&self) -> bool {
        self.doc().borrow().is_modified()
    }

    /// Whether closing the app now would lose nothing.
    pub fn is_protected(&self) -> bool {
        let revision = self.doc().borrow().revision();
        !self.is_modified() || self.recovered_revision.get() == Some(revision)
    }

    pub fn is_empty(&self) -> bool {
        self.doc().borrow().text().is_empty()
    }

    /// A new tab that was never used.
    pub fn is_blank(&self) -> bool {
        self.unsaved.get() && self.is_empty() && !self.doc().borrow().can_undo()
    }

    pub fn update_title(&self) {
        let Some(page) = &*self.page.borrow() else { return };
        // New documents are saved automatically, so they carry no mark.
        let mark = if self.is_modified() && !self.unsaved.get() { "• " } else { "" };
        page.set_title(&format!("{mark}{}", self.name()));
        page.set_tooltip(&if self.unsaved.get() {
            glib::markup_escape_text("Not saved to a permanent place yet").to_string()
        } else {
            glib::markup_escape_text(&display_path(&self.path.borrow())).to_string()
        });
        page.set_loading(self.loading.get().is_some());
    }

    pub fn show_banner(&self, text: &str, button: Option<&str>) {
        self.banner.set_title(&glib::markup_escape_text(text));
        self.banner.set_button_label(button);
        self.banner.set_revealed(true);
    }

    pub fn state(&self) -> TabState {
        TabState {
            path: self.path(),
            unsaved: self.unsaved.get(),
            recovery: self.recovery.borrow().clone(),
            encoding: Some(self.encoding.get().name().to_string()),
            language: self.language.borrow().clone(),
            caret: self.view.selection().main().map_or(0, |c| c.head),
            top_line: self.view.top_line(),
        }
    }
}

/// Path for people, with the home folder shortened.
pub fn display_path(path: &Path) -> String {
    match path.strip_prefix(glib::home_dir()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}
