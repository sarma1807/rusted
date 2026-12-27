//! Bare text view: draws only the visible rows and columns.

use crate::doc::Doc;
use gtk::{glib, pango, prelude::*, subclass::prelude::*};
use std::{
    cell::{Cell, OnceCell, RefCell},
    time::Instant,
};

#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Smooth,
    Jump,
    Sideways,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct View {
        pub doc: OnceCell<Doc>,
        pub top: Cell<u64>,
        pub left: Cell<u64>,
        pub seed: Cell<u64>,
        pub draw_times: RefCell<Vec<u32>>,
        pub layout: OnceCell<(pango::Layout, f32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for View {
        const NAME: &'static str = "RiskView";
        type Type = super::View;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for View {}

    impl WidgetImpl for View {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let start = Instant::now();
            let widget = self.obj();
            let doc = self.doc.get().unwrap();
            let (layout, height) = self.layout.get_or_init(|| {
                let layout = widget.create_pango_layout(Some("X"));
                layout.set_font_description(Some(&pango::FontDescription::from_string(
                    "Monospace 11",
                )));
                let height = layout.pixel_size().1 as f32;
                (layout, height)
            });
            let color = widget.color();
            let rows = (widget.height() as f32 / height).ceil() as u64;
            snapshot.push_clip(&gtk::graphene::Rect::new(
                0.0,
                0.0,
                widget.width() as f32,
                widget.height() as f32,
            ));
            for row in 0..rows {
                let bytes = match doc.line_part(self.top.get() + row, self.left.get(), 512) {
                    Ok(Some(b)) => b,
                    Ok(None) => break,
                    Err(e) => e.to_string().into_bytes(),
                };
                layout.set_text(&String::from_utf8_lossy(&bytes).replace('\0', "\u{fffd}"));
                snapshot.save();
                snapshot.translate(&gtk::graphene::Point::new(4.0, row as f32 * height));
                snapshot.append_layout(layout, &color);
                snapshot.restore();
            }
            snapshot.pop();
            self.draw_times.borrow_mut().push(start.elapsed().as_micros() as u32);
        }
    }
}

glib::wrapper! {
    pub struct View(ObjectSubclass<imp::View>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl View {
    pub fn new(doc: Doc) -> Self {
        let view: Self =
            glib::Object::builder().property("hexpand", true).property("vexpand", true).build();
        view.imp().doc.set(doc).ok();
        view.imp().seed.set(12345);
        view
    }

    pub fn advance(&self, mode: Mode) {
        let imp = self.imp();
        let doc = imp.doc.get().unwrap();
        // xorshift: repeatable pseudo-random jumps
        let mut s = imp.seed.get();
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        imp.seed.set(s);
        match mode {
            Mode::Smooth => imp.top.set((imp.top.get() + 3) % doc.lines()),
            Mode::Jump => imp.top.set(s % doc.lines()),
            // On a one-line file this jumps through the whole line.
            Mode::Sideways if doc.lines() == 1 => imp.left.set(s % doc.len),
            Mode::Sideways => imp.left.set((imp.left.get() + 1) % 60),
        }
        self.queue_draw();
    }

    pub fn take_draw_times(&self) -> Vec<u32> {
        self.imp().draw_times.take()
    }

    /// True once indexing has finished; panics if it failed.
    pub fn index_ready(&self) -> bool {
        self.imp().doc.get().unwrap().index_time().is_some()
    }

    pub fn report_index(&self) {
        let doc = self.imp().doc.get().unwrap();
        println!(
            "file: {} MB, {} lines, snapshot: {}, index time: {:?}",
            doc.len >> 20,
            doc.lines(),
            doc.snapshot,
            doc.index_time()
        );
    }
}
