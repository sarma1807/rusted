//! Dialogs in windows of their own, so that they can be moved.
//!
//! GNOME attaches modal windows to their parent, where they cannot be moved.
//! These are therefore not modal; instead, everything below the newest dialog
//! is switched off here until that dialog is closed.

use crate::window::Window;
use adw::prelude::*;
use editor_core::commands;
use gtk::glib;
use std::rc::Rc;

fn window_of(dialog: &adw::Dialog) -> Option<gtk::Window> {
    dialog.root().and_downcast()
}

impl Window {
    pub fn show_dialog(self: &Rc<Self>, dialog: &impl IsA<adw::Dialog>) {
        self.prepare(dialog.as_ref());
        dialog.present(None::<&gtk::Widget>);
    }

    /// Like `show_dialog`, but in the middle of the screen, wherever the main
    /// window is. Only the desktop can place windows: it puts a dialog next to
    /// its parent, but a modal one without a parent in the middle. So this one
    /// gets its parent only when it is on the screen.
    pub fn show_dialog_centered(self: &Rc<Self>, dialog: &adw::Dialog) {
        let below = self.top_window();
        self.prepare(dialog);
        // Runs after the handler in `prepare`, and before the window is shown.
        dialog.connect_root_notify(move |dialog| {
            let Some(window) = window_of(dialog) else { return };
            window.set_transient_for(None::<&gtk::Window>);
            window.set_modal(true);
            let below = below.downgrade();
            window.connect_realize(move |window| {
                let Some(surface) = window.surface() else { return };
                let (window, below) = (window.downgrade(), below.clone());
                surface.connect_enter_monitor(move |_, _| {
                    if let Some(window) = window.upgrade().filter(|w| w.is_modal()) {
                        window.set_modal(false);
                        window.set_transient_for(below.upgrade().as_ref());
                    }
                });
            });
        });
        dialog.present(None::<&gtk::Widget>);
    }

    /// Shows a question and waits for the answer.
    pub async fn ask(self: &Rc<Self>, dialog: &adw::AlertDialog) -> glib::GString {
        self.prepare(dialog.upcast_ref());
        dialog.clone().choose_future(None::<&gtk::Widget>).await
    }

    /// Asks before something is lost. `action` is the name of the button that
    /// goes on; anything else cancels.
    pub async fn confirm(self: &Rc<Self>, title: &str, text: &str, action: &str) -> bool {
        let dialog = adw::AlertDialog::new(Some(title), Some(text));
        dialog.add_responses(&[("cancel", "Cancel"), ("go", action)]);
        dialog.set_response_appearance("go", adw::ResponseAppearance::Destructive);
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        self.ask(&dialog).await == "go"
    }

    /// The window that takes input: the newest dialog, or else the main one.
    pub fn top_window(&self) -> gtk::Window {
        let dialogs = self.dialogs.borrow();
        dialogs.last().and_then(window_of).unwrap_or_else(|| self.window.clone().upcast())
    }

    fn prepare(self: &Rc<Self>, dialog: &adw::Dialog) {
        let below = self.top_window();
        if self.dialogs.borrow().is_empty() {
            // Switching the content off takes the focus away.
            self.focus_before.set(GtkWindowExt::focus(&self.window).as_ref());
        }
        let w = self.clone();
        dialog.connect_root_notify(move |dialog| {
            // Not every way of closing sends the signal below.
            let Some(window) = window_of(dialog) else { return w.dialog_closed(dialog) };
            window.set_transient_for(Some(&below));
            window.set_modal(false);
            window.add_controller(w.quit_keys());
            let w = w.clone();
            window.connect_is_active_notify(move |window| w.window_active_changed(window));
        });
        let w = self.clone();
        dialog.connect_closed(move |dialog| w.dialog_closed(dialog));
        self.dialogs.borrow_mut().push(dialog.clone());
        self.switch_layers();
    }

    /// The app's shortcuts only work in the main window; quitting should
    /// always be possible.
    fn quit_keys(self: &Rc<Self>) -> gtk::ShortcutController {
        let controller = gtk::ShortcutController::new();
        let quit = commands::find("file.quit").unwrap();
        for key in commands::keys(quit, &self.settings.borrow().value.shortcuts) {
            let w = self.clone();
            let action = gtk::CallbackAction::new(move |_, _| {
                w.run(quit.id);
                glib::Propagation::Stop
            });
            let trigger = gtk::ShortcutTrigger::parse_string(&key);
            controller.add_shortcut(gtk::Shortcut::new(trigger, Some(action)));
        }
        controller
    }

    fn dialog_closed(&self, dialog: &adw::Dialog) {
        let before = self.dialogs.borrow().len();
        self.dialogs.borrow_mut().retain(|d| d != dialog);
        if self.dialogs.borrow().len() == before {
            return;
        }
        self.switch_layers();
        if self.dialogs.borrow().is_empty()
            && let Some(widget) = self.focus_before.upgrade()
        {
            widget.grab_focus();
        }
    }

    fn switch_layers(&self) {
        let dialogs = self.dialogs.borrow();
        if let Some(content) = self.window.content() {
            content.set_sensitive(dialogs.is_empty());
        }
        for (i, dialog) in dialogs.iter().enumerate() {
            dialog.set_sensitive(i + 1 == dialogs.len());
        }
    }

    /// Called when the main window or a dialog gains or loses the focus.
    pub fn window_active_changed(self: &Rc<Self>, window: &gtk::Window) {
        if window.is_active() {
            let top = self.top_window();
            if top != *window {
                top.present();
            }
            return;
        }
        // The focus may only be moving to another window of this app.
        let w = self.clone();
        glib::idle_add_local_once(move || {
            let ours = gtk::Window::list_toplevels()
                .iter()
                .any(|t| t.downcast_ref::<gtk::Window>().is_some_and(|t| t.is_active()));
            if !ours {
                w.focus_left();
            }
        });
    }
}
