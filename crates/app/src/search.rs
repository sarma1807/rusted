//! The search bar, the list of results, and replacing.

use crate::{
    files::blocking,
    properties::plural,
    tab::{Tab, display_path},
    window::Window,
};
use adw::prelude::*;
use editor_core::{
    document::{Document, EditKind},
    search::{self, Cancel, FileHits, FolderQuery, Hit, Matcher, Query},
    selection::{Caret, Selection, map_offset},
    text::Edit,
};
use gtk::{gdk, gio, glib, pango};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Range,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

/// Matches whose places are remembered, to show "3 of 120".
const MAX_COUNTED: usize = 200_000;
/// Matches listed for one open document.
const MAX_LISTED: usize = 5000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Document,
    Tabs,
    Folder,
}

/// A line in the list of results.
enum Entry {
    File { name: String, count: String },
    Hit { target: Target, hit: Hit },
}

#[derive(Clone)]
enum Target {
    Tab(Weak<Tab>),
    File(PathBuf),
}

/// All matches in the current document, for the counter.
struct Counted {
    tab: Weak<Tab>,
    revision: u64,
    starts: Vec<u64>,
    more: bool,
}

pub struct SearchBar {
    pub root: gtk::Box,
    find: gtk::Entry,
    replace: gtk::Entry,
    replace_row: gtk::Box,
    folder_row: gtk::Box,
    status: gtk::Label,
    match_case: gtk::ToggleButton,
    whole_word: gtk::ToggleButton,
    regex: gtk::ToggleButton,
    scope: gtk::DropDown,
    list_all: gtk::Button,
    folder_button: gtk::Button,
    filter: gtk::Entry,
    hidden: gtk::CheckButton,
    folder: RefCell<Option<PathBuf>>,
    results: gtk::Box,
    results_title: gtk::Label,
    results_model: gio::ListStore,
    results_view: gtk::ListView,
    counted: RefCell<Option<Counted>>,
    count_timer: RefCell<Option<glib::SourceId>>,
    /// Stops the current find or list.
    job: RefCell<Arc<Cancel>>,
    /// Stops counting.
    count_job: RefCell<Arc<Cancel>>,
    /// The last match, if it was empty: the next search must go past it.
    empty_match: Cell<Option<u64>>,
}

fn toggle(label: &str, tooltip: &str) -> gtk::ToggleButton {
    gtk::ToggleButton::builder().label(label).tooltip_text(tooltip).css_classes(["flat"]).build()
}

fn icon_button(icon: &str, tooltip: &str, action: Option<&str>) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tooltip));
    b.set_action_name(action);
    b.add_css_class("flat");
    b
}

fn row(widgets: &[&gtk::Widget]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    widgets.iter().for_each(|w| b.append(*w));
    b
}

/// Starts a new job in `slot` and stops the one before it.
fn new_job(slot: &RefCell<Arc<Cancel>>) -> Arc<Cancel> {
    let job = Arc::new(Cancel::new(false));
    slot.replace(job.clone()).store(true, Ordering::Relaxed);
    job
}

impl SearchBar {
    pub fn new() -> Self {
        let find = gtk::Entry::builder().placeholder_text("Find").hexpand(true).build();
        find.update_property(&[gtk::accessible::Property::Label("Find")]);
        let replace = gtk::Entry::builder().placeholder_text("Replace with").hexpand(true).build();
        replace.update_property(&[gtk::accessible::Property::Label("Replace with")]);
        let status = gtk::Label::builder()
            .css_classes(["caption", "dim-label", "numeric"])
            .ellipsize(pango::EllipsizeMode::End)
            .width_chars(16)
            .xalign(0.0)
            .build();
        let match_case = toggle("Aa", "Match upper and lower case");
        let whole_word = toggle("W", "Whole words only");
        let regex = toggle(".*", "Regular expression");
        let scope = gtk::DropDown::from_strings(&["This Document", "Open Tabs", "Folder"]);
        scope.set_tooltip_text(Some("Where to search"));
        let list_all = gtk::Button::with_label("List All");
        let first = row(&[
            find.upcast_ref(),
            match_case.upcast_ref(),
            whole_word.upcast_ref(),
            regex.upcast_ref(),
            icon_button("go-up-symbolic", "Find previous", Some("search.previous")).upcast_ref(),
            icon_button("go-down-symbolic", "Find next", Some("search.next")).upcast_ref(),
            status.upcast_ref(),
            list_all.upcast_ref(),
            scope.upcast_ref(),
        ]);
        let replace_row = row(&[replace.upcast_ref()]);
        let folder_button = gtk::Button::builder().tooltip_text("Folder to search").build();
        let filter = gtk::Entry::builder()
            .placeholder_text("All files, or patterns like *.rs, *.toml")
            .hexpand(true)
            .build();
        let hidden = gtk::CheckButton::with_label("Hidden Files");
        let folder_row =
            row(&[folder_button.upcast_ref(), filter.upcast_ref(), hidden.upcast_ref()]);

        let results_title = gtk::Label::builder()
            .css_classes(["heading"])
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let results_model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(results_model.clone()));
        let results_view = gtk::ListView::builder()
            .model(&selection)
            .factory(&results_factory())
            .single_click_activate(true)
            .build();
        results_view.add_css_class("navigation-sidebar");
        let scroll = gtk::ScrolledWindow::builder()
            .child(&results_view)
            .min_content_height(210)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let close = icon_button("window-close-symbolic", "Close the results", None);
        let results = gtk::Box::new(gtk::Orientation::Vertical, 0);
        results.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let header = row(&[results_title.upcast_ref(), close.upcast_ref()]);
        header.set_margin_start(12);
        header.set_margin_end(6);
        header.set_margin_top(3);
        results.append(&header);
        results.append(&scroll);
        results.set_visible(false);
        let r = results.clone();
        close.connect_clicked(move |_| r.set_visible(false));

        let rows = gtk::Box::new(gtk::Orientation::Vertical, 6);
        rows.add_css_class("toolbar");
        rows.append(&first);
        rows.append(&replace_row);
        rows.append(&folder_row);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&rows);
        root.set_visible(false);
        folder_row.set_visible(false);
        Self {
            root,
            find,
            replace,
            replace_row,
            folder_row,
            status,
            match_case,
            whole_word,
            regex,
            scope,
            list_all,
            folder_button,
            filter,
            hidden,
            folder: RefCell::default(),
            results,
            results_title,
            results_model,
            results_view,
            counted: RefCell::default(),
            count_timer: RefCell::default(),
            job: RefCell::default(),
            count_job: RefCell::default(),
            empty_match: Cell::default(),
        }
    }

    pub fn results(&self) -> &gtk::Box {
        &self.results
    }

    fn query(&self) -> Query {
        Query {
            text: self.find.text().into(),
            regex: self.regex.is_active(),
            match_case: self.match_case.is_active(),
            whole_word: self.whole_word.is_active(),
        }
    }

    fn scope(&self) -> Scope {
        [Scope::Document, Scope::Tabs, Scope::Folder][self.scope.selected().min(2) as usize]
    }

    /// None, with a message on screen, if there is nothing to search for.
    fn matcher(&self) -> Option<Matcher> {
        let query = self.query();
        let result = if query.text.is_empty() { Ok(None) } else { query.compile().map(Some) };
        self.find.remove_css_class("error");
        match result {
            Ok(m) => m,
            Err(e) => {
                self.find.add_css_class("error");
                self.status.set_label(&e);
                self.status.set_tooltip_text(Some(&e));
                None
            }
        }
    }

    fn set_folder(&self, folder: PathBuf) {
        self.folder_button.set_label(&display_path(&folder));
        self.folder.replace(Some(folder));
    }
}

fn results_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .single_line_mode(true)
            .build();
        item.downcast_ref::<gtk::ListItem>().unwrap().set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let label = item.child().and_downcast::<gtk::Label>().unwrap();
        let object = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
        let entry = object.borrow::<Entry>();
        let escape = |s: &str| glib::markup_escape_text(s);
        match &*entry {
            Entry::File { name, count } => {
                label.set_markup(&format!("<b>{}</b>  {}", escape(name), escape(count)));
                label.set_margin_start(0);
                item.set_activatable(false);
            }
            Entry::Hit { hit, .. } => {
                let (p, m) = (&hit.preview, &hit.marked);
                label.set_markup(&format!(
                    "<span alpha=\"65%\">{:>5}</span>  {}<b><u>{}</u></b>{}",
                    hit.line + 1,
                    escape(&p[..m.start]),
                    escape(&p[m.clone()]),
                    escape(&p[m.end..])
                ));
                label.set_margin_start(12);
                item.set_activatable(true);
            }
        }
    });
    factory
}

impl Window {
    pub fn connect_search(self: &Rc<Self>) {
        let s = &self.search;
        let on_change = {
            let w = self.clone();
            move || w.search_changed()
        };
        let f = on_change.clone();
        s.find.connect_changed(move |_| f());
        for t in [&s.match_case, &s.whole_word, &s.regex] {
            let f = on_change.clone();
            t.connect_toggled(move |_| f());
        }
        let w = self.clone();
        s.scope.connect_selected_notify(move |_| w.scope_changed());

        let replace = gtk::Button::with_label("Replace");
        let w = self.clone();
        replace.connect_clicked(move |_| {
            w.replace_one();
        });
        s.replace_row.append(&replace);
        let all = gtk::Button::with_label("Replace All");
        let w = self.clone();
        all.connect_clicked(move |_| {
            let w = w.clone();
            glib::spawn_future_local(async move { w.replace_all().await });
        });
        s.replace_row.append(&all);
        let w = self.clone();
        s.scope.connect_selected_notify(move |_| {
            // Single replacements need a place in the text.
            replace.set_sensitive(w.search.scope() != Scope::Folder);
        });
        let w = self.clone();
        s.replace.connect_activate(move |_| {
            if w.search.scope() != Scope::Folder {
                w.replace_one();
            }
        });

        let w = self.clone();
        s.list_all.connect_clicked(move |_| w.list_all());
        let w = self.clone();
        s.filter.connect_activate(move |_| w.list_all());
        let w = self.clone();
        s.folder_button.connect_clicked(move |_| {
            let w = w.clone();
            glib::spawn_future_local(async move {
                let dialog = gtk::FileDialog::builder().title("Folder to Search").build();
                let now = w.search.folder.borrow().clone().map(gio::File::for_path);
                dialog.set_initial_folder(now.as_ref());
                if let Ok(f) = dialog.select_folder_future(Some(&w.window)).await
                    && let Some(p) = f.path()
                {
                    w.search.set_folder(p);
                }
            });
        });

        let keys = gtk::EventControllerKey::new();
        let w = self.clone();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, state| {
            let in_find = w.search.find.has_focus() || w.search.find.focus_child().is_some();
            match key {
                gdk::Key::Escape => w.close_search(),
                gdk::Key::Return | gdk::Key::KP_Enter if in_find => {
                    if w.search.scope() != Scope::Document {
                        w.list_all();
                    } else {
                        w.find_again(!state.contains(gdk::ModifierType::SHIFT_MASK));
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        s.root.add_controller(keys);

        let w = self.clone();
        s.results_view.connect_activate(move |view, position| {
            let item = view.model().and_then(|m| m.item(position));
            let Some(object) = item.and_downcast::<glib::BoxedAnyObject>() else { return };
            let (target, range) = match &*object.borrow::<Entry>() {
                Entry::Hit { target, hit } => (target.clone(), hit.range.clone()),
                Entry::File { .. } => return,
            };
            let w = w.clone();
            glib::spawn_future_local(async move { w.show_hit(target, range).await });
        });
    }

    /// Runs the commands of the Search menu.
    pub fn run_search(self: &Rc<Self>, tab: &Rc<Tab>, id: &str) -> bool {
        match id {
            "search.find" => self.open_search(tab, false, false),
            "search.replace" => self.open_search(tab, true, false),
            "search.files" => self.open_search(tab, false, true),
            "search.next" => self.find_again(true),
            "search.previous" => self.find_again(false),
            "edit.add-next" => self.add_next(tab),
            _ => return false,
        }
        true
    }

    fn open_search(self: &Rc<Self>, tab: &Rc<Tab>, replace: bool, files: bool) {
        let s = &self.search;
        let folder = tab.path().parent().map(PathBuf::from).filter(|_| !tab.unsaved.get());
        if files || s.folder.borrow().is_none() {
            let folder = folder.or_else(|| s.folder.borrow().clone());
            s.set_folder(folder.unwrap_or_else(glib::home_dir));
        }
        if s.scope() == Scope::Folder || files {
            s.scope.set_selected(if files { 2 } else { 0 });
        }
        // Replacing in files uses the same row, so it stays available.
        s.replace_row.set_visible(replace || files);
        s.root.set_visible(true);
        let selected = match tab.view.selection().main() {
            Some(c) if !c.is_empty() && c.end() - c.start() <= 200 => {
                tab.doc().borrow().text().read(c.start()..c.end()).ok()
            }
            _ => None,
        };
        if let Some(text) = selected.and_then(|t| String::from_utf8(t).ok())
            && !text.contains(['\n', '\r'])
        {
            let text = if s.regex.is_active() { regex_escape(&text) } else { text };
            s.find.set_text(&text);
        }
        s.find.grab_focus();
        s.find.select_region(0, -1);
        self.search_changed();
    }

    fn close_search(&self) {
        self.search.root.set_visible(false);
        new_job(&self.search.job);
        new_job(&self.search.count_job);
        self.tabs.borrow().iter().for_each(|t| t.view.set_matcher(None));
        if let Some(t) = self.current() {
            t.view.grab_focus();
        }
    }

    fn scope_changed(self: &Rc<Self>) {
        self.search.folder_row.set_visible(self.search.scope() == Scope::Folder);
        self.search_changed();
    }

    /// Marks the matches while the user types, and goes to the first one.
    fn search_changed(self: &Rc<Self>) {
        let s = &self.search;
        if !s.root.is_visible() {
            return;
        }
        s.status.set_label("");
        s.status.set_tooltip_text(None);
        s.counted.take();
        let matcher = s.matcher();
        self.tabs.borrow().iter().for_each(|t| t.view.set_matcher(matcher.as_ref()));
        if let Some(m) = matcher
            && s.scope() == Scope::Document
            && let Some(tab) = self.current()
        {
            let from = tab.view.selection().main().map_or(0, |c| c.start());
            self.find_from(&tab, m, from, true);
            self.count_soon();
        }
    }

    /// Call when another tab is shown or the text changed.
    pub fn search_context_changed(self: &Rc<Self>) {
        if self.search.root.is_visible() {
            if let Some(t) = self.current() {
                t.view.set_matcher(self.search.matcher().as_ref());
            }
            self.count_soon();
        }
    }

    fn find_again(self: &Rc<Self>, forward: bool) {
        let Some(tab) = self.current() else { return };
        if self.search.query().text.is_empty() {
            return self.open_search(&tab, false, false);
        }
        let Some(m) = self.search.matcher() else { return };
        let from = match tab.view.selection().main() {
            Some(c) if forward => {
                let skip = c.is_empty() && self.search.empty_match.get() == Some(c.head);
                c.end() + u64::from(skip)
            }
            Some(c) => c.start(),
            None => 0,
        };
        self.find_from(&tab, m, from, forward);
    }

    fn find_from(self: &Rc<Self>, tab: &Rc<Tab>, m: Matcher, from: u64, forward: bool) {
        let job = new_job(&self.search.job);
        let (text, revision) = tab.snapshot();
        let from = from.min(text.len());
        let (w, tab) = (self.clone(), tab.clone());
        glib::spawn_future_local(async move {
            let stop = job.clone();
            let result = blocking(move || {
                if forward { m.next(&text, from, &stop) } else { m.previous(&text, from, &stop) }
            })
            .await;
            if job.load(Ordering::Relaxed) || tab.doc().borrow().revision() != revision {
                return;
            }
            match result {
                Ok(Some((found, wrapped))) => {
                    w.search.empty_match.set(found.is_empty().then_some(found.start));
                    w.leave_preview(&tab);
                    tab.view.reveal(found.start, found.end);
                    w.show_position(wrapped.then_some(if forward {
                        "from the top"
                    } else {
                        "from the end"
                    }));
                }
                Ok(None) => w.search.status.set_label("No matches"),
                Err(e) => w.search.status.set_label(&e.to_string()),
            }
        });
    }

    fn show_position(&self, note: Option<&str>) {
        let s = &self.search;
        let Some(tab) = self.current() else { return };
        let counted = s.counted.borrow();
        let mut text = String::new();
        if let Some(c) = &*counted
            && std::ptr::eq(c.tab.as_ptr(), Rc::as_ptr(&tab))
            && c.revision == tab.doc().borrow().revision()
        {
            let total = format!("{}{}", c.starts.len(), if c.more { "+" } else { "" });
            let at =
                tab.view.selection().main().and_then(|m| c.starts.binary_search(&m.start()).ok());
            text = match at {
                Some(i) => format!("{} of {total}", i + 1),
                None if c.starts.is_empty() => "No matches".into(),
                None if c.starts.len() == 1 => "1 match".into(),
                None => format!("{total} matches"),
            };
        }
        if let Some(n) = note {
            text = if text.is_empty() { format!("Continued {n}") } else { format!("{text}, {n}") };
        }
        s.status.set_label(&text);
    }

    /// Counts the matches once the user pauses.
    fn count_soon(self: &Rc<Self>) {
        let stop = new_job(&self.search.count_job);
        if let Some(t) = self.search.count_timer.take() {
            t.remove();
        }
        let w = self.clone();
        let id = glib::timeout_add_local_once(Duration::from_millis(200), move || {
            w.search.count_timer.take();
            let (Some(tab), Some(m)) = (w.current(), w.search.matcher()) else { return };
            if w.search.scope() != Scope::Document {
                return;
            }
            let (text, revision) = tab.snapshot();
            glib::spawn_future_local(async move {
                let job = stop.clone();
                let result = blocking(move || {
                    let mut starts = vec![];
                    m.matches(&text, 0..text.len(), &job, &mut |r| {
                        starts.push(r.start);
                        starts.len() <= MAX_COUNTED
                    })
                    .map(|()| starts)
                })
                .await;
                if let Ok(mut starts) = result
                    && !stop.load(Ordering::Relaxed)
                {
                    let more = starts.len() > MAX_COUNTED;
                    starts.truncate(MAX_COUNTED);
                    let tab = Rc::downgrade(&tab);
                    w.search.counted.replace(Some(Counted { tab, revision, starts, more }));
                    w.show_position(None);
                }
            });
        });
        self.search.count_timer.replace(Some(id));
    }

    fn add_next(self: &Rc<Self>, tab: &Rc<Tab>) {
        let (snapshot, revision) = {
            let doc = tab.doc();
            let doc = doc.borrow();
            (Document::new(doc.text().clone(), doc.eol), doc.revision())
        };
        let (before, job, tab) = (tab.view.selection(), new_job(&self.search.job), tab.clone());
        let mut sel = before.clone();
        glib::spawn_future_local(async move {
            let result = blocking(move || {
                search::add_next(&snapshot, &mut sel, &job).map(|at| at.map(|at| (at, sel)))
            })
            .await;
            if let Ok(Some((_, sel))) = result
                && tab.doc().borrow().revision() == revision
                && tab.view.selection() == before
            {
                tab.view.set_selection(sel);
            }
        });
    }

    // ---- Results ----

    fn list_all(self: &Rc<Self>) {
        let w = self.clone();
        glib::spawn_future_local(async move {
            w.collect_results().await;
        });
    }

    /// Fills the list of results. Returns the files outside of tabs that
    /// contain matches, and whether everything was found.
    async fn collect_results(self: &Rc<Self>) -> Option<(Vec<PathBuf>, bool)> {
        let s = &self.search;
        let m = s.matcher()?;
        let stop = new_job(&s.job);
        s.results_model.remove_all();
        s.results.set_visible(true);
        s.results_title.set_label("Searching…");
        let (mut total, mut files, mut outside, mut complete) = (0, 0, vec![], true);
        if s.scope() != Scope::Folder {
            let tabs = if s.scope() == Scope::Tabs {
                self.tabs_in_order()
            } else {
                self.current().into_iter().collect()
            };
            for tab in tabs {
                let (m, text, job) = (m.clone(), tab.doc().borrow().text().clone(), stop.clone());
                let result = blocking(move || search::hits(&m, &text, MAX_LISTED, &job)).await;
                if stop.load(Ordering::Relaxed) {
                    return None;
                }
                match result {
                    Ok((hits, more)) if !hits.is_empty() => {
                        total += hits.len();
                        files += 1;
                        complete &= !more;
                        self.add_hits(tab.name(), &Target::Tab(Rc::downgrade(&tab)), hits, more);
                    }
                    Ok(_) => {}
                    Err(e) => self.toast(&format!("{}: {e}", tab.name())),
                }
            }
            s.results_title.set_label(&title(total, files, !complete));
            return Some((outside, complete));
        }

        let folder = s.folder.borrow().clone()?;
        let patterns = s.filter.text();
        let filter = patterns.split([',', ' ']).filter(|p| !p.is_empty()).map(String::from);
        let q = FolderQuery {
            folder: folder.clone(),
            filter: filter.collect(),
            hidden: s.hidden.is_active(),
        };
        let open = self.open_texts();
        let (dirs, job) = (self.dirs.clone(), stop.clone());
        let arrived: Arc<Mutex<Vec<FileHits>>> = Arc::default();
        let sink = arrived.clone();
        let task = blocking(move || {
            search::search_folder(&m, &q, &open, &dirs, &job, &|f| sink.lock().unwrap().push(f))
        });
        let summary: Rc<RefCell<Option<search::Summary>>> = Rc::default();
        let done = summary.clone();
        glib::spawn_future_local(async move {
            done.replace(Some(task.await));
        });
        loop {
            glib::timeout_future(Duration::from_millis(50)).await;
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            // Look first, so that nothing is missed that came at the end.
            let finished = summary.take();
            let mut new = std::mem::take(&mut *arrived.lock().unwrap());
            new.sort_by(|a, b| a.path.cmp(&b.path));
            for f in new {
                total += f.hits.len();
                files += 1;
                let name = f.path.strip_prefix(&folder).unwrap_or(&f.path).display().to_string();
                self.add_hits(name, &Target::File(f.path.clone()), f.hits, f.more);
                outside.push(f.path);
            }
            let Some(summary) = finished else {
                s.results_title.set_label(&format!("Searching… {}", plural(total, "match")));
                continue;
            };
            let mut text = title(total, files, summary.limited);
            if !summary.failed.is_empty() {
                text += &format!("; {} could not be read", plural(summary.failed.len(), "file"));
                let list: Vec<String> = summary
                    .failed
                    .iter()
                    .take(20)
                    .map(|(p, e)| format!("{}: {e}", display_path(p)))
                    .collect();
                s.results_title.set_tooltip_text(Some(&list.join("\n")));
            } else {
                s.results_title.set_tooltip_text(None);
            }
            s.results_title.set_label(&text);
            return Some((outside, !summary.limited));
        }
    }

    /// Documents whose text may differ from their file.
    fn open_texts(&self) -> HashMap<PathBuf, editor_core::text::Text> {
        let tabs = self.tabs.borrow();
        let usable = tabs.iter().filter(|t| t.loading.get().is_none());
        usable.map(|t| (t.path(), t.doc().borrow().text().clone())).collect()
    }

    fn add_hits(&self, name: String, target: &Target, hits: Vec<Hit>, more: bool) {
        let count = plural(hits.len(), "match");
        let count = if more { format!("more than {count}") } else { count };
        let mut items = vec![glib::BoxedAnyObject::new(Entry::File { name, count })];
        items.extend(
            hits.into_iter()
                .map(|hit| glib::BoxedAnyObject::new(Entry::Hit { target: target.clone(), hit })),
        );
        self.search.results_model.extend_from_slice(&items);
    }

    async fn show_hit(self: &Rc<Self>, target: Target, range: Range<u64>) {
        let tab = match target {
            Target::Tab(t) => t.upgrade(),
            Target::File(p) => self.open(p).await,
        };
        while tab.as_ref().is_some_and(|t| t.is_open() && t.loading.get().is_some()) {
            glib::timeout_future(Duration::from_millis(50)).await;
        }
        let Some(tab) = tab.filter(|t| t.is_open()) else {
            self.toast("That document has been closed");
            return;
        };
        self.select(&tab);
        // The text may have changed since the search.
        let place = {
            let doc = tab.doc();
            let doc = doc.borrow();
            let fix = |at: u64| doc.char_boundary(at.min(doc.text().len())).unwrap_or(0);
            (fix(range.start), fix(range.end))
        };
        self.leave_preview(&tab);
        tab.view.reveal(place.0, place.1);
    }

    // ---- Replacing ----

    fn replace_one(self: &Rc<Self>) {
        let (Some(tab), Some(m)) = (self.current(), self.search.matcher()) else { return };
        let with = m.replacement(&self.search.replace.text(), tab.doc().borrow().eol);
        if let Some(c) = tab.view.selection().main() {
            let range = c.start()..c.end();
            let edit = m.replace_one(tab.doc().borrow().text(), range, &with);
            if let Ok(Some(edit)) = edit {
                let end = edit.start + edit.text.len() as u64;
                tab.view.edit(|d, s| {
                    let before = s.clone();
                    d.edit(&[edit], &before, EditKind::Other)?;
                    *s = Selection::caret(Caret::at(end));
                    Ok(())
                });
            }
        }
        self.find_again(true);
    }

    async fn replace_all(self: &Rc<Self>) {
        let Some(m) = self.search.matcher() else { return };
        let template = self.search.replace.text().to_string();
        let tabs = match self.search.scope() {
            Scope::Document => self.current().into_iter().collect(),
            Scope::Tabs => self.tabs_in_order(),
            Scope::Folder => return self.replace_in_folder(m, template).await,
        };
        let (mut total, mut changed) = (0, 0);
        for tab in &tabs {
            let n = self.replace_in_tab(tab, &m, &template).await;
            total += n;
            changed += usize::from(n > 0);
        }
        self.toast(&if tabs.len() > 1 {
            format!("Replaced {} in {}", plural(total, "match"), plural(changed, "document"))
        } else {
            format!("Replaced {}", plural(total, "match"))
        });
        self.search_context_changed();
    }

    async fn replace_in_tab(&self, tab: &Rc<Tab>, m: &Matcher, template: &str) -> usize {
        let (text, revision, eol) = {
            let doc = tab.doc();
            let doc = doc.borrow();
            if doc.read_only {
                self.toast(&format!("{} is read-only", tab.name()));
                return 0;
            }
            (doc.text().clone(), doc.revision(), doc.eol)
        };
        let (m, with) = (m.clone(), m.replacement(template, eol));
        let stop = new_job(&self.search.job);
        let result = blocking(move || m.replace_all(&text, &with, &stop)).await;
        let edits = match result {
            Ok(e) if e.is_empty() => return 0,
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => return 0,
            Err(e) => {
                self.toast(&format!("{}: {e}", tab.name()));
                return 0;
            }
        };
        if tab.doc().borrow().revision() != revision {
            self.toast(&format!("{} was changed meanwhile; nothing was replaced", tab.name()));
            return 0;
        }
        apply(tab, &edits);
        edits.len()
    }

    async fn replace_in_folder(self: &Rc<Self>, m: Matcher, template: String) {
        // Show what would be changed, then ask.
        let Some((files, complete)) = self.collect_results().await else { return };
        if files.is_empty() {
            return;
        }
        if !complete {
            self.toast("Too many matches to replace at once. Search in fewer files.");
            return;
        }
        let title = format!("Replace in {}?", plural(files.len(), "File"));
        let text = "All matches in the list will be replaced. The old version of each file is \
                    kept in the backups folder. Open documents are changed in their tabs.";
        if !self.confirm(&title, text, "Replace").await {
            return;
        }
        let (mut total, mut changed, mut failed) = (0, 0, vec![]);
        for path in files {
            let n = match self.tab_for(&path) {
                Some(tab) => self.replace_in_tab(&tab, &m, &template).await,
                None => {
                    let (m, template, dirs) = (m.clone(), template.clone(), self.dirs.clone());
                    let p = path.clone();
                    let result = blocking(move || {
                        search::replace_in_file(&m, &template, &p, &dirs, &Cancel::new(false))
                    })
                    .await;
                    result.unwrap_or_else(|e| {
                        failed.push(format!("{}: {e}", display_path(&path)));
                        0
                    })
                }
            };
            total += n;
            changed += usize::from(n > 0);
        }
        self.search.results_model.remove_all();
        let done = format!("Replaced {} in {}", plural(total, "match"), plural(changed, "file"));
        self.search.results_title.set_label(&done);
        if !failed.is_empty() {
            let shown = failed.iter().take(15).cloned().collect::<Vec<_>>().join("\n");
            let dialog = adw::AlertDialog::new(
                Some(&format!("{} Not Changed", plural(failed.len(), "File"))),
                Some(&shown),
            );
            dialog.add_response("close", "Close");
            self.show_dialog(&dialog);
        }
    }
}

/// Applies edits as one undo step and keeps the caret in its place.
fn apply(tab: &Tab, edits: &[Edit]) {
    tab.view.edit(|d, s| {
        let before = s.clone();
        d.edit(edits, &before, EditKind::Other)?;
        let head = before.main().map_or(0, |c| c.head);
        *s = Selection::caret(Caret::at(map_offset(edits, head, false)));
        Ok(())
    });
}

fn title(total: usize, files: usize, limited: bool) -> String {
    let text = format!("{} in {}", plural(total, "match"), plural(files, "file"));
    if limited { format!("More than {text}; the list is not complete") } else { text }
}

fn regex_escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if r"\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
