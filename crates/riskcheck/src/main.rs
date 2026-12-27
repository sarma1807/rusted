//! riskcheck blank          measure an empty window
//! riskcheck control        measure frame gaps with a tiny change per frame
//! riskcheck FILE           measure a read-only view while scrolling FILE

mod doc;
mod source;
mod view;

use adw::prelude::*;
use gtk::glib;
use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

fn memory(label: &str) {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap();
    let kb = |key: &str| -> u64 {
        let line = text.lines().find(|l| l.starts_with(key)).unwrap();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    };
    let private = kb("Private_Clean:") + kb("Private_Dirty:");
    println!("memory {label}: private {} MB, pss {} MB", private / 1024, kb("Pss:") / 1024);
}

fn since_launch_ms() -> Option<u128> {
    let start: u128 = std::env::var("T0_NS").ok()?.parse().ok()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((now.as_nanos() - start) / 1_000_000)
}

fn percentiles(label: &str, mut us: Vec<u32>) {
    if us.is_empty() {
        println!("{label}: no samples");
        return;
    }
    us.sort_unstable();
    let at = |p: usize| f64::from(us[(us.len() - 1) * p / 100]) / 1000.0;
    let late = us.iter().filter(|t| **t > 25_000).count();
    println!(
        "{label}: median {:.2} ms, p99 {:.2} ms, max {:.2} ms, over 25 ms (missed frame): {late}/{}",
        at(50),
        at(99),
        at(100),
        us.len()
    );
}

fn main() -> glib::ExitCode {
    let arg = std::env::args().nth(1).expect("usage: riskcheck blank|FILE");
    let app = adw::Application::builder()
        .application_id("org.example.RiskCheck")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let content = adw::ToolbarView::new();
        content.add_top_bar(&adw::HeaderBar::new());
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Risk check")
            .default_width(1000)
            .default_height(700)
            .content(&content)
            .build();
        let view = (arg != "blank" && arg != "control").then(|| {
            let doc = doc::Doc::open(&PathBuf::from(&arg), 32 << 20).expect("open failed");
            let view = view::View::new(doc);
            content.set_content(Some(&view));
            view
        });
        let control = (arg == "control").then(|| {
            let label = gtk::Label::new(None);
            content.set_content(Some(&label));
            label
        });
        window.present();
        let clock = window.frame_clock().expect("no frame clock");
        let first = Cell::new(true);
        clock.connect_after_paint(move |_| {
            if first.replace(false) {
                println!("first frame: {:?} ms after launch", since_launch_ms().unwrap_or(0));
            }
        });
        let window = window.downgrade();
        glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_secs(3)).await;
            memory("at rest");
            if let Some(label) = control {
                let n = Cell::new(0);
                let gaps = frame_gaps(&label, move |l| {
                    n.set(n.get() + 1);
                    l.set_text(&n.get().to_string());
                })
                .await;
                percentiles("Control frame gap", gaps);
            }
            if let Some(view) = view {
                while !view.index_ready() {
                    glib::timeout_future(Duration::from_millis(20)).await;
                }
                view.report_index();
                for mode in [view::Mode::Smooth, view::Mode::Jump, view::Mode::Sideways] {
                    let (draw, frames) = run(&view, mode).await;
                    percentiles(&format!("{mode:?} draw time"), draw);
                    percentiles(&format!("{mode:?} frame gap"), frames);
                }
                memory("after scrolling");
            }
            if let Some(w) = window.upgrade() {
                println!(
                    "renderer: {}",
                    w.renderer().map_or("none".into(), |r| r.type_().to_string())
                );
                w.close();
            }
        });
    });
    app.run_with_args::<&str>(&[])
}

/// Moves the view on every frame; returns draw times and frame gaps.
async fn run(view: &view::View, mode: view::Mode) -> (Vec<u32>, Vec<u32>) {
    view.take_draw_times();
    let gaps = frame_gaps(view, move |v| v.advance(mode)).await;
    (view.take_draw_times(), gaps)
}

/// Runs `step` on every frame for three seconds and returns the frame gaps.
async fn frame_gaps<W: IsA<gtk::Widget>>(widget: &W, step: impl Fn(&W) + 'static) -> Vec<u32> {
    let gaps = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (g, last) = (gaps.clone(), Cell::new(0i64));
    let tick = widget.add_tick_callback(move |w, clock| {
        let now = clock.frame_time();
        let before = last.replace(now);
        if before != 0 {
            g.borrow_mut().push((now - before) as u32);
        }
        step(w);
        glib::ControlFlow::Continue
    });
    glib::timeout_future(Duration::from_secs(3)).await;
    tick.remove();
    gaps.take()
}
