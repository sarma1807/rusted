//! Opening, saving, auto-saving and restoring documents. Disk work runs on
//! background threads so that it never blocks typing.

use crate::{
    tab::{Tab, Trouble, display_path},
    window::Window,
};
use adw::prelude::*;
use editor_core::{
    document::{Document, Eol},
    encoding::Encoding,
    file::{self, Expect, Fingerprint, LoadOptions, Loaded, SaveError},
    selection::{Caret, Selection},
    store::{self, RecoveryInfo, TabState},
    text::Text,
};
use gtk::{gio, glib};
use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How a save went, for callers that need to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Yes,
    No,
}

pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    gio::spawn_blocking(f).await.expect("background task failed")
}

impl Window {
    fn load_in_background(
        &self,
        path: PathBuf,
        encoding: Option<Encoding>,
    ) -> impl Future<Output = io::Result<Loaded>> + use<> {
        let s = &self.settings.borrow().value;
        let (in_memory_max, cache_bytes) = (s.in_memory_max_bytes, s.block_cache_bytes);
        let temp_dir = self.dirs.recovery();
        blocking(move || {
            let opts = LoadOptions { in_memory_max, cache_bytes, encoding, temp_dir: &temp_dir };
            file::load(&path, &opts)
        })
    }

    /// Opens a file, or shows its tab if it is already open.
    pub async fn open(self: &Rc<Self>, path: PathBuf) -> Option<Rc<Tab>> {
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Some(t) = self.tab_for(&path) {
            self.select(&t);
            return Some(t);
        }
        let tab = if path.exists() {
            let loaded = match self.load_in_background(path.clone(), None).await {
                Ok(loaded) => loaded,
                Err(e) => {
                    self.toast(&format!("Could not open {}: {e}", display_path(&path)));
                    return None;
                }
            };
            // It may have been opened a second time while it was being read.
            if let Some(t) = self.tab_for(&path) {
                self.select(&t);
                return Some(t);
            }
            self.add_loaded(loaded, path.clone(), None)
        } else {
            // A name given on the command line that does not exist yet.
            let doc = self.new_document(Text::from_bytes(""), Eol::Lf);
            self.add_tab(Tab::new(doc, path.clone(), false))
        };
        self.remember_recent(&path);
        self.close_blank_except(&tab);
        self.select(&tab);
        self.save_session();
        Some(tab)
    }

    /// The tab of a file, also if it was opened by another name.
    pub fn tab_for(&self, path: &Path) -> Option<Rc<Tab>> {
        let real = path.canonicalize().ok();
        let same = |t: &&Rc<Tab>| {
            let other = t.path();
            other == path || (real.is_some() && other.canonicalize().ok() == real)
        };
        self.tabs.borrow().iter().find(same).cloned()
    }

    fn new_document(&self, text: Text, eol: Eol) -> Rc<RefCell<Document>> {
        let mut doc = Document::new(text, eol);
        doc.tab_width = u64::from(self.settings.borrow().value.tab_width.max(1));
        Rc::new(RefCell::new(doc))
    }

    pub fn new_tab(self: &Rc<Self>) -> Rc<Tab> {
        let taken: Vec<_> = self.tabs.borrow().iter().map(|t| t.path()).collect();
        let doc = self.new_document(Text::from_bytes(""), Eol::Lf);
        let tab = self.add_tab(Tab::new(doc, self.dirs.next_unsaved(&taken), true));
        self.select(&tab);
        tab
    }

    /// Turns a loaded file into a tab. `state` comes from the last session.
    fn add_loaded(
        self: &Rc<Self>,
        loaded: Loaded,
        path: PathBuf,
        state: Option<&TabState>,
    ) -> Rc<Tab> {
        let doc = self.new_document(loaded.text.clone(), loaded.eol);
        let tab = Tab::new(doc, path, state.is_some_and(|s| s.unsaved));
        if let Some(s) = state {
            tab.language.replace(s.language.clone());
        }
        self.add_tab(tab.clone());
        self.apply_loaded(&tab, loaded, state.map_or((0, 0), |s| (s.caret, s.top_line)));
        tab
    }

    fn apply_loaded(self: &Rc<Self>, tab: &Rc<Tab>, loaded: Loaded, (caret, top): (u64, u64)) {
        tab.encoding.set(loaded.encoding);
        tab.fingerprint.set(Some(loaded.fingerprint));
        tab.trouble.replace(None);
        tab.banner.set_revealed(false);
        if loaded.lossy {
            tab.trouble.replace(Some(Trouble::Lossy));
            tab.doc().borrow_mut().read_only = true;
            tab.show_banner(
                "Some of this file is not valid in the chosen encoding, so it is read-only.",
                None,
            );
        } else if !loaded.writable {
            tab.show_banner("You do not have permission to change this file.", Some("Save As…"));
        }
        self.watch(tab);
        let original = loaded.text.original().clone();
        if original.indexed() < original.len() {
            self.index_in_background(tab, loaded, (caret, top));
        } else {
            self.place_caret(tab, caret, top);
        }
        tab.update_title();
    }

    fn place_caret(&self, tab: &Tab, caret: u64, top: u64) {
        let at = {
            let doc = tab.doc();
            let doc = doc.borrow();
            doc.char_boundary(caret.min(doc.text().len())).unwrap_or(0)
        };
        tab.view.set_selection(Selection::caret(Caret::at(at)));
        if top > 0 {
            tab.view.set_top_line(top);
        }
    }

    /// Finds the lines of a large file while its start is already visible.
    /// Editing starts once all lines are known.
    fn index_in_background(self: &Rc<Self>, tab: &Rc<Tab>, l: Loaded, place: (u64, u64)) {
        let original = l.text.original().clone();
        tab.doc().borrow_mut().read_only = true;
        tab.loading.set(Some(0));
        // Ends the background work when the tab is closed, and the progress
        // updates when the work is done.
        let stop = Arc::new(AtomicBool::new(false));
        let (worker, weak) = (original.clone(), Rc::downgrade(tab));
        let stopped = stop.clone();
        let task = blocking(move || file::index_all(&worker, || !stopped.load(Ordering::Relaxed)));
        let window = self.clone();
        let (skip, was_read_only) = (l.skip, l.lossy);
        {
            let (weak, original, window) = (weak.clone(), original.clone(), self.clone());
            glib::timeout_add_local(Duration::from_millis(120), move || {
                let Some(tab) = weak.upgrade() else {
                    stop.store(true, Ordering::Relaxed);
                    return glib::ControlFlow::Break;
                };
                if tab.loading.get().is_none() {
                    return glib::ControlFlow::Break;
                }
                let done = original.indexed() * 100 / original.len().max(1);
                tab.loading.set(Some(done as u8));
                let _ = tab.doc().borrow_mut().grow(&original, skip);
                tab.view.refresh();
                window.update_status();
                glib::ControlFlow::Continue
            });
        }
        drop(l);
        glib::spawn_future_local(async move {
            let result = task.await;
            let Some(tab) = weak.upgrade() else { return };
            tab.loading.set(None);
            match result {
                Ok(()) => {
                    let _ = tab.doc().borrow_mut().grow(&original, skip);
                    tab.doc().borrow_mut().read_only = was_read_only;
                    tab.view.refresh();
                    // Leave the caret alone if the user has moved it already.
                    if tab.view.selection() == Selection::default() && tab.view.top_line() == 0 {
                        window.place_caret(&tab, place.0, place.1);
                    }
                }
                Err(e) => tab.show_banner(&format!("Reading this file failed: {e}"), None),
            }
            tab.update_title();
            window.update_status();
        });
    }

    // ---- Noticing changes by other programs ----

    fn watch(self: &Rc<Self>, tab: &Rc<Tab>) {
        let file = gio::File::for_path(tab.path());
        let monitor =
            file.monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE).ok();
        if let Some(m) = &monitor {
            let (window, weak) = (self.clone(), Rc::downgrade(tab));
            m.connect_changed(move |_, _, _, _| {
                let Some(tab) = weak.upgrade() else { return };
                // Wait briefly: programs often write in several steps.
                if !tab.check_pending.replace(true) {
                    let window = window.clone();
                    glib::timeout_add_local_once(Duration::from_millis(400), move || {
                        tab.check_pending.set(false);
                        window.check_file(&tab);
                    });
                }
            });
        }
        tab.monitor.replace(monitor);
    }

    /// Compares the file with what we know, and reloads or warns.
    pub fn check_file(self: &Rc<Self>, tab: &Rc<Tab>) {
        let Some(known) = tab.fingerprint.get() else { return };
        if tab.saving.get() || tab.loading.get().is_some() || !tab.is_open() {
            return;
        }
        let now = Fingerprint::read(&tab.path()).ok().flatten();
        if now == Some(known) {
            if *tab.trouble.borrow() == Some(Trouble::Conflict) {
                tab.trouble.replace(None);
                tab.banner.set_revealed(false);
            }
            return;
        }
        let small = !tab.doc().borrow().text().original().is_on_disk();
        if now.is_some() && !tab.is_modified() && small {
            let (window, tab) = (self.clone(), tab.clone());
            glib::spawn_future_local(async move {
                if window.reload(&tab, None).await {
                    let name = tab.name();
                    window.toast(&format!("{name} was changed on disk and has been reloaded"));
                } else if tab.is_open() && tab.is_modified() {
                    window.report_conflict(&tab, false);
                }
            });
            return;
        }
        self.report_conflict(tab, now.is_none());
    }

    fn report_conflict(&self, tab: &Tab, deleted: bool) {
        tab.trouble.replace(Some(Trouble::Conflict));
        let what = if deleted { "deleted or moved" } else { "changed" };
        tab.show_banner(
            &format!("This file was {what} by another program. Auto-save is paused for it."),
            Some("Choose…"),
        );
    }

    /// Reads the file again. Returns false if that failed, or if the text was
    /// changed meanwhile, which would be lost.
    pub async fn reload(self: &Rc<Self>, tab: &Rc<Tab>, encoding: Option<Encoding>) -> bool {
        if tab.loading.get().is_some() {
            self.toast("The file is still being read");
            return false;
        }
        let place = (tab.state().caret, tab.view.top_line());
        let (_, revision) = tab.snapshot();
        match self.load_in_background(tab.path(), encoding).await {
            Ok(_) if !tab.is_open() || tab.loading.get().is_some() => false,
            Ok(_) if tab.snapshot().1 != revision => {
                self.toast(&format!("{} was not reloaded: you changed it meanwhile", tab.name()));
                false
            }
            Ok(loaded) => {
                let doc = self.new_document(loaded.text.clone(), loaded.eol);
                tab.view.set_document(doc);
                self.discard_recovery(tab);
                self.apply_loaded(tab, loaded, place);
                self.set_up_language(tab);
                self.update_preview(tab);
                self.compare_changed(tab);
                self.update_status();
                true
            }
            Err(e) => {
                self.toast(&format!("Could not read {}: {e}", tab.name()));
                false
            }
        }
    }

    // ---- Saving ----

    /// Saves to the tab's own path. `expect` overrides the usual check that
    /// nobody else changed the file.
    pub async fn save(self: &Rc<Self>, tab: &Rc<Tab>, expect: Option<Expect>) -> Saved {
        tab.save_done().await;
        if !tab.is_open() {
            // Closed meanwhile, perhaps to discard the changes.
            return Saved::No;
        }
        if tab.loading.get().is_some() || *tab.trouble.borrow() == Some(Trouble::Lossy) {
            self.toast("This document cannot be saved right now");
            return Saved::No;
        }
        let (text, revision) = tab.snapshot();
        let expect = expect
            .unwrap_or_else(|| tab.fingerprint.get().map_or(Expect::Missing, Expect::Unchanged));
        let (path, encoding, private) = (tab.path(), tab.encoding.get(), self.dirs.recovery());
        tab.saving.set(true);
        let result = blocking(move || file::save(&text, encoding, &path, expect, &private)).await;
        tab.saving.set(false);
        let outcome = match result {
            Ok(fingerprint) => {
                let new = tab.fingerprint.replace(Some(fingerprint)).is_none();
                tab.doc().borrow_mut().mark_saved(revision);
                tab.trouble.replace(None);
                tab.banner.set_revealed(false);
                self.discard_recovery(tab);
                if new {
                    self.watch(tab);
                }
                Saved::Yes
            }
            Err(e) => {
                let message = e.to_string();
                match e {
                    SaveError::Conflict => {
                        self.report_conflict(tab, !tab.path().exists());
                    }
                    SaveError::Unencodable(_) => {
                        tab.show_banner(&message, Some("Save as UTF-8"));
                        tab.trouble.replace(Some(Trouble::Encoding(message)));
                    }
                    SaveError::Interrupted { .. } | SaveError::Io(_) => {
                        tab.show_banner(&format!("Not saved: {message}"), Some("Save As…"));
                        tab.trouble.replace(Some(Trouble::Failed(message)));
                    }
                }
                Saved::No
            }
        };
        tab.update_title();
        self.update_status();
        outcome
    }

    /// Ctrl+S: asks for a place if the document does not have one.
    pub async fn save_or_ask(self: &Rc<Self>, tab: &Rc<Tab>) -> Saved {
        if tab.unsaved.get() {
            return self.save_as(tab).await;
        }
        if *tab.trouble.borrow() == Some(Trouble::Conflict) {
            return self.resolve_conflict(tab).await;
        }
        self.save(tab, None).await
    }

    pub async fn save_as(self: &Rc<Self>, tab: &Rc<Tab>) -> Saved {
        let dialog = gtk::FileDialog::builder().title("Save As").modal(true).build();
        if tab.unsaved.get() {
            dialog.set_initial_name(Some(&format!("{}.txt", tab.name())));
            if let Some(dir) = self.last_folder.borrow().as_ref() {
                dialog.set_initial_folder(Some(&gio::File::for_path(dir)));
            }
        } else {
            dialog.set_initial_file(Some(&gio::File::for_path(tab.path())));
        }
        let Ok(file) = dialog.save_future(Some(&self.window)).await else { return Saved::No };
        let Some(path) = file.path() else {
            self.toast("Only local files can be saved");
            return Saved::No;
        };
        self.save_to(tab, path).await
    }

    /// Saves under a new name that the user has confirmed.
    pub async fn save_to(self: &Rc<Self>, tab: &Rc<Tab>, path: PathBuf) -> Saved {
        // A running save still belongs to the old name.
        tab.save_done().await;
        if self.tab_for(&path).is_some_and(|t| !Rc::ptr_eq(&t, tab)) {
            self.toast("That file is open in another tab");
            return Saved::No;
        }
        let old = tab.path.replace(path.clone());
        let was_unsaved = tab.unsaved.replace(false);
        let fingerprint = tab.fingerprint.replace(None);
        let trouble = tab.trouble.replace(None);
        if self.save(tab, Some(Expect::Anything)).await == Saved::No {
            // Keep working under the old name; the banner explains why.
            tab.path.replace(old);
            tab.unsaved.set(was_unsaved);
            tab.fingerprint.set(fingerprint);
            if trouble.is_some() {
                tab.trouble.replace(trouble);
            }
            tab.update_title();
            return Saved::No;
        }
        if was_unsaved {
            let _ = std::fs::remove_file(&old);
        }
        tab.backed_up.set(false);
        self.last_folder.replace(path.parent().map(Path::to_path_buf));
        self.watch(tab);
        if tab.language.borrow().is_none() {
            self.set_up_language(tab);
        }
        self.remember_recent(&path);
        self.save_session();
        Saved::Yes
    }

    /// The button of the warning banner.
    pub async fn banner_clicked(self: &Rc<Self>, tab: &Rc<Tab>) {
        let trouble = tab.trouble.borrow().clone();
        match trouble {
            Some(Trouble::Conflict) => {
                self.resolve_conflict(tab).await;
            }
            Some(Trouble::Encoding(_)) => {
                tab.encoding.set(Encoding::default());
                self.save(tab, None).await;
            }
            Some(Trouble::Failed(_)) | None => {
                self.save_as(tab).await;
            }
            Some(Trouble::Lossy) => {}
        }
    }

    async fn resolve_conflict(self: &Rc<Self>, tab: &Rc<Tab>) -> Saved {
        let exists = tab.path().exists();
        let dialog = adw::AlertDialog::new(
            Some(if exists { "Which Version Do You Want to Keep?" } else { "The File Is Gone" }),
            Some(&if exists {
                format!("“{}” was changed by another program since you opened it.", tab.name())
            } else {
                format!("“{}” was deleted or moved by another program.", tab.name())
            }),
        );
        dialog.add_response("cancel", "Decide Later");
        if exists {
            dialog.add_response("disk", "Use Version on Disk");
            dialog.set_response_appearance("disk", adw::ResponseAppearance::Destructive);
        }
        dialog.add_response("save-as", "Save Mine As…");
        dialog.add_response("mine", if exists { "Keep Mine" } else { "Save Again" });
        dialog.set_response_appearance("mine", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let choice = self.ask(&dialog).await;
        match choice.as_str() {
            "mine" => {
                if exists {
                    // The other program's version stays available as a backup.
                    let (path, dirs) = (tab.path(), self.dirs.clone());
                    if let Err(e) = blocking(move || store::back_up(&path, &dirs)).await {
                        self.toast(&format!("The version on disk could not be backed up: {e}"));
                        return Saved::No;
                    }
                }
                self.save(tab, Some(Expect::Anything)).await
            }
            "disk" => {
                if self.reload(tab, None).await {
                    Saved::Yes
                } else {
                    Saved::No
                }
            }
            "save-as" => self.save_as(tab).await,
            _ => Saved::No,
        }
    }

    // ---- Auto-save ----

    /// New documents get their file soon after the first change.
    pub fn text_changed(self: &Rc<Self>, tab: &Rc<Tab>) {
        self.update_preview(tab);
        self.compare_changed(tab);
        tab.update_title();
        if tab.unsaved.get() && tab.fingerprint.get().is_none() && tab.first_save.borrow().is_none()
        {
            let (window, weak) = (self.clone(), Rc::downgrade(tab));
            let id = glib::timeout_add_local_once(Duration::from_secs(1), move || {
                let Some(tab) = weak.upgrade() else { return };
                tab.first_save.take();
                glib::spawn_future_local(async move {
                    if tab.unsaved.get() && tab.is_modified() {
                        window.save(&tab, None).await;
                        window.save_session();
                    }
                });
            });
            tab.first_save.replace(Some(id));
        }
    }

    /// Protects the changes of every tab. `real` is false when only recovery
    /// files should be written, because the user turned auto-save off.
    pub async fn autosave_all(self: &Rc<Self>, real: bool) {
        let tabs = self.tabs.borrow().clone();
        for tab in tabs {
            self.autosave(&tab, real).await;
        }
        self.save_session();
    }

    async fn autosave(self: &Rc<Self>, tab: &Rc<Tab>, real: bool) {
        let busy = tab.loading.get().is_some() || tab.saving.get();
        // Changes of a closed tab were discarded.
        if busy || !tab.is_open() {
            return;
        }
        if !tab.is_modified() {
            // All changes were undone: they must not come back at the next start.
            self.discard_recovery(tab);
            return;
        }
        if tab.unsaved.get() {
            if self.save(tab, None).await == Saved::No {
                self.write_recovery(tab).await;
            }
            return;
        }
        let allowed = {
            let s = &self.settings.borrow().value;
            tab.doc().borrow().text().len() <= s.autosave_max_file_bytes
                && !store::is_excluded(&tab.path(), &s.autosave_exclude)
        };
        if !real || !allowed || tab.trouble.borrow().is_some() {
            self.write_recovery(tab).await;
            return;
        }
        if !tab.backed_up.get() && tab.fingerprint.get().is_some() {
            let (path, dirs) = (tab.path(), self.dirs.clone());
            match blocking(move || store::back_up(&path, &dirs)).await {
                Ok(_) => tab.backed_up.set(true),
                Err(_) if !tab.path().exists() => {}
                Err(e) => {
                    self.toast(&format!("No backup of {} could be made: {e}", tab.name()));
                    self.write_recovery(tab).await;
                    return;
                }
            }
        }
        if self.save(tab, None).await == Saved::No {
            self.write_recovery(tab).await;
        }
    }

    /// Stores unsaved changes outside the document's own file.
    async fn write_recovery(&self, tab: &Rc<Tab>) {
        let (text, revision) = tab.snapshot();
        let eol = tab.doc().borrow().eol;
        if tab.recovered_revision.get() == Some(revision) || !tab.is_open() {
            return;
        }
        let path = tab.recovery.borrow().clone().unwrap_or_else(|| self.dirs.new_recovery());
        let info = RecoveryInfo {
            path: tab.path(),
            fingerprint: tab.fingerprint.get(),
            encoding: tab.encoding.get().name().into(),
            eol,
            complete: !text.original().is_on_disk(),
        };
        let target = path.clone();
        match blocking(move || store::write_recovery(&target, &info, &text)).await {
            // Saved, undone or closed meanwhile.
            Ok(()) if !tab.is_open() || !tab.is_modified() => {
                let _ = std::fs::remove_file(path);
                self.discard_recovery(tab);
            }
            Ok(()) => {
                // Another one may have been written at the same time.
                let old = tab.recovery.replace(Some(path.clone()));
                if let Some(old) = old.filter(|p| *p != path) {
                    let _ = std::fs::remove_file(old);
                }
                tab.recovered_revision.set(Some(revision));
            }
            Err(e) => self.toast(&format!("Changes to {} are not protected: {e}", tab.name())),
        }
    }

    pub fn discard_recovery(&self, tab: &Tab) {
        tab.recovered_revision.set(None);
        if let Some(p) = tab.recovery.take() {
            let _ = std::fs::remove_file(p);
        }
    }

    // ---- Session ----

    /// Reopens the documents of the last session.
    pub async fn restore(self: &Rc<Self>) {
        let (session, all) = {
            let s = self.session.borrow();
            (s.value.clone(), self.settings.borrow().value.restore_session)
        };
        let mut active = None;
        let mut columns = vec![None; session.columns.len()];
        for (i, state) in session.tabs.iter().enumerate() {
            if !all && !state.unsaved && state.recovery.is_none() {
                continue;
            }
            let tab = match self.restore_tab(state).await {
                Ok(t) => t,
                Err(e) => {
                    self.toast(&format!("Could not reopen {}: {e}", display_path(&state.path)));
                    continue;
                }
            };
            if let Some(c) = session.columns.iter().position(|c| *c == i) {
                columns[c].clone_from(&tab);
            }
            if i == session.active {
                active = tab;
            }
        }
        // New documents that a lost session file no longer mentions.
        if let Ok(entries) = std::fs::read_dir(self.dirs.unsaved()) {
            let known: Vec<_> = self.tabs.borrow().iter().map(|t| t.path()).collect();
            let mut lost: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && !known.contains(p))
                .filter(|p| !p.file_name().unwrap().as_encoded_bytes().starts_with(b"."))
                .collect();
            lost.sort();
            for path in lost {
                let state = TabState { path, unsaved: true, ..TabState::default() };
                let _ = self.restore_tab(&state).await;
            }
        }
        if let Some(t) = active {
            self.select(&t);
        }
        if !columns.is_empty() && self.tabs.borrow().len() > 1 {
            // Equal columns need the width of the window.
            for _ in 0..100 {
                if self.tab_view.width() > 0 {
                    break;
                }
                glib::timeout_future(Duration::from_millis(10)).await;
            }
            self.open_split(&columns.into_iter().flatten().collect::<Vec<_>>());
        }
        self.session_ready.set(true);
    }

    async fn restore_tab(self: &Rc<Self>, state: &TabState) -> io::Result<Option<Rc<Tab>>> {
        if let Some(recovery) = &state.recovery {
            match self.restore_recovery(state, recovery).await {
                Ok(t) => return Ok(Some(t)),
                Err(e) => self.toast(&format!(
                    "Unsaved changes to {} could not be restored: {e}. They are kept in {}",
                    display_path(&state.path),
                    display_path(recovery)
                )),
            }
        }
        if !state.path.exists() {
            return if state.unsaved {
                Ok(None)
            } else {
                Err(io::Error::new(io::ErrorKind::NotFound, "the file no longer exists"))
            };
        }
        let encoding = state.encoding.as_deref().and_then(Encoding::from_name);
        // Only a legacy encoding needs repeating; the rest is detected.
        let encoding = encoding.filter(|e| !e.is_utf8() && !e.bom);
        let loaded = self.load_in_background(state.path.clone(), encoding).await?;
        Ok(Some(self.add_loaded(loaded, state.path.clone(), Some(state))))
    }

    async fn restore_recovery(
        self: &Rc<Self>,
        state: &TabState,
        from: &Path,
    ) -> io::Result<Rc<Tab>> {
        let source = from.to_path_buf();
        let recovery = blocking(move || store::read_recovery(&source)).await?;
        let info = recovery.info.clone();
        let encoding = recovery.encoding();
        let now = Fingerprint::read(&info.path)?;
        let text = if info.complete {
            recovery.into_text(None)?
        } else {
            if now != info.fingerprint {
                return Err(io::Error::other("the file has changed since then"));
            }
            let loaded = self.load_in_background(info.path.clone(), Some(encoding)).await?;
            let original = loaded.text.original().clone();
            blocking(move || {
                file::index_all(&original, || true)?;
                recovery.into_text(Some(original))
            })
            .await?
        };
        let doc = self.new_document(text, info.eol);
        doc.borrow_mut().mark_unsaved();
        let tab = Tab::new(doc, state.path.clone(), state.unsaved);
        tab.encoding.set(encoding);
        tab.fingerprint.set(info.fingerprint);
        tab.recovery.replace(Some(from.to_path_buf()));
        tab.language.replace(state.language.clone());
        self.add_tab(tab.clone());
        self.watch(&tab);
        self.place_caret(&tab, state.caret, state.top_line);
        if now != info.fingerprint {
            self.report_conflict(&tab, now.is_none());
        }
        tab.update_title();
        Ok(tab)
    }

    pub fn save_session(&self) {
        if !self.session_ready.get() {
            return;
        }
        let mut s = self.session.borrow_mut();
        let tabs = self.tabs_in_order();
        let current = self.current();
        let kept: Vec<_> = tabs.iter().filter(|t| !t.is_blank()).collect();
        s.value.active = kept
            .iter()
            .position(|t| current.as_ref().is_some_and(|c| Rc::ptr_eq(c, t)))
            .unwrap_or(0);
        let shown = self.split.tabs();
        s.value.columns =
            shown.iter().filter_map(|c| kept.iter().position(|t| Rc::ptr_eq(c, t))).collect();
        s.value.tabs = kept.iter().map(|t| t.state()).collect();
        if !self.window.is_maximized() {
            (s.value.width, s.value.height) = self.window.default_size();
        }
        s.value.maximized = self.window.is_maximized();
        if let Err(e) = s.save() {
            drop(s);
            self.toast(&format!("The session could not be saved: {e}"));
        }
    }

    pub fn remember_recent(&self, path: &Path) {
        {
            let mut s = self.session.borrow_mut();
            s.value.recent.retain(|p| p != path);
            s.value.recent.insert(0, path.to_path_buf());
            s.value.recent.truncate(15);
        }
        self.update_recent_menu();
    }

    /// Protects everything, then ends the app. Nothing is asked: all tabs
    /// come back at the next start.
    pub async fn quit(self: &Rc<Self>) {
        if self.quitting.replace(true) {
            return;
        }
        let real = {
            let s = &self.settings.borrow().value;
            s.autosave_on_timer || s.autosave_on_focus_loss
        };
        // No more input: what is saved now is final.
        self.window.set_sensitive(false);
        // A save that is already running may lack the newest changes, so let
        // it end first.
        self.saves_done().await;
        self.autosave_all(real).await;
        self.saves_done().await;
        let lost: Vec<_> =
            self.tabs.borrow().iter().filter(|t| !t.is_protected()).map(|t| t.name()).collect();
        if !lost.is_empty() && !self.quit_anyway(&lost).await {
            self.quitting.set(false);
            return;
        }
        self.save_session();
        self.window.application().unwrap().quit();
    }

    pub async fn saves_done(&self) {
        while self.tabs.borrow().iter().any(|t| t.saving.get()) {
            glib::timeout_future(Duration::from_millis(20)).await;
        }
    }

    /// Asks when changes could be written neither to their file nor to a
    /// recovery file, for example because the disk is full.
    async fn quit_anyway(self: &Rc<Self>, names: &[String]) -> bool {
        self.window.set_sensitive(true);
        let text = format!("These changes could not be saved anywhere: {}", names.join(", "));
        self.confirm("Quit and Lose Changes?", &text, "Quit Anyway").await
    }
}
