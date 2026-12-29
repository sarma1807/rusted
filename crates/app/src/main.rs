mod compare;
mod dialogs;
mod files;
mod identity;
mod if_room;
mod language;
#[cfg(feature = "measure")]
mod measure;
mod menu;
mod menu_entry;
mod palette;
mod popup;
mod preview;
mod properties;
mod search;
mod split;
mod tab;
mod view;
mod window;

use adw::prelude::*;
use editor_core::{
    settings,
    store::{self, Dirs},
};
use gtk::{gdk, gio, glib};
use std::{cell::RefCell, fs::File, rc::Rc, time::Duration};
use window::Window;

/// The window, and the lock that keeps a second copy of the app out.
type Running = Rc<RefCell<Option<(Rc<Window>, File)>>>;

/// Whether there is anything to show a window on. GTK would only print a
/// warning that few people understand.
fn has_desktop() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    set("WAYLAND_DISPLAY")
        || set("DISPLAY")
        || set("GDK_BACKEND")
        || glib::user_runtime_dir().join("wayland-0").exists()
}

fn main() -> glib::ExitCode {
    if std::env::args().skip(1).any(|a| a == "--version") {
        println!(
            "{} ({}) {} {}",
            identity::DISPLAY_NAME,
            identity::COMPILE_NAME,
            identity::VERSION,
            identity::VERSION_DATE
        );
        return glib::ExitCode::SUCCESS;
    }

    if !has_desktop() {
        eprintln!("{} needs a graphical desktop, and there is none here.", identity::DISPLAY_NAME);
        return glib::ExitCode::FAILURE;
    }

    if std::env::var_os("GSK_RENDERER").is_none() && !has_large_screen() {
        // SAFETY: nothing else runs yet, so no other thread reads variables.
        unsafe { std::env::set_var("GSK_RENDERER", "cairo") };
    }
    glib::set_application_name(identity::DISPLAY_NAME);
    glib::set_prgname(Some(identity::ID));
    let app = adw::Application::builder()
        .application_id(identity::ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let running = Running::default();
    app.connect_startup(|_| add_styles());
    let r = running.clone();
    app.connect_activate(move |app| start(app, &r, vec![]));
    let r = running;
    app.connect_open(move |app, files, _| {
        start(app, &r, files.iter().filter_map(|f| f.path()).collect());
    });
    app.run()
}

/// Drawing on the processor starts three times as fast as on the graphics card
/// and needs half the memory, but is too slow for very large screens; see
/// docs/tuning.md. This is asked before GTK starts, so the kernel must answer.
fn has_large_screen() -> bool {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten().any(|screen| {
        // The first mode is the screen's own resolution.
        read(screen.path().join("status")).trim() == "connected"
            && read(screen.path().join("modes"))
                .lines()
                .next()
                .and_then(|mode| mode.trim_end_matches('i').split_once('x'))
                .and_then(|(w, h)| Some(w.parse::<u64>().ok()? * h.parse::<u64>().ok()?))
                .is_some_and(|pixels| pixels > settings::CPU_DRAWING_MAX_PIXELS)
    })
}

fn add_styles() {
    let css = gtk::CssProvider::new();
    css.load_from_string(
        ".preview-table { border: 1px solid alpha(currentColor, 0.2); }
         .preview-table > label { padding: 6px 12px; border-top: 1px solid alpha(currentColor, 0.1); }
         .preview-table > label.preview-header { background: alpha(currentColor, 0.08); }
         .split-header { padding: 4px 8px; opacity: 0.6; border-bottom: 2px solid transparent; }
         .split-header.active { opacity: 1; font-weight: bold; border-bottom-color: @accent_color; }",
    );
    if let Some(display) = gdk::Display::default() {
        let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        gtk::style_context_add_provider_for_display(&display, &css, priority);
    }
}

/// Plain text only; the ready-made About window turns the version into a button.
pub fn show_about(window: &Rc<Window>) -> adw::Dialog {
    let text = |text: &str, class: &str| {
        gtk::Label::builder().label(text).css_classes([class]).wrap(true).build()
    };
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_margin_start(24);
    content.set_margin_end(24);
    content.set_margin_top(12);
    content.set_margin_bottom(36);
    // Without the system's SVG support, the window just has no picture.
    if let Ok(icon) =
        gdk::Texture::from_bytes(&glib::Bytes::from_static(menu_entry::ICON.as_bytes()))
    {
        let image = gtk::Image::from_paintable(Some(&icon));
        image.set_pixel_size(96);
        image.set_margin_bottom(6);
        content.append(&image);
    }
    content.append(&text(identity::DISPLAY_NAME, "title-1"));
    content.append(&text(&format!("by {}", identity::AUTHOR), "body"));
    content.append(&text(identity::URL, "body"));
    let version = text(&format!("Version {}", identity::VERSION), "dim-label");
    version.set_margin_top(12);
    content.append(&version);
    content.append(&text(&format!("Build date {}", identity::VERSION_DATE), "dim-label"));
    let frame = adw::ToolbarView::new();
    frame.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    frame.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title(format!("About {}", identity::DISPLAY_NAME))
        .content_width(320)
        .child(&frame)
        .build();
    window.show_dialog_centered(&dialog);
    dialog
}

/// How long the About window stays when the app starts.
const ABOUT_AT_START: Duration = Duration::from_secs(3);

/// Shows the About window for a moment. Any key or click closes it earlier, so
/// that nobody has to wait for it.
fn greet(window: &Rc<Window>) {
    // Never on top of a question.
    if !window.settings.borrow().value.about_at_start || !window.dialogs.borrow().is_empty() {
        return;
    }
    let dialog = show_about(window);
    let weak = dialog.downgrade();
    let close = move || {
        if let Some(dialog) = weak.upgrade() {
            dialog.force_close();
        }
    };
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let c = close.clone();
    keys.connect_key_pressed(move |keys, _, _, state| {
        // Not for Ctrl+Q, which quits, nor while such a combination is begun.
        let combined = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK;
        let event = keys.current_event().and_then(|e| e.downcast::<gdk::KeyEvent>().ok());
        let modifier = event.is_some_and(|e| e.is_modifier());
        if modifier || state.intersects(combined) {
            return glib::Propagation::Proceed;
        }
        c();
        glib::Propagation::Stop
    });
    dialog.add_controller(keys);
    let click = gtk::GestureClick::new();
    let c = close.clone();
    click.connect_released(move |_, _, _, _| c());
    dialog.add_controller(click);
    glib::timeout_add_local_once(ABOUT_AT_START, close);
}

/// Shows the window, creating it on the first call, and opens `paths`.
/// GTK sends later starts of the app here, so there is only one copy.
fn start(app: &adw::Application, running: &Running, paths: Vec<std::path::PathBuf>) {
    let first = running.borrow().is_none();
    if first {
        let dirs = Dirs::create(
            glib::user_config_dir().join(identity::ID),
            glib::user_data_dir().join(identity::ID),
        );
        let result = dirs.and_then(|d| Ok((d.lock()?, d)));
        match result {
            Ok((Some(lock), dirs)) => {
                let window = Window::new(app, dirs);
                running.replace(Some((window, lock)));
            }
            Ok((None, _)) => {
                return refuse(app, "Another copy is already running for your user account.");
            }
            Err(e) => {
                return refuse(app, &format!("The app's private folders cannot be used: {e}"));
            }
        }
    }
    let window = running.borrow().as_ref().unwrap().0.clone();
    window.window.present();
    #[cfg(feature = "measure")]
    if first {
        measure::watch(&window.window);
    }
    glib::spawn_future_local(async move {
        if first {
            window.restore().await;
        } else {
            while !window.session_ready.get() {
                glib::timeout_future(Duration::from_millis(20)).await;
            }
        }
        for p in paths {
            window.open(p).await;
        }
        if window.tabs.borrow().is_empty() {
            window.new_tab();
        }
        if first {
            greet(&window);
            let (dirs, s) = (window.dirs.clone(), window.settings.borrow().value.clone());
            let keep = Duration::from_secs(u64::from(s.backup_keep_days) * 24 * 3600);
            let _ = gio::spawn_blocking(move || {
                let _ = menu_entry::update();
                store::prune_backups(&dirs, keep, s.backup_max_total_bytes)
            })
            .await;
        }
    });
}

fn refuse(app: &adw::Application, why: &str) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(identity::DISPLAY_NAME)
        .default_width(420)
        .default_height(240)
        .content(
            &adw::StatusPage::builder()
                .icon_name("dialog-warning-symbolic")
                .title("Cannot Start")
                .description(why)
                .build(),
        )
        .build();
    window.present();
}
