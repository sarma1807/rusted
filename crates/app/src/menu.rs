//! The main menu: which command goes where.

use crate::identity;
use editor_core::commands;
use gtk::{gio, prelude::*};
use std::collections::BTreeMap;

enum Item {
    Command(&'static str),
    /// A menu of its own, with lines between its groups.
    Menu(&'static str, &'static [&'static [Item]]),
    /// The files opened last.
    Recent,
    Themes,
}

use Item::{Command as C, Menu as M};

const MENUS: &[Item] = &[
    M(
        "File",
        &[
            &[C("file.new"), C("file.open"), Item::Recent],
            &[C("file.save"), C("file.save-as"), C("file.save-all")],
            &[C("file.reload"), C("file.properties")],
            &[C("file.close"), C("file.reopen"), C("file.quit")],
        ],
    ),
    M(
        "Edit",
        &[
            &[C("edit.undo"), C("edit.redo")],
            &[C("edit.cut"), C("edit.copy"), C("edit.paste"), C("edit.select-all")],
            &[
                M(
                    "Lines",
                    &[
                        &[C("edit.duplicate"), C("edit.delete-lines"), C("edit.join")],
                        &[C("edit.move-up"), C("edit.move-down")],
                        &[C("edit.sort"), C("edit.remove-duplicates"), C("edit.trim")],
                    ],
                ),
                M(
                    "Indent and Comment",
                    &[&[C("edit.indent"), C("edit.outdent")], &[C("edit.comment")]],
                ),
                M(
                    "Change Case",
                    &[&[C("edit.uppercase"), C("edit.lowercase"), C("edit.propercase")]],
                ),
                M(
                    "Cursors and Columns",
                    &[
                        &[C("edit.caret-up"), C("edit.caret-down"), C("edit.add-next")],
                        &[C("edit.column-insert")],
                    ],
                ),
            ],
            &[C("edit.overwrite")],
        ],
    ),
    M(
        "Search",
        &[
            &[C("search.find"), C("search.next"), C("search.previous"), C("search.replace")],
            &[C("search.files")],
            &[C("search.line"), C("edit.bracket")],
        ],
    ),
    M(
        "View",
        &[
            &[C("view.preview"), C("view.split")],
            &[C("view.wrap"), C("view.line-numbers"), C("view.show-hidden")],
            &[
                M("Zoom", &[&[C("view.zoom-in"), C("view.zoom-out"), C("view.zoom-reset")]]),
                M("Tabs", &[&[C("view.next-tab"), C("view.previous-tab")]]),
                Item::Themes,
            ],
            &[C("view.fullscreen")],
        ],
    ),
    M(
        "Compare",
        &[
            &[C("view.compare")],
            &[C("search.next-difference"), C("search.previous-difference")],
            &[C("edit.copy-left"), C("edit.copy-right")],
        ],
    ),
];

/// Shortcuts the user has changed, by command.
type Custom = BTreeMap<String, Vec<String>>;

/// A command with its main shortcut. GTK shows none by itself if there are
/// several.
fn entry(id: &str, title: Option<&str>, custom: &Custom) -> gio::MenuItem {
    let cmd = commands::find(id).unwrap();
    let item = gio::MenuItem::new(Some(title.unwrap_or(cmd.title)), Some(id));
    if let Some(key) = commands::keys(cmd, custom).first() {
        item.set_attribute_value("accel", Some(&key.to_variant()));
    }
    item
}

fn section(ids: &[&str], custom: &Custom) -> gio::Menu {
    let menu = gio::Menu::new();
    for id in ids {
        menu.append_item(&entry(id, None, custom));
    }
    menu
}

fn group(items: &[Item], recent: &gio::Menu, custom: &Custom) -> gio::Menu {
    let menu = gio::Menu::new();
    for item in items {
        match item {
            C(id) => menu.append_item(&entry(id, None, custom)),
            M(title, groups) => {
                let sub = gio::Menu::new();
                for g in *groups {
                    sub.append_section(None, &group(g, recent, custom));
                }
                menu.append_submenu(Some(title), &sub);
            }
            Item::Recent => menu.append_submenu(Some("Open Recent"), recent),
            Item::Themes => {
                let themes = gio::Menu::new();
                themes.append(Some("Follow System"), Some("view.theme::system"));
                themes.append(Some("Light"), Some("view.theme::light"));
                themes.append(Some("Dark"), Some("view.theme::dark"));
                menu.append_submenu(Some("Theme"), &themes);
            }
        }
    }
    menu
}

pub fn main_menu(recent: &gio::Menu, custom: &Custom) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &group(MENUS, recent, custom));
    let app = section(&["app.preferences", "app.shortcuts"], custom);
    let about = format!("About {}", identity::DISPLAY_NAME);
    app.append_item(&entry("app.about", Some(&about), custom));
    menu.append_section(None, &app);
    menu
}

/// Fills the menu of the right mouse button.
pub fn fill_context_menu(menu: &gio::Menu, custom: &Custom) {
    menu.remove_all();
    for ids in [
        &["edit.cut", "edit.copy", "edit.paste"],
        &["edit.select-all", "edit.column-insert", "edit.comment"],
    ] {
        menu.append_section(None, &section(ids, custom));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(items: &[Item], ids: &mut Vec<&'static str>) {
        for item in items {
            match item {
                C(id) => ids.push(id),
                M(_, groups) => groups.iter().for_each(|g| collect(g, ids)),
                Item::Recent | Item::Themes => {}
            }
        }
    }

    #[test]
    fn every_command_is_in_the_menu_once() {
        let mut ids = vec![];
        collect(MENUS, &mut ids);
        ids.sort_unstable();
        let mut all: Vec<_> =
            commands::ALL.iter().map(|c| c.id).filter(|id| !id.starts_with("app.")).collect();
        all.sort_unstable();
        assert_eq!(ids, all);
    }
}
