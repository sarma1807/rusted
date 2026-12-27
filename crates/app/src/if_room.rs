//! Shows a widget only where it has room, instead of making the window wider.

use gtk::{glib, prelude::*, subclass::prelude::*};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct IfRoom;

    #[glib::object_subclass]
    impl ObjectSubclass for IfRoom {
        const NAME: &'static str = "EditorIfRoom";
        type Type = super::IfRoom;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for IfRoom {
        fn dispose(&self) {
            if let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for IfRoom {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else { return (0, 0, -1, -1) };
            let (min, natural, ..) = child.measure(orientation, -1);
            let min = if orientation == gtk::Orientation::Horizontal { 0 } else { min };
            (min, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let Some(child) = self.obj().first_child().filter(|c| c.is_visible()) else { return };
            let fits = width >= child.measure(gtk::Orientation::Horizontal, -1).0;
            child.set_child_visible(fits);
            if fits {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct IfRoom(ObjectSubclass<imp::IfRoom>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl IfRoom {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let this: Self = glib::Object::new();
        child.set_parent(&this);
        this
    }
}
