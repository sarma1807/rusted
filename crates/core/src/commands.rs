//! Every action of the app by name. Menus, shortcuts and, later, macros and
//! plugins all refer to these ids. Ids are stored in settings files, so an
//! id must never change its meaning.

use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    /// Default shortcuts in GTK notation.
    pub keys: &'static [&'static str],
}

macro_rules! commands {
    ($($group:literal { $($id:literal $title:literal [$($key:literal),*])* })*) => {
        pub const ALL: &[Command] = &[$($(Command {
            id: $id, title: $title, group: $group, keys: &[$($key),*],
        }),*),*];
    };
}

commands! {
    "File" {
        "file.new" "New" ["<Control>n"]
        "file.open" "Open…" ["<Control>o"]
        "file.save" "Save" ["<Control>s"]
        "file.save-as" "Save As…" ["<Control><Shift>s"]
        "file.save-all" "Save All" ["<Control><Alt>s"]
        "file.reload" "Reload from Disk" []
        "file.properties" "Document Properties" ["<Alt>Return"]
        "file.close" "Close Tab" ["<Control>w"]
        "file.reopen" "Reopen Closed Tab" ["<Control><Shift>t"]
        "file.quit" "Quit" ["<Control>q"]
    }
    "Edit" {
        "edit.undo" "Undo" ["<Control>z"]
        "edit.redo" "Redo" ["<Control>y", "<Control><Shift>z"]
        "edit.cut" "Cut" ["<Control>x", "<Shift>Delete"]
        "edit.copy" "Copy" ["<Control>c", "<Control>Insert"]
        "edit.paste" "Paste" ["<Control>v", "<Shift>Insert"]
        "edit.select-all" "Select All" ["<Control>a"]
        "edit.duplicate" "Duplicate Lines" ["<Control>d"]
        "edit.delete-lines" "Delete Lines" ["<Control><Shift>k"]
        "edit.move-up" "Move Lines Up" ["<Control><Shift>Up"]
        "edit.move-down" "Move Lines Down" ["<Control><Shift>Down"]
        "edit.join" "Join Lines" ["<Control>j"]
        "edit.sort" "Sort Lines" []
        "edit.remove-duplicates" "Remove Duplicate Lines" []
        "edit.indent" "Indent" ["<Control>bracketright"]
        "edit.outdent" "Outdent" ["<Control>bracketleft"]
        "edit.comment" "Toggle Comment" ["<Control>slash"]
        "edit.uppercase" "Uppercase" ["<Control>u"]
        "edit.lowercase" "Lowercase" ["<Control>l"]
        "edit.propercase" "Proper Case" ["<Control><Shift>u"]
        "edit.trim" "Trim Trailing Spaces and Tabs" []
        "edit.column-insert" "Column Insert…" ["<Alt>c"]
        "edit.caret-up" "Add Cursor Above" ["<Shift><Alt>Page_Up"]
        "edit.caret-down" "Add Cursor Below" ["<Shift><Alt>Page_Down"]
        "edit.add-next" "Select Next Occurrence" ["<Control><Shift>d"]
        "edit.copy-left" "Copy Line to Left File" ["<Alt>Left"]
        "edit.copy-right" "Copy Line to Right File" ["<Alt>Right"]
        "edit.overwrite" "Overwrite Mode" ["Insert", "KP_Insert"]
        "edit.bracket" "Go to Matching Bracket" ["<Control>b"]
    }
    "Search" {
        "search.find" "Find…" ["<Control>f"]
        "search.replace" "Replace…" ["<Control>h"]
        "search.next" "Find Next" ["F3"]
        "search.previous" "Find Previous" ["<Shift>F3"]
        "search.files" "Find in Files…" ["<Control><Shift>f"]
        "search.next-difference" "Next Difference" ["<Alt>Down"]
        "search.previous-difference" "Previous Difference" ["<Alt>Up"]
        "search.line" "Go to Line…" ["<Control>g"]
    }
    "View" {
        "view.preview" "Rendered Preview" ["F5"]
        "view.split" "Split View" ["<Control>backslash"]
        "view.compare" "Compare Files" ["F7"]
        "view.wrap" "Word Wrap" ["<Alt>z"]
        "view.line-numbers" "Line Numbers" []
        "view.show-hidden" "Show Non-printable Characters" ["F6"]
        "view.zoom-in" "Zoom In" ["<Control>plus", "<Control>equal", "<Control>KP_Add"]
        "view.zoom-out" "Zoom Out" ["<Control>minus", "<Control>KP_Subtract"]
        "view.zoom-reset" "Reset Zoom" ["<Control>0", "<Control>KP_0"]
        "view.next-tab" "Next Tab" ["<Control>Page_Down", "<Control>Tab"]
        "view.previous-tab" "Previous Tab" ["<Control>Page_Up", "<Control><Shift>Tab"]
        "view.fullscreen" "Full Screen" ["F11"]
        "app.menu" "Main Menu" ["F10"]
        "app.preferences" "Preferences" ["<Control>comma"]
        "app.shortcuts" "Keyboard Shortcuts" ["<Control>question"]
        "app.about" "About" ["F1"]
    }
}

pub fn find(id: &str) -> Option<&'static Command> {
    ALL.iter().find(|c| c.id == id)
}

/// The shortcuts in effect for a command.
pub fn keys(cmd: &Command, custom: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    match custom.get(cmd.id) {
        Some(k) => k.clone(),
        None => cmd.keys.iter().map(|k| (*k).to_string()).collect(),
    }
}

/// Another command that already uses `key`.
pub fn conflict(
    key: &str,
    except: &str,
    custom: &BTreeMap<String, Vec<String>>,
) -> Option<&'static Command> {
    ALL.iter().find(|c| c.id != except && keys(c, custom).iter().any(|k| k == key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_default_shortcuts_are_unique() {
        let none = BTreeMap::new();
        for (i, c) in ALL.iter().enumerate() {
            assert!(ALL[..i].iter().all(|o| o.id != c.id), "{} is listed twice", c.id);
            for k in c.keys {
                assert!(conflict(k, c.id, &none).is_none(), "{k} is used twice");
            }
        }
        let custom = BTreeMap::from([("file.save".to_string(), vec!["F2".to_string()])]);
        assert_eq!(keys(find("file.save").unwrap(), &custom), ["F2"]);
        assert!(conflict("<Control>s", "", &custom).is_none());
    }
}
