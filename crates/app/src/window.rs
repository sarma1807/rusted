//! The main window: tabs, menus, status bar and actions.

use crate::{
    compare::Compare,
    files::Saved,
    identity,
    language::language_menu,
    menu,
    palette::Palette,
    preview::format_of,
    properties::grouped,
    search::SearchBar,
    split::Split,
    tab::{Tab, Trouble, display_path},
    view::DiffAction,
};
use adw::prelude::*;
use editor_core::{
    commands,
    document::{Document, Eol},
    encoding::{self, Encoding},
    hidden, ops,
    selection::Selection,
    settings::{Settings, Theme},
    store::{self, Dirs, Session, Versioned},
};
use gtk::{gdk, gio, glib, pango};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

pub struct Window {
    pub window: adw::ApplicationWindow,
    pub tab_view: adw::TabView,
    pub split: Split,
    pub compare: Compare,
    title: adw::WindowTitle,
    toasts: adw::ToastOverlay,
    pub search: SearchBar,
    menu_button: gtk::MenuButton,
    preview_button: gtk::Button,
    recent_menu: gio::Menu,
    context_menu: gio::Menu,
    position: gtk::Button,
    info: gtk::Label,
    pub language_button: gtk::MenuButton,
    encoding_button: gtk::MenuButton,
    eol_button: gtk::MenuButton,
    mode_button: gtk::Button,
    /// Typing replaces text; the same for all tabs and never stored.
    overwrite: Cell<bool>,
    pub tabs: RefCell<Vec<Rc<Tab>>>,
    pub settings: RefCell<Versioned<Settings>>,
    pub session: RefCell<Versioned<Session>>,
    pub dirs: Dirs,
    pub last_folder: RefCell<Option<PathBuf>>,
    pub session_ready: Cell<bool>,
    pub quitting: Cell<bool>,
    closed: RefCell<Vec<PathBuf>>,
    autosave_timer: RefCell<Option<glib::SourceId>>,
    view_actions: gio::SimpleActionGroup,
    edit_actions: gio::SimpleActionGroup,
    /// Open dialogs, the newest last; see popup.rs.
    pub dialogs: RefCell<Vec<adw::Dialog>>,
    pub focus_before: glib::WeakRef<gtk::Widget>,
}

/// Runs `f` with the window and a value, as an asynchronous task.
macro_rules! spawn {
    ($window:expr, |$w:ident| $body:expr) => {{
        let $w = $window.clone();
        glib::spawn_future_local(async move {
            $body;
        });
    }};
}

fn status_button(tooltip: &str) -> gtk::MenuButton {
    gtk::MenuButton::builder()
        .tooltip_text(tooltip)
        .direction(gtk::ArrowType::Up)
        .css_classes(["flat", "caption"])
        .build()
}

/// Describes the character at `at`, if it cannot be seen.
fn hidden_name(doc: &Document, at: u64) -> Option<String> {
    let end = ops::next_char(doc, at).ok()?;
    let c = hidden::find(&String::from_utf8_lossy(&doc.text().read(at..end).ok()?))?;
    Some(format!("U+{:04X} {}", u32::from(c), hidden::name(c)?))
}

impl Window {
    pub fn new(app: &adw::Application, dirs: Dirs) -> Rc<Self> {
        let settings = store::load_settings(&dirs);
        let session = store::load_session(&dirs);
        let tab_view = adw::TabView::new();
        tab_view.set_shortcuts(adw::TabViewShortcuts::empty());
        let tab_bar = adw::TabBar::builder().view(&tab_view).autohide(false).build();
        let title = adw::WindowTitle::new(identity::DISPLAY_NAME, "");
        let recent_menu = gio::Menu::new();
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text("Main menu")
            .build();
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let open = gtk::Button::from_icon_name("document-open-symbolic");
        open.set_tooltip_text(Some("Open"));
        open.set_action_name(Some("file.open"));
        let new = gtk::Button::from_icon_name("tab-new-symbolic");
        new.set_tooltip_text(Some("New tab"));
        new.set_action_name(Some("file.new"));
        header.pack_start(&open);
        header.pack_start(&new);
        header.pack_end(&menu_button);
        let preview_button =
            gtk::Button::builder().action_name("view.preview").visible(false).build();
        header.pack_end(&preview_button);

        let position = gtk::Button::builder()
            .tooltip_text("Go to line")
            .action_name("search.line")
            .css_classes(["flat", "caption", "numeric"])
            .build();
        let info = gtk::Label::builder()
            .css_classes(["caption", "dim-label", "numeric"])
            .ellipsize(pango::EllipsizeMode::End)
            .hexpand(true)
            .xalign(0.0)
            .build();
        let language_button = status_button("Language");
        language_button.set_menu_model(Some(&language_menu()));
        let encoding_button = status_button("Encoding");
        encoding_button.set_menu_model(Some(&encoding_menu()));
        let eol_button = status_button("Line endings");
        let eol_menu = gio::Menu::new();
        eol_menu.append(Some("Unix (LF)"), Some("doc.eol::lf"));
        eol_menu.append(Some("Windows (CR LF)"), Some("doc.eol::crlf"));
        eol_button.set_menu_model(Some(&eol_menu));
        // Clicking it leaves the focus in the text.
        let mode_button = gtk::Button::builder()
            .label("INS")
            .css_classes(["flat", "caption"])
            .focus_on_click(false)
            .margin_start(6)
            .build();
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        status.add_css_class("toolbar");
        status.append(&position);
        status.append(&info);
        status.append(&language_button);
        status.append(&encoding_button);
        // Without room for the mode, its gap goes too.
        let last = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        last.append(&eol_button);
        last.append(&crate::if_room::IfRoom::new(&mode_button));
        status.append(&last);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tab_view.set_vexpand(true);
        content.append(&tab_view);
        let split = Split::new();
        content.append(&split.area);
        let search = SearchBar::new();
        content.append(search.results());
        content.append(&search.root);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&content));
        let frame = adw::ToolbarView::new();
        frame.add_top_bar(&header);
        frame.add_top_bar(&tab_bar);
        frame.set_content(Some(&toasts));
        frame.add_bottom_bar(&status);
        frame.set_top_bar_style(adw::ToolbarStyle::RaisedBorder);
        frame.set_bottom_bar_style(adw::ToolbarStyle::RaisedBorder);

        let (width, height) = match (session.value.width, session.value.height) {
            (w, h) if w > 0 && h > 0 => (w, h),
            _ => (1000, 700),
        };
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(identity::DISPLAY_NAME)
            .default_width(width)
            .default_height(height)
            .maximized(session.value.maximized)
            .width_request(360)
            .height_request(294)
            .content(&frame)
            .build();

        let context_menu = gio::Menu::new();

        let notes: Vec<_> =
            [settings.note.clone(), session.note.clone()].into_iter().flatten().collect();
        let this = Rc::new(Self {
            window,
            tab_view,
            split,
            compare: Compare::default(),
            title,
            toasts,
            search,
            menu_button,
            preview_button,
            recent_menu,
            context_menu,
            position,
            info,
            language_button,
            encoding_button,
            eol_button,
            mode_button,
            overwrite: Cell::default(),
            tabs: RefCell::default(),
            settings: settings.into(),
            session: session.into(),
            dirs,
            last_folder: RefCell::default(),
            session_ready: Cell::default(),
            quitting: Cell::default(),
            closed: RefCell::default(),
            autosave_timer: RefCell::default(),
            view_actions: gio::SimpleActionGroup::new(),
            edit_actions: gio::SimpleActionGroup::new(),
            dialogs: RefCell::default(),
            focus_before: glib::WeakRef::new(),
        });
        this.connect();
        this.connect_search();
        this.connect_split();
        this.add_actions(app);
        this.apply_settings();
        this.update_recent_menu();
        for n in notes {
            this.toast(&n);
        }
        this
    }

    fn connect(self: &Rc<Self>) {
        let w = self.clone();
        self.mode_button.connect_clicked(move |_| w.toggle_overwrite());
        let w = self.clone();
        self.tab_view.connect_selected_page_notify(move |_| {
            w.update_split();
            // A click on a button in a column has the focus already.
            if let Some(t) = w.current().filter(|t| !t.has_focus()) {
                t.grab_focus();
            }
            w.update_status();
            w.search_context_changed();
        });
        let w = self.clone();
        self.tab_view.connect_close_page(move |_, page| {
            // Pages without a tab are already being removed.
            if let Some(tab) = w.tab_of(page) {
                spawn!(w, |w| w.confirm_close(&tab).await);
            }
            glib::Propagation::Stop
        });
        let w = self.clone();
        self.tab_view.connect_page_reordered(move |_, _, _| {
            w.update_split();
            w.save_session();
        });

        let w = self.clone();
        self.window.connect_close_request(move |_| {
            spawn!(w, |w| w.quit().await);
            glib::Propagation::Stop
        });
        let w = self.clone();
        self.window.connect_is_active_notify(move |window| {
            let tabs = w.tabs.borrow().clone();
            if window.is_active() {
                tabs.iter().for_each(|t| w.check_file(t));
            }
            w.window_active_changed(window.upcast_ref());
        });

        // Only known once the desktop has done it, and it can do it by itself.
        let w = self.clone();
        self.window.connect_fullscreened_notify(move |_| w.sync_action_states());

        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let w = self.clone();
        drop.connect_drop(move |_, value, _, _| {
            let Ok(files) = value.get::<gdk::FileList>() else { return false };
            let paths: Vec<_> = files.files().iter().filter_map(|f| f.path()).collect();
            spawn!(w, |w| {
                for p in paths {
                    w.open(p).await;
                }
            });
            true
        });
        drop.set_propagation_phase(gtk::PropagationPhase::Capture);
        self.window.add_controller(drop);

        let style = adw::StyleManager::default();
        let w = self.clone();
        style.connect_dark_notify(move |_| w.apply_palette());
        let w = self.clone();
        style.connect_high_contrast_notify(move |_| w.apply_palette());

        // Log-out and `kill` end the app as cleanly as closing the window.
        for signal in [1, 2, 15] {
            let w = self.clone();
            glib_unix::unix_signal_add_local(signal, move || {
                spawn!(w, |w| w.quit().await);
                glib::ControlFlow::Continue
            });
        }
    }

    // ---- Tabs ----

    pub fn add_tab(self: &Rc<Self>, tab: Rc<Tab>) -> Rc<Tab> {
        let page = match self.tab_view.selected_page() {
            Some(p) if self.session_ready.get() => self.tab_view.add_page(&tab.holder, Some(&p)),
            _ => self.tab_view.append(&tab.holder),
        };
        tab.page.replace(Some(page));
        self.tabs.borrow_mut().push(tab.clone());
        self.apply_to_view(&tab, &self.editor_font(), &self.palette());
        tab.view.set_context_menu(&self.context_menu);
        self.set_up_language(&tab);

        let (w, weak) = (self.clone(), Rc::downgrade(&tab));
        tab.view.connect_local("text-changed", false, move |_| {
            if let Some(t) = weak.upgrade() {
                w.text_changed(&t);
                w.search_context_changed();
            }
            None
        });
        let w = self.clone();
        tab.view.connect_local("selection-changed", false, move |_| {
            w.update_status();
            None
        });
        let w = self.clone();
        tab.view.connect_local("failed", false, move |args| {
            w.toast(args[1].get().unwrap());
            None
        });
        let w = self.clone();
        tab.view.connect_local("zoom", false, move |args| {
            w.zoom(args[1].get().unwrap());
            None
        });
        let (w, weak) = (self.clone(), Rc::downgrade(&tab));
        tab.view.connect_local("diff-action", false, move |args| {
            if let Some(t) = weak.upgrade() {
                let action = DiffAction::from_signal(args[2].get().unwrap());
                w.diff_action(&t, args[1].get().unwrap(), action);
            }
            None
        });
        let (w, weak) = (self.clone(), Rc::downgrade(&tab));
        tab.view.vertical().connect_value_changed(move |_| {
            if let Some(t) = weak.upgrade() {
                w.columns_follow(&t);
            }
        });
        let (w, weak) = (self.clone(), Rc::downgrade(&tab));
        tab.banner.connect_button_clicked(move |_| {
            if let Some(t) = weak.upgrade() {
                spawn!(w, |w| w.banner_clicked(&t).await);
            }
        });
        tab.update_title();
        self.update_split();
        tab
    }

    fn tab_of(&self, page: &adw::TabPage) -> Option<Rc<Tab>> {
        self.tabs.borrow().iter().find(|t| t.page.borrow().as_ref() == Some(page)).cloned()
    }

    pub fn current(&self) -> Option<Rc<Tab>> {
        self.tab_of(&self.tab_view.selected_page()?)
    }

    pub fn tabs_in_order(&self) -> Vec<Rc<Tab>> {
        (0..self.tab_view.n_pages())
            .filter_map(|i| self.tab_of(&self.tab_view.nth_page(i)))
            .collect()
    }

    pub fn select(&self, tab: &Tab) {
        if let Some(p) = &*tab.page.borrow() {
            self.tab_view.set_selected_page(p);
        }
        tab.grab_focus();
        self.update_status();
    }

    /// Opening a file replaces an unused new tab.
    pub fn close_blank_except(self: &Rc<Self>, keep: &Rc<Tab>) {
        let blank: Vec<_> = self
            .tabs
            .borrow()
            .iter()
            .filter(|t| t.is_blank() && !Rc::ptr_eq(t, keep))
            .cloned()
            .collect();
        for tab in blank {
            let page = tab.page.borrow().clone().unwrap();
            // Out of the list first, so that nothing is asked.
            self.tabs.borrow_mut().retain(|t| !Rc::ptr_eq(t, &tab));
            self.tab_view.close_page(&page);
            self.remove_tab(&tab);
        }
    }

    fn remove_tab(self: &Rc<Self>, tab: &Rc<Tab>) {
        let Some(page) = tab.page.take() else { return };
        self.tabs.borrow_mut().retain(|t| !Rc::ptr_eq(t, tab));
        self.tab_view.close_page_finish(&page, true);
        self.discard_recovery(tab);
        if let Some(id) = tab.first_save.take() {
            id.remove();
        }
        self.update_split();
        self.save_session();
        self.update_status();
    }

    async fn confirm_close(self: &Rc<Self>, tab: &Rc<Tab>) {
        tab.save_done().await;
        let Some(page) = tab.page.borrow().clone() else { return };
        let unsaved = tab.unsaved.get();
        if (unsaved && !tab.is_empty()) || (!unsaved && tab.is_modified()) {
            let dialog = adw::AlertDialog::new(
                Some("Save Changes?"),
                Some(&if unsaved {
                    format!("“{}” has not been saved to a permanent place.", tab.name())
                } else {
                    format!("“{}” has changes that are not saved.", tab.name())
                }),
            );
            dialog.add_responses(&[("cancel", "Cancel"), ("discard", "Discard"), ("save", "Save")]);
            dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
            dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("save"));
            dialog.set_close_response("cancel");
            let choice = self.ask(&dialog).await;
            let close = match choice.as_str() {
                "discard" => {
                    // An auto-save may have started behind the question.
                    tab.save_done().await;
                    true
                }
                // Text typed during the save would be lost.
                "save" => self.save_or_ask(tab).await == Saved::Yes && !tab.is_modified(),
                _ => false,
            };
            if !close {
                self.tab_view.close_page_finish(&page, false);
                return;
            }
        }
        if tab.unsaved.get() {
            let _ = std::fs::remove_file(tab.path());
        } else {
            self.closed.borrow_mut().push(tab.path());
        }
        self.remove_tab(tab);
        if self.tabs.borrow().is_empty() && !self.quitting.get() {
            self.new_tab();
        }
    }

    // ---- Appearance ----

    pub fn apply_settings(self: &Rc<Self>) {
        let theme = self.settings.borrow().value.theme;
        adw::StyleManager::default().set_color_scheme(match theme {
            Theme::FollowSystem => adw::ColorScheme::Default,
            Theme::Light => adw::ColorScheme::ForceLight,
            Theme::Dark => adw::ColorScheme::ForceDark,
        });
        let (font, palette) = (self.editor_font(), self.palette());
        for t in self.tabs.borrow().iter() {
            self.apply_to_view(t, &font, &palette);
            self.update_preview(t);
        }
        self.start_autosave_timer();
        self.sync_action_states();
    }

    /// Changes settings, applies them and stores them.
    pub fn change_settings(self: &Rc<Self>, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings.borrow_mut().value);
        self.apply_settings();
        let result = self.settings.borrow().save();
        if let Err(e) = result {
            self.toast(&format!("The settings could not be saved: {e}"));
        }
    }

    /// Shows changes of the text or the looks in an open preview.
    pub fn update_preview(self: &Rc<Self>, tab: &Rc<Tab>) {
        if tab.preview.borrow().is_some() {
            let tab = tab.clone();
            spawn!(self, |w| w.render_preview(&tab).await);
        }
    }

    pub fn palette(&self) -> Palette {
        let style = adw::StyleManager::default();
        Palette::load(style.is_dark(), style.is_high_contrast())
    }

    fn apply_palette(self: &Rc<Self>) {
        let p = self.palette();
        for t in self.tabs.borrow().iter() {
            t.view.set_palette(p.clone());
            self.update_preview(t);
        }
    }

    /// The chosen font at the size it is shown.
    pub fn editor_font(&self) -> pango::FontDescription {
        let s = &self.settings.borrow().value;
        let mut font = pango::FontDescription::from_string(&s.font);
        // Columns need a fixed-width font, also if the chosen one is missing.
        let family = font.family().unwrap_or_default();
        font.set_family(&format!("{family},monospace"));
        let size = if font.size() > 0 { font.size() } else { 14 * pango::SCALE };
        font.set_size((size + s.zoom * pango::SCALE).clamp(4 * pango::SCALE, 72 * pango::SCALE));
        font
    }

    fn apply_to_view(&self, tab: &Tab, font: &pango::FontDescription, palette: &Palette) {
        let s = &self.settings.borrow().value;
        tab.view.set_font(font);
        tab.view.set_options(s.line_numbers, s.highlight_current_line, s.insert_spaces);
        tab.view.set_wrap(s.word_wrap);
        tab.view.set_show_hidden(s.show_hidden);
        tab.view.set_overwrite(self.overwrite.get());
        tab.view.set_palette(palette.clone());
        tab.doc().borrow_mut().tab_width = u64::from(s.tab_width.max(1));
    }

    fn toggle_overwrite(&self) {
        self.overwrite.set(!self.overwrite.get());
        for t in self.tabs.borrow().iter() {
            t.view.set_overwrite(self.overwrite.get());
        }
        self.sync_action_states();
        self.update_status();
    }

    pub fn zoom(self: &Rc<Self>, by: i32) {
        self.change_settings(|s| s.zoom = if by == 0 { 0 } else { (s.zoom + by).clamp(-7, 60) });
    }

    fn start_autosave_timer(self: &Rc<Self>) {
        if let Some(t) = self.autosave_timer.take() {
            t.remove();
        }
        let seconds = self.settings.borrow().value.autosave_interval_secs.max(5);
        let w = Rc::downgrade(self);
        let id = glib::timeout_add_seconds_local(seconds, move || {
            let Some(w) = w.upgrade() else { return glib::ControlFlow::Break };
            // Even without auto-save, changes go to a recovery file.
            let real = w.settings.borrow().value.autosave_on_timer;
            spawn!(w, |w| w.autosave_all(real).await);
            glib::ControlFlow::Continue
        });
        self.autosave_timer.replace(Some(id));
    }

    pub fn toast(&self, text: &str) {
        let toast = adw::Toast::builder().title(text).use_markup(false).timeout(4).build();
        self.toasts.add_toast(toast);
    }

    pub fn update_status(&self) {
        let Some(tab) = self.current() else { return };
        let name = tab.name();
        let folder = tab.path().parent().map(display_path).unwrap_or_default();
        let title = format!("{} - {name}", identity::DISPLAY_NAME);
        self.title.set_title(&title);
        self.title.set_subtitle(if tab.unsaved.get() { "New document" } else { &folder });
        self.window.set_title(Some(&title));
        let doc = tab.doc();
        let doc = doc.borrow();
        let text = doc.text();
        let mut info = vec![];
        let place = match tab.view.selection() {
            Selection::Block(b) => {
                let ((l0, l1), (c0, c1)) = (b.lines(), b.cols());
                info.push(format!("{} × {} column block", l1 - l0 + 1, c1 - c0));
                Some(b.head)
            }
            Selection::Carets(c, main) => {
                if c.len() > 1 {
                    info.push(format!("{} cursors", c.len()));
                }
                let bytes: u64 = c.iter().map(|c| c.end() - c.start()).sum();
                if bytes > 0 && bytes <= 1 << 20 {
                    let count: usize = c
                        .iter()
                        .filter_map(|c| text.read(c.start()..c.end()).ok())
                        .map(|d| String::from_utf8_lossy(&d).chars().count())
                        .sum();
                    info.push(format!("{count} selected"));
                } else if bytes > 0 {
                    info.push(format!("{} MB selected", bytes >> 20));
                }
                if self.settings.borrow().value.show_hidden {
                    info.extend(hidden_name(&doc, c[main].start()));
                }
                doc.place_of(c[main].head).ok()
            }
        };
        let (line, col) = place.map_or((0, 0), |(line, col)| (line + 1, col + 1));
        let previewing = tab.preview.borrow().is_some();
        self.preview_button.set_visible(format_of(&tab).is_some());
        let (icon, tip) = if previewing {
            info.clear();
            self.position.set_label("Preview");
            ("document-edit-symbolic", "Back to the Text")
        } else {
            self.position.set_label(&format!("Ln {line}, Col {col}"));
            ("view-reveal-symbolic", "Rendered Preview")
        };
        self.preview_button.set_icon_name(icon);
        self.preview_button.set_tooltip_text(Some(tip));
        if let Some(i) = self.compare_info() {
            info.insert(0, i);
        }
        info.push(match tab.loading.get() {
            Some(p) => format!("Reading file… {p}%"),
            None if text.lines() == 1 => "1 line".into(),
            None => format!("{} lines", grouped(text.lines())),
        });
        self.info.set_label(&info.join("  ·  "));
        self.encoding_button.set_label(tab.encoding.get().name());
        self.eol_button.set_label(if doc.eol == Eol::Lf { "LF" } else { "CRLF" });
        let (label, tip) = if self.overwrite.get() {
            ("OVR", "Typing replaces text; click to insert")
        } else {
            ("INS", "Typing inserts text; click to overwrite")
        };
        self.mode_button.set_label(label);
        self.mode_button.set_tooltip_text(Some(tip));
        self.mode_button.set_visible(!previewing);
        self.update_language_button(&tab);
    }

    pub fn update_recent_menu(&self) {
        self.recent_menu.remove_all();
        for p in &self.session.borrow().value.recent {
            let item = gio::MenuItem::new(Some(&display_path(p).replace('_', "__")), None);
            let target = p.to_string_lossy().to_variant();
            item.set_action_and_target_value(Some("file.open-recent"), Some(&target));
            self.recent_menu.append_item(&item);
        }
    }

    // ---- Actions ----

    fn add_actions(self: &Rc<Self>, app: &adw::Application) {
        for prefix in ["file", "edit", "search", "view", "app"] {
            let group = match prefix {
                "view" => self.view_actions.clone(),
                "edit" => self.edit_actions.clone(),
                _ => gio::SimpleActionGroup::new(),
            };
            for cmd in commands::ALL.iter().filter(|c| c.id.starts_with(&format!("{prefix}."))) {
                let name = &cmd.id[prefix.len() + 1..];
                let toggle = matches!(
                    cmd.id,
                    "edit.overwrite"
                        | "view.split"
                        | "view.compare"
                        | "view.wrap"
                        | "view.line-numbers"
                        | "view.show-hidden"
                        | "view.fullscreen"
                );
                let action = if toggle {
                    gio::SimpleAction::new_stateful(name, None, &false.to_variant())
                } else {
                    gio::SimpleAction::new(name, None)
                };
                let w = self.clone();
                action.connect_activate(move |_, _| w.run(cmd.id));
                if prefix == "app" {
                    app.add_action(&action);
                } else {
                    group.add_action(&action);
                }
            }
            match prefix {
                "file" => {
                    let recent =
                        gio::SimpleAction::new("open-recent", Some(glib::VariantTy::STRING));
                    let w = self.clone();
                    recent.connect_activate(move |_, p| {
                        let path = PathBuf::from(p.unwrap().str().unwrap());
                        spawn!(w, |w| w.open(path).await);
                    });
                    group.add_action(&recent);
                }
                "view" => {
                    let theme = gio::SimpleAction::new_stateful(
                        "theme",
                        Some(glib::VariantTy::STRING),
                        &"system".to_variant(),
                    );
                    let w = self.clone();
                    theme.connect_activate(move |_, t| {
                        let theme = match t.and_then(|t| t.str()) {
                            Some("light") => Theme::Light,
                            Some("dark") => Theme::Dark,
                            _ => Theme::FollowSystem,
                        };
                        w.change_settings(|s| s.theme = theme);
                    });
                    group.add_action(&theme);
                }
                _ => {}
            }
            if prefix != "app" {
                self.window.insert_action_group(prefix, Some(&group));
            }
        }
        let doc = gio::SimpleActionGroup::new();
        for name in ["eol", "reopen", "convert", "language"] {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            let w = self.clone();
            action.connect_activate(move |_, v| {
                w.change_document(name, v.and_then(|v| v.str()).unwrap_or_default());
            });
            doc.add_action(&action);
        }
        self.window.insert_action_group("doc", Some(&doc));
        self.apply_shortcuts();
    }

    /// Turns all shortcuts off, to let the user press any keys.
    pub fn suspend_shortcuts(&self) {
        let app = self.window.application().unwrap();
        commands::ALL.iter().for_each(|c| app.set_accels_for_action(c.id, &[]));
    }

    pub fn apply_shortcuts(&self) {
        let app = self.window.application().unwrap();
        let custom = &self.settings.borrow().value.shortcuts;
        for cmd in commands::ALL {
            let keys = commands::keys(cmd, custom);
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            app.set_accels_for_action(cmd.id, &keys);
        }
        let main = menu::main_menu(&self.recent_menu, custom);
        self.menu_button.set_menu_model(Some(&main));
        menu::fill_context_menu(&self.context_menu, custom);
    }

    pub fn sync_action_states(&self) {
        let s = &self.settings.borrow().value;
        let theme = match s.theme {
            Theme::FollowSystem => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        for (name, state) in [
            ("split", self.split.is_on().to_variant()),
            ("compare", self.comparing().to_variant()),
            ("wrap", s.word_wrap.to_variant()),
            ("line-numbers", s.line_numbers.to_variant()),
            ("show-hidden", s.show_hidden.to_variant()),
            ("theme", theme.to_variant()),
            ("fullscreen", self.window.is_fullscreen().to_variant()),
        ] {
            let action = self.view_actions.lookup_action(name);
            if let Some(a) = action.and_downcast_ref::<gio::SimpleAction>() {
                a.set_state(&state);
            }
        }
        let action = self.edit_actions.lookup_action("overwrite");
        if let Some(a) = action.and_downcast_ref::<gio::SimpleAction>() {
            a.set_state(&self.overwrite.get().to_variant());
        }
    }

    /// Called when another app gets the focus.
    pub fn focus_left(self: &Rc<Self>) {
        if !self.quitting.get() && self.settings.borrow().value.autosave_on_focus_loss {
            spawn!(self, |w| w.autosave_all(true).await);
        }
    }

    /// Runs any command by its id.
    pub fn run(self: &Rc<Self>, id: &'static str) {
        // Copy, paste and so on act on a text field while it has the focus.
        let focus = gtk::prelude::GtkWindowExt::focus(&self.top_window());
        if let Some(field) = focus.filter(|f| f.is::<gtk::Text>() || f.is::<gtk::TextView>())
            && id.starts_with("edit.")
        {
            let action = match id {
                "edit.cut" => "clipboard.cut",
                "edit.copy" => "clipboard.copy",
                "edit.paste" => "clipboard.paste",
                "edit.select-all" => "selection.select-all",
                "edit.undo" => "text.undo",
                "edit.redo" => "text.redo",
                "edit.overwrite" => {
                    // Text fields have a mode of their own.
                    field.emit_by_name::<()>("toggle-overwrite", &[]);
                    return;
                }
                _ => return,
            };
            let _ = field.activate_action(action, None);
            return;
        }
        // An open dialog must not let commands change the text behind it.
        if !self.dialogs.borrow().is_empty() && id != "file.quit" {
            return;
        }
        let Some(tab) = self.current() else { return };
        if tab.preview.borrow().is_some() {
            // Searching happens in the text; editing needs it to be visible.
            if id.starts_with("edit.") {
                return;
            }
            if id.starts_with("search.") {
                self.leave_preview(&tab);
            }
        }
        match id {
            "view.preview" if self.comparing() => {
                self.toast("The preview is not available while comparing files");
            }
            "view.preview" => spawn!(self, |w| w.toggle_preview(&tab).await),
            "file.new" => {
                self.new_tab();
            }
            "file.open" => spawn!(self, |w| w.choose_files().await),
            "file.save" => spawn!(self, |w| w.save_or_ask(&tab).await),
            "file.save-as" => spawn!(self, |w| w.save_as(&tab).await),
            "file.save-all" => {
                let tabs = self.tabs_in_order();
                spawn!(self, |w| {
                    // Until a running save ends, it is not known which
                    // version the file holds.
                    w.saves_done().await;
                    for t in tabs.iter().filter(|t| t.is_modified()) {
                        // New documents are safe already; do not ask for each.
                        w.save(t, None).await;
                    }
                });
            }
            "file.reload" => spawn!(self, |w| w.ask_reload(&tab).await),
            "file.properties" => spawn!(self, |w| w.show_properties(&tab).await),
            "file.close" => self.tab_view.close_page(tab.page.borrow().as_ref().unwrap()),
            "file.reopen" => {
                let last = self.closed.borrow_mut().pop();
                if let Some(p) = last {
                    spawn!(self, |w| w.open(p).await);
                }
            }
            "file.quit" => spawn!(self, |w| w.quit().await),
            "edit.overwrite" => self.toggle_overwrite(),
            "edit.column-insert" => self.show_column_insert(&tab),
            "search.line" => self.show_go_to_line(&tab),
            "view.compare" => self.toggle_compare(),
            "edit.copy-left"
            | "edit.copy-right"
            | "search.next-difference"
            | "search.previous-difference" => self.run_compare(id),
            "view.split" => self.toggle_split(),
            "view.wrap" => self.change_settings(|s| s.word_wrap = !s.word_wrap),
            "view.show-hidden" => self.change_settings(|s| s.show_hidden = !s.show_hidden),
            "view.line-numbers" => self.change_settings(|s| s.line_numbers = !s.line_numbers),
            "view.zoom-in" => self.zoom(1),
            "view.zoom-out" => self.zoom(-1),
            "view.zoom-reset" => self.zoom(0),
            "view.next-tab" => {
                if !self.tab_view.select_next_page() {
                    self.tab_view.set_selected_page(&self.tab_view.nth_page(0));
                }
            }
            "view.previous-tab" => {
                if !self.tab_view.select_previous_page() {
                    let last = self.tab_view.n_pages() - 1;
                    self.tab_view.set_selected_page(&self.tab_view.nth_page(last));
                }
            }
            "view.fullscreen" => {
                self.window.set_fullscreened(!self.window.is_fullscreen());
            }
            "app.menu" => self.menu_button.popup(),
            "app.preferences" => self.show_preferences(),
            "app.shortcuts" => self.show_shortcuts(),
            "app.about" => {
                crate::show_about(self);
            }
            _ if self.run_search(&tab, id) => {}
            _ => {
                tab.view.run(id);
            }
        }
    }

    async fn choose_files(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title("Open").modal(true).build();
        let folder = self
            .current()
            .filter(|t| !t.unsaved.get())
            .and_then(|t| t.path().parent().map(PathBuf::from))
            .or_else(|| self.last_folder.borrow().clone());
        dialog.set_initial_folder(folder.map(gio::File::for_path).as_ref());
        let Ok(files) = dialog.open_multiple_future(Some(&self.window)).await else { return };
        for file in files.iter::<gio::File>().flatten() {
            match file.path() {
                Some(p) => {
                    self.last_folder.replace(p.parent().map(PathBuf::from));
                    self.open(p).await;
                }
                None => self.toast("Only local files can be opened"),
            }
        }
    }

    async fn ask_reload(self: &Rc<Self>, tab: &Rc<Tab>) {
        if tab.fingerprint.get().is_none() || !self.may_discard(tab).await {
            return;
        }
        self.reload(tab, None).await;
    }

    async fn may_discard(self: &Rc<Self>, tab: &Tab) -> bool {
        if !tab.is_modified() {
            return true;
        }
        let text = format!("The unsaved changes to “{}” will be lost.", tab.name());
        self.confirm("Discard Changes?", &text, "Discard").await
    }

    /// Changes made from the status bar.
    fn change_document(self: &Rc<Self>, what: &str, value: &str) {
        let Some(tab) = self.current() else { return };
        match what {
            "eol" => {
                let eol = if value == "crlf" { Eol::CrLf } else { Eol::Lf };
                let old = tab.doc().borrow().eol;
                tab.view.edit(|d, s| {
                    d.eol = eol;
                    ops::convert_eol(d, s).inspect_err(|_| d.eol = old)
                });
            }
            "reopen" => {
                let Some(enc) = Encoding::from_name(value) else { return };
                spawn!(self, |w| {
                    if tab.fingerprint.get().is_some() && w.may_discard(&tab).await {
                        w.reload(&tab, Some(enc)).await;
                    }
                });
            }
            "convert" => {
                let Some(enc) = Encoding::from_name(value) else { return };
                if tab.encoding.replace(enc) != enc {
                    tab.doc().borrow_mut().mark_unsaved();
                    let solved = matches!(*tab.trouble.borrow(), Some(Trouble::Encoding(_)));
                    if solved {
                        tab.trouble.take();
                        tab.banner.set_revealed(false);
                    }
                    tab.update_title();
                }
            }
            "language" => self.choose_language(&tab, value),
            _ => {}
        }
        self.update_status();
    }
}

fn encoding_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for (title, action) in [("Reopen with Encoding", "reopen"), ("Convert to Encoding", "convert")]
    {
        let sub = gio::Menu::new();
        for name in encoding::CHOICES {
            sub.append(Some(name), Some(&format!("doc.{action}::{name}")));
        }
        menu.append_submenu(Some(title), &sub);
    }
    menu
}
