//! Which language a document is shown in.

use crate::{tab::Tab, window::Window};
use editor_syntax::{Language, all, by_id, detect};
use gtk::gio;
use std::rc::Rc;

/// Stored instead of a language id when the user wants no colours.
const PLAIN: &str = "plain";

impl Window {
    /// Applies the user's choice, or finds the language from the file.
    pub fn set_up_language(&self, tab: &Rc<Tab>) {
        let chosen = tab.language.borrow().clone();
        let language: Option<&'static Language> = match chosen.as_deref() {
            Some(PLAIN) => None,
            Some(id) if by_id(id).is_some() => by_id(id),
            _ => {
                let doc = tab.doc();
                let doc = doc.borrow();
                let len = doc.text().len().min(200);
                detect(&tab.name(), &doc.text().read(0..len).unwrap_or_default())
            }
        };
        tab.shown_language.set(language.map(|l| l.id));
        tab.view.set_language(language);
    }

    pub fn choose_language(self: &Rc<Self>, tab: &Rc<Tab>, id: &str) {
        tab.language.replace((id != "auto").then(|| id.to_string()));
        self.set_up_language(tab);
        self.update_preview(tab);
        self.save_session();
    }

    pub fn update_language_button(&self, tab: &Rc<Tab>) {
        let language = tab.shown_language.get().and_then(by_id);
        self.language_button.set_label(language.map_or("Plain Text", |l| l.name()));
    }
}

pub fn language_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let special = gio::Menu::new();
    special.append(Some("Detect Automatically"), Some("doc.language::auto"));
    special.append(Some("Plain Text"), Some(&format!("doc.language::{PLAIN}")));
    menu.append_section(None, &special);
    let mut languages: Vec<_> = all().iter().map(|l| (l.name(), l.id)).collect();
    languages.sort_by_key(|l| l.0.to_lowercase());
    let list = gio::Menu::new();
    for (name, id) in languages {
        list.append(Some(name), Some(&format!("doc.language::{id}")));
    }
    menu.append_section(None, &list);
    menu
}
