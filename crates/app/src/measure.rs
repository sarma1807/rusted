//! Times key presses and frames, for `scripts/build_app.sh bench`. Only part of
//! builds with the `measure` feature, never of the released app.

use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

thread_local! {
    static KEYS: RefCell<Vec<f64>> = const { RefCell::new(vec![]) };
    static FRAMES: RefCell<Vec<f64>> = const { RefCell::new(vec![]) };
}

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1000.0
}

pub fn key<T>(f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = f();
    KEYS.with_borrow_mut(|k| k.push(ms(start)));
    result
}

/// Records how long each frame takes to lay out, draw and render, and prints
/// everything when the user signal arrives.
pub fn watch(window: &impl IsA<gtk::Widget>) {
    let clock = window.frame_clock().unwrap();
    let begin = Rc::new(Cell::new(Instant::now()));
    let b = begin.clone();
    clock.connect_before_paint(move |_| b.set(Instant::now()));
    clock.connect_after_paint(move |_| FRAMES.with_borrow_mut(|f| f.push(ms(begin.get()))));
    glib_unix::unix_signal_add_local(10, || {
        for (name, values) in [("keys", &KEYS), ("frames", &FRAMES)] {
            let mut v = values.take();
            v.sort_by(f64::total_cmp);
            let at = |p: usize| v.get(v.len().saturating_sub(1) * p / 100).copied().unwrap_or(0.0);
            eprintln!("MEASURED {name} {} {:.2} {:.2} {:.2}", v.len(), at(50), at(95), at(100));
        }
        gtk::glib::ControlFlow::Continue
    });
}
