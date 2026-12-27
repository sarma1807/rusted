//! The Document Properties window: what `stat`, `file` and `wc` tell.

use crate::{files::blocking, tab::Tab, window::Window};
use adw::prelude::*;
use editor_core::{document::Eol, search::Cancel, stats};
use gtk::{glib, pango};
use std::{
    cell::RefCell, ffi::OsStr, path::Path, process::Command, rc::Rc, sync::Arc,
    sync::atomic::Ordering,
};

/// One title and the lines below it.
type Group = (&'static str, Vec<(&'static str, String)>);

/// Output of a command, or None if it is missing or fails.
fn output(command: &str, args: &[&str], path: &Path) -> Option<String> {
    let args = args.iter().map(OsStr::new).chain([OsStr::new("--"), path.as_os_str()]);
    let out = Command::new(command).args(args).env("LC_ALL", "C.UTF-8").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A number with what it counts, such as "1 file" or "1,200 matches".
pub fn plural(n: usize, what: &str) -> String {
    let end = match (n, what) {
        (1, _) => "",
        (_, "match") => "es",
        _ => "s",
    };
    format!("{} {what}{end}", grouped(n as u64))
}

/// "2026-12-23 14:09:11.123456789 -0500" without the fraction.
fn time(s: &str) -> String {
    match (s.split_once('.'), s.rsplit_once(' ')) {
        (Some((time, _)), Some((_, zone))) => format!("{time} {zone}"),
        // Not every disk knows when a file was created.
        _ => "Unknown".into(),
    }
}

fn describe_file(path: &Path) -> Vec<Group> {
    let mut groups = vec![];
    let unknown = || "Unknown (the “file” command gave no answer)".to_string();
    let mut kind = vec![
        ("Contents", output("file", &["--brief", "--dereference"], path).unwrap_or_else(unknown)),
        (
            "MIME Type",
            output("file", &["--brief", "--dereference", "--mime"], path).unwrap_or_else(unknown),
        ),
    ];
    if let Ok(target) = std::fs::read_link(path) {
        kind.push(("Link To", target.display().to_string()));
    }
    groups.push(("Type", kind));

    let format =
        "--format=%s\n%b\n%B\n%o\n%F\n%A\n%a\n%U\n%u\n%G\n%g\n%x\n%y\n%z\n%w\n%i\n%h\n%D\n%m";
    let Some(stat) = output("stat", &["--dereference", format], path) else {
        groups.push(("File", vec![("Status", "The file cannot be read".into())]));
        return groups;
    };
    let f: Vec<&str> = stat.lines().collect();
    if f.len() < 19 {
        return groups;
    }
    let number = |i: usize| f[i].parse::<u64>().unwrap_or(0);
    let size = number(0);
    let on_disk = number(1) * number(2);
    let bytes = |n: u64| format!("{} ({} bytes)", glib::format_size(n), grouped(n));
    groups.push((
        "Size",
        vec![
            ("File Size", bytes(size)),
            ("Used on Disk", bytes(on_disk)),
            ("Blocks", format!("{} of {} bytes", grouped(number(1)), f[2])),
            ("Best Block Size", format!("{} bytes", grouped(number(3)))),
        ],
    ));
    groups.push((
        "Dates",
        vec![
            ("Modified", time(f[12])),
            ("Accessed", time(f[11])),
            ("Status Changed", time(f[13])),
            ("Created", time(f[14])),
        ],
    ));
    let mut access = vec![
        ("Permissions", format!("{} ({})", f[5], f[6])),
        ("Owner", format!("{} ({})", f[7], f[8])),
        ("Group", format!("{} ({})", f[9], f[10])),
    ];
    let context = output("stat", &["--dereference", "--format=%C"], path);
    if let Some(c) = context.filter(|c| c != "?") {
        access.push(("SELinux Context", c));
    }
    groups.push(("Access", access));
    groups.push((
        "Storage",
        vec![
            ("Kind", f[4].to_string()),
            ("Inode", f[15].to_string()),
            ("Hard Links", f[16].to_string()),
            ("Device", format!("0x{}", f[17])),
            ("Mount Point", f[18].to_string()),
        ],
    ));
    groups
}

fn as_text(groups: &[Group]) -> String {
    let mut out = String::new();
    for (title, lines) in groups {
        out.push_str(&format!("{title}\n"));
        for (name, value) in lines {
            out.push_str(&format!("  {name:<16}  {value}\n"));
        }
        out.push('\n');
    }
    out.trim_end().to_string() + "\n"
}

/// Adds a line and returns the label of its value.
fn add_row(group: &adw::PreferencesGroup, name: &str, value: &str) -> gtk::Label {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 18);
    row.set_margin_start(12);
    row.set_margin_end(12);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    let title = gtk::Label::builder()
        .label(name)
        .css_classes(["dim-label"])
        .width_chars(16)
        .xalign(0.0)
        .yalign(0.0)
        .build();
    let label = gtk::Label::builder()
        .label(value)
        .selectable(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .hexpand(true)
        .xalign(0.0)
        .build();
    row.append(&title);
    row.append(&label);
    group.add(
        &adw::PreferencesRow::builder().child(&row).activatable(false).focusable(false).build(),
    );
    label
}

impl Window {
    pub async fn show_properties(self: &Rc<Self>, tab: &Rc<Tab>) {
        let path = tab.path();
        let eol = match tab.doc().borrow().eol {
            Eol::Lf => "LF (Linux)",
            Eol::CrLf => "CRLF (Windows)",
        };
        let mut groups: Vec<Group> = vec![(
            "Document",
            vec![
                ("Name", tab.name()),
                ("Full Path", path.display().to_string()),
                ("Encoding", tab.encoding.get().name().to_string()),
                ("Line Endings", eol.into()),
            ],
        )];
        if tab.unsaved.get() {
            groups[0].1.push(("State", "New; not saved to a permanent place yet".into()));
        } else if tab.is_modified() {
            groups[0].1.push(("State", "Has changes that are not saved yet".into()));
        }
        let waiting = || "Counting…".to_string();
        let counted = vec![("Lines", waiting()), ("Words", waiting()), ("Characters", waiting())];
        groups.push(("Text", counted));
        groups.extend(blocking(move || describe_file(&path)).await);
        // Something else may have been opened in the meantime.
        if !self.dialogs.borrow().is_empty() {
            return;
        }

        let page = adw::PreferencesPage::new();
        let mut counts = vec![];
        for (title, lines) in &groups {
            let group = adw::PreferencesGroup::builder().title(*title).build();
            for (name, value) in lines {
                let label = add_row(&group, name, value);
                if *title == "Text" {
                    counts.push(label);
                }
            }
            page.add(&group);
        }

        let groups = Rc::new(RefCell::new(groups));
        let copy = gtk::Button::with_label("Copy All");
        let g = groups.clone();
        copy.connect_clicked(move |b| {
            b.clipboard().set_text(&as_text(&g.borrow()));
            b.set_label("Copied");
        });
        let header = adw::HeaderBar::new();
        header.pack_start(&copy);
        let frame = adw::ToolbarView::new();
        frame.add_top_bar(&header);
        frame.set_content(Some(&page));
        let dialog = adw::Dialog::builder()
            .title("Document Properties")
            .content_width(620)
            .content_height(640)
            .child(&frame)
            .build();
        dialog.set_focus(Some(&copy));
        let cancel = Arc::new(Cancel::new(false));
        let c = cancel.clone();
        dialog.connect_closed(move |_| c.store(true, Ordering::Relaxed));
        self.show_dialog(&dialog);

        let text = tab.doc().borrow().text().clone();
        let values = match blocking(move || stats::count(&text, &cancel)).await {
            Ok(Some(c)) => [c.lines, c.words, c.chars].map(grouped),
            Ok(None) => return,
            Err(e) => [(); 3].map(|()| format!("Unknown: {e}")),
        };
        for ((label, value), line) in counts.iter().zip(values).zip(&mut groups.borrow_mut()[1].1) {
            label.set_label(&value);
            line.1 = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_times_are_readable() {
        let n = [0, 999, 1000, 1_234_567].map(grouped);
        assert_eq!(n, ["0", "999", "1,000", "1,234,567"]);
        assert_eq!(plural(1, "match") + &plural(0, "file"), "1 match0 files");
        assert_eq!(plural(1200, "match"), "1,200 matches");
        assert_eq!(time("2026-12-23 14:09:11.123456789 -0500"), "2026-12-23 14:09:11 -0500");
        assert_eq!(time("-"), "Unknown");
    }
}
