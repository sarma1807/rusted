//! Preferences, keyboard shortcuts, column insert and go to line.

use crate::{menu_entry, tab::Tab, window::Window};
use adw::prelude::*;
use editor_core::{
    block::{self, Base, Fill, Numbers},
    commands::{self, Command},
    selection::{Caret, Selection},
    settings::{Settings, Theme},
};
use gtk::{gdk, glib, pango};
use std::{cell::RefCell, rc::Rc};

fn switch(
    w: &Rc<Window>,
    title: &str,
    value: bool,
    set: impl Fn(&mut Settings, bool) + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(title).active(value).build();
    let w = w.clone();
    row.connect_active_notify(move |r| {
        let on = r.is_active();
        w.change_settings(|s| set(s, on));
    });
    row
}

fn number(
    w: &Rc<Window>,
    title: &str,
    subtitle: &str,
    (value, min, max): (f64, f64, f64),
    set: impl Fn(&mut Settings, u64) + 'static,
) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(min, max, 1.0);
    row.set_title(title);
    row.set_subtitle(subtitle);
    row.set_value(value);
    let w = w.clone();
    row.connect_value_notify(move |r| {
        let v = r.value() as u64;
        w.change_settings(|s| set(s, v));
    });
    row
}

impl Window {
    pub fn show_preferences(self: &Rc<Self>) {
        let s = self.settings.borrow().value.clone();
        let mb = |b: u64| (b >> 20) as f64;
        let dialog = adw::PreferencesDialog::new();

        let general = adw::PreferencesPage::builder()
            .title("General")
            .icon_name("preferences-system-symbolic")
            .build();
        let look = adw::PreferencesGroup::builder().title("Appearance").build();
        let theme = adw::ComboRow::builder()
            .title("Theme")
            .model(&gtk::StringList::new(&["Follow System", "Light", "Dark"]))
            .selected(match s.theme {
                Theme::FollowSystem => 0,
                Theme::Light => 1,
                Theme::Dark => 2,
            })
            .build();
        let w = self.clone();
        theme.connect_selected_notify(move |r| {
            let theme = [Theme::FollowSystem, Theme::Light, Theme::Dark][r.selected() as usize];
            w.change_settings(|s| s.theme = theme);
        });
        look.add(&theme);
        let font = gtk::FontDialogButton::new(Some(gtk::FontDialog::new()));
        font.set_valign(gtk::Align::Center);
        font.set_font_desc(&pango::FontDescription::from_string(&s.font));
        let w = self.clone();
        font.connect_font_desc_notify(move |b| {
            if let Some(f) = b.font_desc() {
                w.change_settings(|s| s.font = f.to_string());
            }
        });
        let font_row = adw::ActionRow::builder().title("Font").build();
        font_row.add_suffix(&font);
        look.add(&font_row);
        look.add(&switch(self, "Line Numbers", s.line_numbers, |s, v| s.line_numbers = v));
        look.add(&switch(self, "Highlight Current Line", s.highlight_current_line, |s, v| {
            s.highlight_current_line = v;
        }));
        general.add(&look);

        let desktop = adw::PreferencesGroup::builder().title("Desktop").build();
        let menu = adw::SwitchRow::builder()
            .title("Show in the App Menu")
            .subtitle("Adds an entry for your user only; keep the app where it is now")
            .active(menu_entry::exists())
            .build();
        let toasts = dialog.downgrade();
        menu.connect_active_notify(move |row| {
            if row.is_active() == menu_entry::exists() {
                return;
            }
            let result = if row.is_active() { menu_entry::add() } else { menu_entry::remove() };
            if let (Err(e), Some(dialog)) = (result, toasts.upgrade()) {
                dialog.add_toast(adw::Toast::new(&format!("The app menu was not changed: {e}")));
                row.set_active(menu_entry::exists());
            }
        });
        desktop.add(&menu);
        let editing = adw::PreferencesGroup::builder().title("Editing").build();
        editing.add(&number(self, "Tab Width", "", (s.tab_width.into(), 1.0, 16.0), |s, v| {
            s.tab_width = v as u8;
        }));
        editing.add(&switch(self, "Insert Spaces Instead of Tabs", s.insert_spaces, |s, v| {
            s.insert_spaces = v;
        }));
        editing.add(&switch(self, "Word Wrap", s.word_wrap, |s, v| s.word_wrap = v));
        editing.add(&switch(self, "Reopen Files at Start", s.restore_session, |s, v| {
            s.restore_session = v;
        }));
        editing.add(&switch(self, "Show About Window at Start", s.about_at_start, |s, v| {
            s.about_at_start = v;
        }));
        general.add(&editing);
        general.add(&desktop);
        dialog.add(&general);

        let saving = adw::PreferencesPage::builder()
            .title("Saving")
            .icon_name("document-save-symbolic")
            .build();
        let auto = adw::PreferencesGroup::builder()
            .title("Auto-Save")
            .description("Without auto-save, changes are still kept in a private recovery file.")
            .build();
        auto.add(&switch(self, "Save at Regular Intervals", s.autosave_on_timer, |s, v| {
            s.autosave_on_timer = v;
        }));
        let interval = (s.autosave_interval_secs.into(), 5.0, 3600.0);
        auto.add(&number(self, "Interval", "Seconds", interval, |s, v| {
            s.autosave_interval_secs = v as u32;
        }));
        auto.add(&switch(
            self,
            "Save When the App Loses Focus",
            s.autosave_on_focus_loss,
            |s, v| s.autosave_on_focus_loss = v,
        ));
        let size = (mb(s.autosave_max_file_bytes), 1.0, 100_000.0);
        auto.add(&number(self, "Largest File to Auto-Save", "MB", size, |s, v| {
            s.autosave_max_file_bytes = v << 20;
        }));
        let exclude = adw::EntryRow::builder()
            .title("Never Auto-Save (folders or patterns like *.conf, separated by commas)")
            .text(s.autosave_exclude.join(", "))
            .show_apply_button(true)
            .build();
        let w = self.clone();
        exclude.connect_apply(move |r| {
            let list: Vec<String> = r
                .text()
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            w.change_settings(|s| s.autosave_exclude = list);
        });
        auto.add(&exclude);
        saving.add(&auto);
        let backups = adw::PreferencesGroup::builder()
            .title("Backups")
            .description("A copy of each file is kept from before its first auto-save.")
            .build();
        let days = (s.backup_keep_days.into(), 1.0, 365.0);
        backups.add(&number(self, "Keep For", "Days", days, |s, v| s.backup_keep_days = v as u32));
        let total = (mb(s.backup_max_total_bytes), 10.0, 100_000.0);
        backups.add(&number(self, "Total Size", "MB", total, |s, v| {
            s.backup_max_total_bytes = v << 20;
        }));
        let show = adw::ButtonRow::builder().title("Show Backups Folder").build();
        let w = self.clone();
        show.connect_activated(move |_| {
            let folder = gtk::gio::File::for_path(w.dirs.backups());
            gtk::FileLauncher::new(Some(&folder)).launch(
                Some(&w.window),
                gtk::gio::Cancellable::NONE,
                |_| {},
            );
        });
        backups.add(&show);
        saving.add(&backups);
        let memory = adw::PreferencesGroup::builder()
            .title("Large Files")
            .description("Applies to files opened from now on.")
            .build();
        let limit = (mb(s.in_memory_max_bytes), 1.0, 4096.0);
        memory.add(&number(self, "Load Into Memory Up To", "MB", limit, |s, v| {
            s.in_memory_max_bytes = v << 20;
        }));
        saving.add(&memory);
        dialog.add(&saving);
        self.show_dialog(&dialog);
    }

    // ---- Keyboard shortcuts ----

    pub fn show_shortcuts(self: &Rc<Self>) {
        let dialog = adw::PreferencesDialog::builder().title("Keyboard Shortcuts").build();
        dialog.set_search_enabled(true);
        let page = adw::PreferencesPage::new();
        for name in ["File", "Edit", "Search", "View"] {
            let group = adw::PreferencesGroup::builder().title(name).build();
            for cmd in commands::ALL.iter().filter(|c| c.group == name) {
                let row = adw::ActionRow::builder().title(cmd.title).activatable(true).build();
                let keys = gtk::Label::builder().css_classes(["dim-label"]).build();
                row.add_suffix(&keys);
                self.show_keys(cmd, &keys);
                let w = self.clone();
                row.connect_activated(move |_| w.ask_shortcut(cmd, &keys));
                group.add(&row);
            }
            page.add(&group);
        }
        dialog.add(&page);
        self.show_dialog(&dialog);
    }

    fn show_keys(&self, cmd: &Command, label: &gtk::Label) {
        let keys = commands::keys(cmd, &self.settings.borrow().value.shortcuts);
        let names: Vec<String> = keys
            .iter()
            .filter_map(gtk::accelerator_parse)
            .map(|(key, mods)| gtk::accelerator_get_label(key, mods).into())
            .collect();
        label.set_label(&if names.is_empty() { "None".into() } else { names.join(", ") });
    }

    /// Waits for the new key combination for a command.
    fn ask_shortcut(self: &Rc<Self>, cmd: &'static Command, label: &gtk::Label) {
        let dialog = adw::AlertDialog::new(
            Some(&format!("Shortcut for “{}”", cmd.title.trim_end_matches('…'))),
            Some("Press the new key combination, or Backspace to remove the shortcut."),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("default", "Use Default")]);
        dialog.set_close_response("cancel");
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (w, d, l) = (self.clone(), dialog.clone(), label.clone());
        keys.connect_key_pressed(move |_, key, _, state| {
            let mods = state & gtk::accelerator_get_default_mod_mask();
            let plain = mods.is_empty() || mods == gdk::ModifierType::SHIFT_MASK;
            match key {
                gdk::Key::Escape | gdk::Key::Tab | gdk::Key::Return if plain => {
                    return glib::Propagation::Proceed;
                }
                gdk::Key::BackSpace if plain => {
                    w.set_shortcut(cmd, Some(vec![]), &l);
                    d.close();
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
            let function = key
                .name()
                .and_then(|n| n.strip_prefix('F').map(|n| n.parse::<u8>().is_ok()))
                .unwrap_or(false);
            if !gtk::accelerator_valid(key, mods) || (plain && !function) {
                if key.to_unicode().is_some() {
                    d.set_body("Use Ctrl or Alt together with a key, or a function key.");
                }
                return glib::Propagation::Stop;
            }
            let name = gtk::accelerator_name(key.to_lower(), mods);
            let other = commands::conflict(&name, cmd.id, &w.settings.borrow().value.shortcuts);
            if let Some(o) = other {
                d.set_body(&format!(
                    "{} is already used by “{}”. Press another combination.",
                    gtk::accelerator_get_label(key.to_lower(), mods),
                    o.title
                ));
                return glib::Propagation::Stop;
            }
            w.set_shortcut(cmd, Some(vec![name.into()]), &l);
            d.close();
            glib::Propagation::Stop
        });
        dialog.add_controller(keys);
        let (w, l) = (self.clone(), label.clone());
        dialog.connect_response(Some("default"), move |_, _| w.set_shortcut(cmd, None, &l));
        self.suspend_shortcuts();
        let w = self.clone();
        dialog.connect_closed(move |_| w.apply_shortcuts());
        self.show_dialog(&dialog);
    }

    fn set_shortcut(self: &Rc<Self>, cmd: &Command, keys: Option<Vec<String>>, label: &gtk::Label) {
        self.change_settings(|s| {
            match keys {
                Some(k) => s.shortcuts.insert(cmd.id.into(), k),
                None => s.shortcuts.remove(cmd.id),
            };
        });
        self.show_keys(cmd, label);
    }

    // ---- Go to line ----

    pub fn show_go_to_line(self: &Rc<Self>, tab: &Rc<Tab>) {
        let lines = tab.doc().borrow().text().lines();
        let dialog = adw::AlertDialog::new(
            Some("Go to Line"),
            Some(&format!("Enter a number from 1 to {lines}, or line:column.")),
        );
        let entry = gtk::Entry::builder().activates_default(true).build();
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[("cancel", "Cancel"), ("go", "Go")]);
        dialog.set_response_appearance("go", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("go"));
        dialog.set_close_response("cancel");
        dialog.set_focus(Some(&entry));
        let tab = tab.clone();
        dialog.connect_response(Some("go"), move |_, _| {
            let text = entry.text();
            let mut parts = text.split([':', ',']).map(|p| p.trim().parse::<u64>().ok());
            let Some(line) = parts.next().flatten() else { return };
            let col = parts.next().flatten().unwrap_or(1);
            let at = {
                let doc = tab.doc();
                let doc = doc.borrow();
                let line = line.clamp(1, doc.text().lines()) - 1;
                doc.at_col(line, col.saturating_sub(1)).map_or(0, |x| x.0)
            };
            tab.view.set_selection(Selection::caret(Caret::at(at)));
            tab.view.center_on(at);
            tab.view.grab_focus();
        });
        self.show_dialog(&dialog);
    }

    // ---- Column insert ----

    pub fn show_column_insert(self: &Rc<Self>, tab: &Rc<Tab>) {
        let last = LAST_FILL.with_borrow(Clone::clone);
        let dialog = adw::Dialog::builder().title("Column Insert").content_width(420).build();
        let page = adw::PreferencesPage::new();
        let kind_group = adw::PreferencesGroup::new();
        let kind = adw::ComboRow::builder()
            .title("Fill With")
            .model(&gtk::StringList::new(&["Numbers", "Same Text", "List of Strings"]))
            .build();
        kind_group.add(&kind);

        let numbers = adw::PreferencesGroup::new();
        let spin = |title: &str, min: f64, max: f64, value: f64| {
            let row = adw::SpinRow::with_range(min, max, 1.0);
            row.set_title(title);
            row.set_value(value);
            numbers.add(&row);
            row
        };
        const BIG: f64 = 1e15;
        let start = spin("Start", -BIG, BIG, last.start as f64);
        let step = spin("Step", -BIG, BIG, last.step as f64);
        let repeat = spin("Lines per Number", 1.0, 1e9, last.repeat.into());
        let digits = spin("Minimum Digits (Leading Zeros)", 0.0, 64.0, last.digits as f64);
        let base = adw::ComboRow::builder()
            .title("Format")
            .model(&gtk::StringList::new(&["Decimal", "Hexadecimal", "Octal", "Binary"]))
            .build();
        numbers.add(&base);
        let upper = adw::SwitchRow::builder().title("Uppercase Hex Digits").build();
        numbers.add(&upper);

        let texts = adw::PreferencesGroup::new();
        let text = adw::EntryRow::builder().title("Text").build();
        texts.add(&text);

        let lists = adw::PreferencesGroup::builder()
            .description("One entry per line. The list starts over when it runs out.")
            .build();
        let list = gtk::TextView::builder()
            .monospace(true)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .min_content_height(140)
            .child(&list)
            .css_classes(["card"])
            .build();
        lists.add(&scroll);

        // Without a column selection, ask how many lines to fill.
        let rows_group = adw::PreferencesGroup::new();
        let sel = tab.view.selection();
        let single = matches!(&sel, Selection::Carets(c, _) if c.len() == 1);
        let (below, to_end) = {
            let doc = tab.doc();
            let doc = doc.borrow();
            let line = sel.main().and_then(|c| doc.text().line_of(c.start()).ok()).unwrap_or(0);
            let below = doc.text().lines() - line;
            // The empty line after a final line break is not part of the text.
            let end = doc.text().len();
            let empty = doc.text().line_of(end).and_then(|l| doc.text().line_range(l));
            let ends_empty = empty.is_ok_and(|r| r.start == end);
            (below, if ends_empty { (below - 1).max(1) } else { below })
        };
        let rows = adw::SpinRow::with_range(1.0, below as f64, 1.0);
        rows.set_title("Lines to Fill");
        rows.set_subtitle("To the end of the file, unless you enter another number");
        rows.set_value(to_end as f64);
        rows_group.add(&rows);
        rows_group.set_visible(single);

        for g in [&kind_group, &numbers, &texts, &lists, &rows_group] {
            page.add(g);
        }
        let show = {
            let (numbers, texts, lists) = (numbers.clone(), texts.clone(), lists.clone());
            move |k: u32| {
                numbers.set_visible(k == 0);
                texts.set_visible(k == 1);
                lists.set_visible(k == 2);
            }
        };
        show(0);
        kind.connect_selected_notify(move |k| show(k.selected()));

        let insert = gtk::Button::with_label("Insert");
        insert.add_css_class("suggested-action");
        let cancel = gtk::Button::with_label("Cancel");
        let header = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&insert);
        let frame = adw::ToolbarView::new();
        frame.add_top_bar(&header);
        frame.set_content(Some(&page));
        dialog.set_child(Some(&frame));
        dialog.set_default_widget(Some(&insert));
        dialog.set_focus(Some(&start));
        let d = dialog.clone();
        cancel.connect_clicked(move |_| {
            d.close();
        });
        // Number rows keep Enter for themselves; here it means Insert.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (d, button) = (dialog.clone(), insert.clone());
        keys.connect_key_pressed(move |_, key, _, _| {
            let in_field = d.focus().is_some_and(|f| f.is::<gtk::Text>());
            if in_field && matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) {
                button.emit_clicked();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        dialog.add_controller(keys);
        let (d, tab) = (dialog.clone(), tab.clone());
        insert.connect_clicked(move |_| {
            // Take over numbers that were typed but not confirmed.
            [&start, &step, &repeat, &digits, &rows].iter().for_each(|r| r.update());
            let fill = match kind.selected() {
                0 => {
                    let n = Numbers {
                        start: start.value() as i64,
                        step: step.value() as i64,
                        repeat: repeat.value() as u32,
                        digits: digits.value() as usize,
                        base: [Base::Decimal, Base::Hex, Base::Octal, Base::Binary]
                            [base.selected() as usize],
                        uppercase: upper.is_active(),
                    };
                    LAST_FILL.replace(n);
                    Fill::Numbers(n)
                }
                1 => Fill::Text(text.text().into()),
                _ => {
                    let b = list.buffer();
                    let all = b.text(&b.start_iter(), &b.end_iter(), true);
                    let all = all.strip_suffix('\n').unwrap_or(&all);
                    Fill::List(all.split('\n').map(String::from).collect())
                }
            };
            d.close();
            tab.view.edit(|doc, s| block::fill(doc, s, &fill, rows.value() as u64));
            tab.view.grab_focus();
        });
        self.show_dialog(&dialog);
    }
}

thread_local! {
    /// Number settings used last, offered again next time.
    static LAST_FILL: RefCell<Numbers> = const {
        RefCell::new(Numbers {
            start: 1,
            step: 1,
            repeat: 1,
            digits: 0,
            base: Base::Decimal,
            uppercase: false,
        })
    };
}
