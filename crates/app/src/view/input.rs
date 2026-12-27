//! Keyboard, mouse and input methods.

use super::{Drag, EditorView, MARGIN};
use editor_core::{
    block, ops,
    ops::Motion,
    selection::{Block, Caret, Selection},
    wrap::{self, Row},
};
use gtk::{gdk, glib, prelude::*, subclass::prelude::*};
use std::io;

#[cfg(feature = "measure")]
use crate::measure::key as timed;
#[cfg(not(feature = "measure"))]
fn timed<T>(f: impl FnOnce() -> T) -> T {
    f()
}

impl EditorView {
    pub(super) fn set_up(&self) {
        let imp = self.imp();
        self.set_overflow(gtk::Overflow::Hidden);
        self.set_cursor_from_name(Some("text"));

        imp.vadj.connect_value_changed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |a| {
                if !view.imp().syncing.get() {
                    view.scroll_to(a.value());
                }
            }
        ));
        imp.hadj.connect_value_changed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |a| {
                if !view.imp().syncing.get() {
                    view.imp().left.set(a.value());
                    view.queue_draw();
                }
            }
        ));

        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&imp.im));
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| timed(|| view.key_pressed(key, state))
        ));
        self.add_controller(keys);

        let held = gtk::EventControllerKey::new();
        held.set_propagation_phase(gtk::PropagationPhase::Capture);
        held.connect_key_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                view.pause_input_method(state | modifier(key));
                glib::Propagation::Proceed
            }
        ));
        held.connect_key_released(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, key, _, state| view.pause_input_method(state - modifier(key))
        ));
        self.add_controller(held);

        imp.im.connect_commit(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, text| timed(|| {
                view.imp().preedit.take();
                let over = view.imp().overwrite.get();
                view.edit(|d, s| match over {
                    true => ops::overwrite(d, s, text.as_bytes()),
                    false => ops::insert(d, s, text.as_bytes(), true),
                });
            })
        ));
        imp.im.connect_preedit_changed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |im| {
                view.imp().preedit.replace(im.preedit_string().0.into());
                view.queue_draw();
            }
        ));
        imp.im.connect_retrieve_surrounding(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            false,
            move |im| {
                let (line, chars) = view.spoken_line();
                let at = line.char_indices().nth(chars as usize).map_or(line.len(), |c| c.0);
                im.set_surrounding_with_selection(&line, at as i32, at as i32);
                true
            }
        ));

        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.imp().im_paused.set(false);
                view.imp().im.focus_in();
                view.restart_blink();
                view.queue_draw();
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                view.imp().im.focus_out();
                view.queue_draw();
            }
        ));
        self.add_controller(focus);

        self.set_up_mouse();
        self.set_up_diff();

        // Measure the font again when the display or text scale changes.
        let again = glib::clone!(
            #[weak(rename_to = view)]
            self,
            move || {
                view.imp().layout.take();
                view.queue_resize();
            }
        );
        let again2 = again.clone();
        self.connect_scale_factor_notify(move |_| again());
        self.settings().connect_gtk_xft_dpi_notify(move |_| again2());
    }

    fn set_up_mouse(&self) {
        let click = gtk::GestureClick::new();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |g, n, x, y| view.pressed(g.current_event_state(), n, x, y)
        ));
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |g, dx, dy| {
                if let Some((x, y)) = g.start_point() {
                    view.dragged(x + dx, y + dy);
                }
            }
        ));
        let end = glib::clone!(
            #[weak(rename_to = view)]
            self,
            move || {
                view.imp().drag.set(Drag::None);
                if let Some(t) = view.imp().drag_scroll.take() {
                    t.remove();
                }
                let sel = view.selection();
                if !sel.is_empty() {
                    view.put_on_clipboard(&view.primary_clipboard(), &sel);
                }
            }
        );
        let end2 = end.clone();
        drag.connect_drag_end(move |_, _, _| end());
        click.connect_cancel(move |_, _| end2());
        self.add_controller(click.clone());
        self.add_controller(drag.clone());
        drag.group_with(&click);

        let middle = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
        middle.connect_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _, x, y| {
                view.grab_focus();
                if let Ok(at) = view.offset_at(x, y) {
                    view.set_selection(Selection::caret(Caret::at(at)));
                    view.paste(&view.primary_clipboard());
                }
            }
        ));
        self.add_controller(middle);

        let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        right.connect_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _, x, y| {
                view.grab_focus();
                if view.imp().selection.borrow().is_empty()
                    && let Ok(at) = view.offset_at(x, y)
                {
                    view.set_selection(Selection::caret(Caret::at(at)));
                }
                if let Some(menu) = view.imp().menu.get() {
                    menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                    menu.popup();
                }
            }
        ));
        self.add_controller(right);

        let flags =
            gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::KINETIC;
        let scroll = gtk::EventControllerScroll::new(flags);
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |c, dx, dy| {
                let state = c.current_event_state();
                if state.contains(gdk::ModifierType::CONTROL_MASK) {
                    if dy != 0.0 {
                        view.emit_by_name::<()>("zoom", &[&(if dy < 0.0 { 1i32 } else { -1 })]);
                    }
                    return glib::Propagation::Stop;
                }
                let step = if c.unit() == gdk::ScrollUnit::Wheel {
                    view.metrics().height * 3.0
                } else {
                    1.0
                };
                let shift = state.contains(gdk::ModifierType::SHIFT_MASK) && dx == 0.0;
                let (dx, dy) = if shift { (dy, 0.0) } else { (dx, dy) };
                view.scroll_by(dx * step, dy * step);
                glib::Propagation::Stop
            }
        ));
        scroll.connect_decelerate(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, vx, vy| view.glide(vx, vy)
        ));
        self.add_controller(scroll);
    }

    /// Lets touchpad scrolling run out smoothly.
    fn glide(&self, vx: f64, vy: f64) {
        let state = std::cell::Cell::new((vx, vy, 0i64));
        self.add_tick_callback(move |view, clock| {
            let (vx, vy, before) = state.get();
            let now = clock.frame_time();
            let dt = if before == 0 { 0.0 } else { (now - before) as f64 / 1e6 };
            view.scroll_by(vx * dt, vy * dt);
            let slow = (-4.0 * dt).exp();
            state.set((vx * slow, vy * slow, now));
            if vx.hypot(vy) < 20.0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    }

    /// IBus takes Ctrl+Shift+U in every program, to enter characters by their
    /// code, and the key never gets here. If a command uses that shortcut,
    /// the input method is detached for as long as Ctrl and Shift are held.
    fn pause_input_method(&self, held: gdk::ModifierType) {
        let imp = self.imp();
        let both = held.contains(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK);
        if both == imp.im_paused.get() || !self.has_focus() {
            return;
        }
        if !both {
            imp.im_paused.set(false);
            imp.im.focus_in();
            return;
        }
        let used = gtk::gio::Application::default()
            .and_downcast::<gtk::Application>()
            .is_some_and(|app| !app.actions_for_accel("<Control><Shift>u").is_empty());
        // Never interrupt text that is being composed.
        if used && imp.preedit.borrow().is_empty() {
            imp.im_paused.set(true);
            imp.im.focus_out();
        }
    }

    fn key_pressed(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        use gdk::Key;
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = state.contains(gdk::ModifierType::ALT_MASK);
        if state.contains(gdk::ModifierType::SUPER_MASK) {
            return glib::Propagation::Proceed;
        }
        let page = (self.page() - 1).max(1);
        let motion = match key {
            Key::Left | Key::KP_Left if ctrl => Some(Motion::WordLeft),
            Key::Right | Key::KP_Right if ctrl => Some(Motion::WordRight),
            Key::Left | Key::KP_Left => Some(Motion::Left),
            Key::Right | Key::KP_Right => Some(Motion::Right),
            Key::Home | Key::KP_Home if ctrl => Some(Motion::DocStart),
            Key::End | Key::KP_End if ctrl => Some(Motion::DocEnd),
            Key::Home | Key::KP_Home => Some(Motion::LineStart),
            Key::End | Key::KP_End => Some(Motion::LineEnd),
            Key::Up | Key::KP_Up => Some(Motion::Up(1)),
            Key::Down | Key::KP_Down => Some(Motion::Down(1)),
            Key::Page_Up | Key::KP_Page_Up => Some(Motion::Up(page as u64)),
            Key::Page_Down | Key::KP_Page_Down => Some(Motion::Down(page as u64)),
            _ => None,
        };
        if let Some(m) = motion {
            match (alt, ctrl, m) {
                (true, false, _) if shift => self.edit(|d, s| block::extend(d, s, m)),
                (true, _, _) => return glib::Propagation::Proceed,
                (_, true, Motion::Up(1)) => self.scroll_by(0.0, -self.metrics().height),
                (_, true, Motion::Down(1)) => self.scroll_by(0.0, self.metrics().height),
                (_, _, Motion::Up(n)) => self.move_vertically(-(n as i64), shift),
                (_, _, Motion::Down(n)) => self.move_vertically(n as i64, shift),
                _ => self.edit(|d, s| ops::move_carets(d, s, m, shift)),
            }
            return glib::Propagation::Stop;
        }
        if alt {
            return glib::Propagation::Proceed;
        }
        match key {
            Key::BackSpace => {
                let m = if ctrl { Motion::WordLeft } else { Motion::Left };
                self.edit(|d, s| ops::delete(d, s, m));
            }
            Key::Delete | Key::KP_Delete if !shift => {
                let m = if ctrl { Motion::WordRight } else { Motion::Right };
                self.edit(|d, s| ops::delete(d, s, m));
            }
            Key::Return | Key::KP_Enter | Key::ISO_Enter if !ctrl => {
                let unit = self.indent_unit();
                self.edit(|d, s| ops::newline(d, s, &unit));
            }
            Key::Tab | Key::KP_Tab if !ctrl => self.tab(),
            Key::ISO_Left_Tab if !ctrl => self.edit(ops::outdent),
            Key::Escape => {
                let sel = self.selection();
                let several = !matches!(&sel, Selection::Carets(c, _) if c.len() == 1);
                if !several && sel.is_empty() {
                    return glib::Propagation::Proceed;
                }
                self.edit(|d, s| {
                    ops::collapse_block(d, s)?;
                    *s = Selection::caret(Caret::at(s.main().unwrap().head));
                    Ok(())
                });
            }
            Key::Menu => {
                if let Some(menu) = self.imp().menu.get() {
                    menu.popup();
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn tab(&self) {
        let unit = self.indent_unit();
        let spaces = self.imp().insert_spaces.get();
        self.edit(|d, s| {
            if let Selection::Carets(c, main) = &*s {
                let lines = |c: &Caret| -> io::Result<bool> {
                    Ok(d.text().line_of(c.start())? != d.text().line_of(c.end())?)
                };
                if lines(&c[*main])? {
                    return ops::indent(d, s, &unit);
                }
                let text = ops::tab_text(d, c[*main].start(), spaces)?;
                return ops::insert(d, s, text.as_bytes(), true);
            }
            ops::insert(d, s, unit.as_bytes(), true)
        });
    }

    fn move_vertically(&self, rows: i64, extend: bool) {
        let wrap = self.wrap_cols();
        self.edit(|d, s| {
            ops::collapse_block(d, s)?;
            let Selection::Carets(carets, main) = s else { unreachable!() };
            for c in carets.iter_mut() {
                let (head, goal) = wrap::vertical(d, c.head, c.goal, rows, wrap)?;
                let anchor = if extend { c.anchor } else { head };
                *c = Caret { anchor, head, goal: Some(goal) };
            }
            *s = Selection::carets(std::mem::take(carets), *main);
            Ok(())
        });
    }

    // ---- Mouse ----

    /// Row and column under the pointer. The column may be past the line end.
    fn place(&self, x: f64, y: f64) -> io::Result<(Row, u64)> {
        let imp = self.imp();
        let m = self.metrics();
        let rows = ((y + imp.top_offset.get()) / m.height).floor() as i64;
        let doc = self.document();
        let doc = doc.borrow();
        let row = wrap::step(&doc, imp.top.get(), rows, self.wrap_cols())?;
        let x = ((x - self.text_x() + imp.left.get()) / m.width).round().max(0.0);
        Ok((row, x as u64))
    }

    pub(super) fn offset_at(&self, x: f64, y: f64) -> io::Result<u64> {
        let (row, x) = self.place(x, y)?;
        wrap::at_x(&self.document().borrow(), row, x, self.wrap_cols())
    }

    /// Line and column in the document, for column selection.
    fn cell_at(&self, x: f64, y: f64) -> io::Result<(u64, u64)> {
        let (row, x) = self.place(x, y)?;
        let doc = self.document();
        let doc = doc.borrow();
        let base = wrap::LineRows::new(&doc, row.line, self.wrap_cols())?.start(&doc, row.part)?;
        Ok((row.line, base.col + x))
    }

    fn pressed(&self, state: gdk::ModifierType, n: i32, x: f64, y: f64) {
        let button = self.diff_button_at(x, y);
        self.grab_focus();
        self.imp().im.reset();
        if let Some(b) = button {
            self.imp().drag.set(Drag::None);
            return self.diff_clicked(b);
        }
        self.imp().pointer.set((x, y));
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = state.contains(gdk::ModifierType::ALT_MASK);
        let act = || -> io::Result<()> {
            if alt {
                let cell = self.cell_at(x, y)?;
                let anchor = match self.selection() {
                    Selection::Block(b) if shift => b.anchor,
                    _ => cell,
                };
                self.imp().drag.set(Drag::Block);
                self.set_selection(Selection::Block(Block { anchor, head: cell }));
                return Ok(());
            }
            let at = self.offset_at(x, y)?;
            let doc = self.document();
            let doc = doc.borrow();
            let on_numbers = x < self.text_x() - MARGIN / 2.0;
            let (drag, sel) = if n >= 3 || on_numbers {
                let line = doc.text().line_of(at)?;
                let (a, b) = (doc.text().line_start(line)?, doc.text().line_start(line + 1)?);
                (Drag::Lines(line), Selection::caret(Caret::new(a, b)))
            } else if n == 2 {
                let w = ops::word_at(&doc, at)?;
                (Drag::Words(w.start, w.end), Selection::caret(Caret::new(w.start, w.end)))
            } else if let (true, Some(c)) = (shift, self.selection().main()) {
                (Drag::Chars, Selection::caret(Caret::new(c.anchor, at)))
            } else if let (true, Selection::Carets(mut c, _)) = (ctrl, self.selection()) {
                c.push(Caret::at(at));
                let main = c.len() - 1;
                (Drag::Chars, Selection::carets(c, main))
            } else {
                (Drag::Chars, Selection::caret(Caret::at(at)))
            };
            drop(doc);
            self.imp().drag.set(drag);
            self.set_selection(sel);
            Ok(())
        };
        if let Err(e) = act() {
            self.fail(&e);
        }
    }

    fn dragged(&self, x: f64, y: f64) {
        self.imp().pointer.set((x, y));
        let outside = y < 0.0 || y > f64::from(self.height()) || x > f64::from(self.width());
        if outside && self.imp().drag_scroll.borrow().is_none() {
            let tick = self.add_tick_callback(|view, _| {
                let (x, y) = view.imp().pointer.get();
                let beyond = |v: f64, max: i32| (v - f64::from(max)).max(0.0) + v.min(0.0);
                view.scroll_by(beyond(x, view.width()) / 4.0, beyond(y, view.height()) / 4.0);
                view.extend_to_pointer();
                glib::ControlFlow::Continue
            });
            self.imp().drag_scroll.replace(Some(tick));
        } else if !outside && let Some(t) = self.imp().drag_scroll.take() {
            t.remove();
        }
        self.extend_to_pointer();
    }

    fn extend_to_pointer(&self) {
        let (x, y) = self.imp().pointer.get();
        let (x, y) = (x.max(0.0), y.clamp(0.0, f64::from(self.height()) - 1.0));
        let new = || -> io::Result<Option<Selection>> {
            let drag = self.imp().drag.get();
            if drag == Drag::Block {
                let Selection::Block(b) = self.selection() else { return Ok(None) };
                let head = self.cell_at(x, y)?;
                return Ok(Some(Selection::Block(Block { head, ..b })));
            }
            let at = self.offset_at(x, y)?;
            let doc = self.document();
            let doc = doc.borrow();
            let join = |a: u64, b: u64, c: u64, d: u64| {
                if c < a { Caret::new(b, c) } else { Caret::new(a, d.max(b)) }
            };
            Ok(match drag {
                Drag::None | Drag::Block => None,
                Drag::Chars => {
                    let Selection::Carets(mut c, main) = self.selection() else { return Ok(None) };
                    c[main] = Caret::new(c[main].anchor, at);
                    Some(Selection::carets(c, main))
                }
                Drag::Words(a, b) => {
                    let w = ops::word_at(&doc, at)?;
                    Some(Selection::caret(join(a, b, w.start, w.end)))
                }
                Drag::Lines(first) => {
                    let text = doc.text();
                    let line = text.line_of(at)?;
                    let start = |l| text.line_start(l);
                    let (a, b) = (start(first)?, start(first + 1)?);
                    Some(Selection::caret(join(a, b, start(line)?, start(line + 1)?)))
                }
            })
        };
        match new() {
            Ok(Some(s)) if s != self.selection() => {
                self.imp().selection.replace(s);
                self.moved(self.imp().drag_scroll.borrow().is_none());
            }
            Ok(_) => {}
            Err(e) => self.fail(&e),
        }
    }
}

/// The modifier a key stands for: its own event does not count it reliably.
fn modifier(key: gdk::Key) -> gdk::ModifierType {
    match key {
        gdk::Key::Control_L | gdk::Key::Control_R => gdk::ModifierType::CONTROL_MASK,
        gdk::Key::Shift_L | gdk::Key::Shift_R => gdk::ModifierType::SHIFT_MASK,
        _ => gdk::ModifierType::empty(),
    }
}
