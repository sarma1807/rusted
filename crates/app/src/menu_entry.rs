//! The optional entry in the desktop's app menu, for this user only.

use crate::identity;
use editor_core::file::write_private;
use gtk::glib;
use std::{fs, io, path::Path, path::PathBuf};

pub const ICON: &str = include_str!("../data/icon.svg");

fn entry() -> PathBuf {
    glib::user_data_dir().join(format!("applications/{}.desktop", identity::ID))
}

fn icon() -> PathBuf {
    glib::user_data_dir().join(format!("icons/hicolor/scalable/apps/{}.svg", identity::ID))
}

pub fn exists() -> bool {
    entry().exists()
}

pub fn add() -> io::Result<()> {
    let app = start_file(std::env::current_exe()?);
    let app = app.to_str().filter(|p| !p.contains(char::is_control)).ok_or_else(|| {
        io::Error::other("the path of the app contains characters that menus cannot use")
    })?;
    for (path, text) in [(icon(), ICON), (entry(), &describe(app))] {
        fs::create_dir_all(path.parent().unwrap())?;
        write_private(&path, text.as_bytes())?;
    }
    Ok(())
}

pub fn remove() -> io::Result<()> {
    for path in [entry(), icon()] {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Corrects the entry after the app was moved or renamed.
pub fn update() -> io::Result<()> {
    let Ok(text) = fs::read_to_string(entry()) else { return Ok(()) };
    let app = text.lines().find_map(|l| l.strip_prefix("TryExec=")).unwrap_or_default();
    if Path::new(&app.replace("\\\\", "\\")).exists() { Ok(()) } else { add() }
}

/// The file to start: the script beside `<name>.bin` that checks the system
/// first, or the app itself if it came without one.
fn start_file(app: PathBuf) -> PathBuf {
    let script = app.with_extension("");
    if app.extension().is_some_and(|e| e == "bin") && script.is_file() { script } else { app }
}

fn describe(app: &str) -> String {
    let plain = app.replace('\\', "\\\\");
    // Escaped once for the command line and once for the file.
    let mut quoted = String::new();
    for c in app.chars() {
        match c {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => quoted.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment=Edit text files\n\
         TryExec={plain}\nExec=\"{quoted}\" %F\nIcon={}\nTerminal=false\n\
         Categories=Utility;TextEditor;\nMimeType=text/plain;\nStartupNotify=true\n",
        identity::DISPLAY_NAME,
        identity::ID
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_menu_starts_the_script_if_there_is_one() {
        let dir = std::env::temp_dir().join(format!("menu-entry-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let (script, app) = (dir.join("name"), dir.join("name.bin"));
        assert_eq!(super::start_file(app.clone()), app);
        std::fs::write(&script, "").unwrap();
        assert_eq!(super::start_file(app), script);
        assert_eq!(super::start_file(script.clone()), script);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn special_characters_are_escaped() {
        let text = super::describe(r#"/a b/$x"100%\y"#);
        assert!(text.contains(r#"TryExec=/a b/$x"100%\\y"#), "{text}");
        assert!(text.contains(r#"Exec="/a b/\\$x\\"100%%\\\\y" %F"#), "{text}");
    }
}
