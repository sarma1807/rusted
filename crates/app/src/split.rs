//! Split view: up to three files side by side. The tab bar stays in charge:
//! the selected tab is the active column, so commands need not know about
//! columns. The content of a tab moves between its page and a column.

use crate::{tab::Tab, window::Window};
use adw::prelude::*;
use editor_core::settings::SPLIT_MAX_COLUMNS;
use gtk::{glib, pango};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Column {
    root: gtk::Box,
    header: gtk::Label,
    body: adw::Bin,
    tab: RefCell<Option<Rc<Tab>>>,
    title: RefCell<Option<glib::Binding>>,
}

pub struct Split {
    pub area: adw::Bin,
    columns: Vec<Column>,
    on: Cell<bool>,
    active: Cell<usize>,
    /// Widgets are being moved, which also moves the focus.
    moving: Cell<bool>,
}

impl Column {
    fn new() -> Self {
        let header = gtk::Label::builder()
            .css_classes(["split-header", "caption"])
            .ellipsize(pango::EllipsizeMode::Middle)
            .build();
        let body = adw::Bin::builder().vexpand(true).hexpand(true).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_width_request(80);
        root.append(&header);
        root.append(&body);
        Self { root, header, body, tab: RefCell::default(), title: RefCell::default() }
    }

    fn clear(&self) {
        if let Some(b) = self.title.take() {
            b.unbind();
        }
        if let Some(tab) = self.tab.take() {
            self.body.set_child(gtk::Widget::NONE);
            tab.holder.set_child(Some(&tab.root));
        }
    }

    fn show(&self, tab: &Rc<Tab>) {
        tab.holder.set_child(gtk::Widget::NONE);
        self.body.set_child(Some(&tab.root));
        if let Some(page) = &*tab.page.borrow() {
            let title = page.bind_property("title", &self.header, "label").sync_create().build();
            self.title.replace(Some(title));
        }
        self.tab.replace(Some(tab.clone()));
    }

    fn holds(&self, tab: Option<&Rc<Tab>>) -> bool {
        match (&*self.tab.borrow(), tab) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Split {
    pub fn new() -> Self {
        Self {
            area: adw::Bin::builder().visible(false).vexpand(true).build(),
            columns: (0..SPLIT_MAX_COLUMNS).map(|_| Column::new()).collect(),
            on: Cell::default(),
            active: Cell::default(),
            moving: Cell::default(),
        }
    }

    pub fn is_on(&self) -> bool {
        self.on.get()
    }

    /// The visible files from left to right; none if split view is off.
    pub fn tabs(&self) -> Vec<Rc<Tab>> {
        self.columns.iter().filter_map(|c| c.tab.borrow().clone()).collect()
    }

    /// Puts the first `count` columns next to each other, equally wide.
    fn arrange(&self, count: usize, width: i32) {
        self.area.set_child(gtk::Widget::NONE);
        for c in &self.columns {
            if let Some(p) = c.root.parent().and_downcast::<gtk::Paned>() {
                p.set_start_child(gtk::Widget::NONE);
                p.set_end_child(gtk::Widget::NONE);
            }
        }
        let mut right: Option<gtk::Widget> = None;
        for c in self.columns[..count].iter().rev() {
            right = Some(match right {
                None => c.root.clone().upcast(),
                Some(right) => gtk::Paned::builder()
                    .start_child(&c.root)
                    .end_child(&right)
                    .shrink_start_child(false)
                    .shrink_end_child(false)
                    .position(width / count as i32)
                    .build()
                    .upcast(),
            });
        }
        self.area.set_child(right.as_ref());
    }

    /// Shows `tabs` in the columns and leaves columns alone that stay the same.
    fn set(&self, tabs: &[Rc<Tab>], width: i32) {
        let before = self.tabs().len();
        let changed: Vec<_> = self
            .columns
            .iter()
            .enumerate()
            .filter(|(i, c)| !c.holds(tabs.get(*i)))
            .map(|(i, c)| (c, tabs.get(i)))
            .collect();
        changed.iter().for_each(|(c, _)| c.clear());
        for (c, tab) in changed {
            if let Some(t) = tab {
                c.show(t);
            }
        }
        if before != tabs.len() {
            self.arrange(tabs.len(), width);
        }
    }

    fn mark_active(&self, current: &Rc<Tab>) {
        for (i, c) in self.columns.iter().enumerate() {
            if c.holds(Some(current)) {
                self.active.set(i);
                c.header.add_css_class("active");
            } else {
                c.header.remove_css_class("active");
            }
        }
    }
}

/// Which files the columns show. `shown` is what they show now, `order` is
/// the order of the tabs, which contains `current`. Files keep their column
/// where possible; a hidden file that becomes current takes the active one.
fn choose<T: Copy + PartialEq>(shown: &[T], active: usize, order: &[T], current: T) -> Vec<T> {
    let place = |t: T| order.iter().position(|o| *o == t);
    let mut slots: Vec<Option<T>> =
        shown.iter().map(|t| place(*t).is_some().then_some(*t)).collect();
    let add = |slots: &mut Vec<Option<T>>, t: T| {
        if let Some(free) = slots.iter_mut().find(|s| s.is_none()) {
            *free = Some(t);
        } else {
            let after = slots.iter().position(|s| s.and_then(place) > place(t));
            slots.insert(after.unwrap_or(slots.len()), Some(t));
        }
    };
    if !slots.contains(&Some(current)) {
        if slots.len() >= SPLIT_MAX_COLUMNS && slots.iter().all(Option::is_some) {
            slots[active.min(SPLIT_MAX_COLUMNS - 1)] = Some(current);
        } else {
            add(&mut slots, current);
        }
    }
    // The nearest hidden files fill up the rest.
    let middle = place(current).unwrap_or(0);
    let mut near: Vec<T> = order.to_vec();
    near.sort_by_key(|t| place(*t).map(|p| (p.abs_diff(middle), p < middle)));
    for t in near {
        if slots.iter().flatten().count() == SPLIT_MAX_COLUMNS {
            break;
        }
        if !slots.contains(&Some(t)) {
            add(&mut slots, t);
        }
    }
    slots.into_iter().flatten().collect()
}

impl Window {
    /// A click or a key press in a column makes it the active one.
    pub fn connect_split(self: &Rc<Self>) {
        // Not a focus controller for each column: those lose track when their
        // content moves away while it has the focus.
        let w = self.clone();
        self.window.connect_focus_widget_notify(move |window| {
            let Some(focus) = gtk::prelude::GtkWindowExt::focus(window) else { return };
            if w.split.moving.get() || !focus.is_ancestor(&w.split.area) {
                return;
            }
            let tab = w.split.tabs().into_iter().find(|t| focus.is_ancestor(&t.root));
            if let Some(page) = tab.and_then(|t| t.page.borrow().clone()) {
                w.tab_view.set_selected_page(&page);
            }
        });
        for (i, c) in self.split.columns.iter().enumerate() {
            let click = gtk::GestureClick::new();
            let w = self.clone();
            click.connect_pressed(move |_, _, _, _| {
                let tab = w.split.columns[i].tab.borrow().clone();
                if let Some(t) = tab {
                    w.select(&t);
                }
            });
            c.header.add_controller(click);
        }
    }

    pub fn toggle_split(self: &Rc<Self>) {
        if self.split.on.get() {
            self.close_split();
        } else {
            self.open_split(&[]);
        }
        self.save_session();
    }

    /// Turns split view on, with `tabs` in the columns as far as possible.
    pub fn open_split(self: &Rc<Self>, tabs: &[Rc<Tab>]) {
        if self.tabs.borrow().len() < 2 {
            self.toast("Split view needs at least 2 open files");
            self.sync_action_states();
            return;
        }
        self.split.on.set(true);
        self.show_columns(tabs);
        self.sync_action_states();
        if let Some(t) = self.current() {
            t.grab_focus();
        }
    }

    fn close_split(self: &Rc<Self>) {
        self.end_compare();
        self.split.on.set(false);
        self.split.moving.set(true);
        self.split.set(&[], 0);
        self.split.area.set_visible(false);
        self.tab_view.set_visible(true);
        self.split.moving.set(false);
        self.sync_action_states();
        if let Some(t) = self.current() {
            t.grab_focus();
        }
    }

    /// Call when tabs were opened, closed, selected or moved.
    pub fn update_split(self: &Rc<Self>) {
        if !self.split.on.get() || self.split.moving.get() {
            return;
        }
        if self.tabs.borrow().len() < 2 {
            self.close_split();
        } else {
            self.show_columns(&self.split.tabs());
            self.compare_columns();
        }
    }

    fn show_columns(self: &Rc<Self>, shown: &[Rc<Tab>]) {
        let order = self.tabs_in_order();
        let Some(current) = self.current() else { return };
        let ids = |tabs: &[Rc<Tab>]| tabs.iter().map(Rc::as_ptr).collect::<Vec<_>>();
        let order_ids = ids(&order);
        let mut chosen =
            choose(&ids(shown), self.split.active.get(), &order_ids, Rc::as_ptr(&current));
        if chosen.len() == order.len() {
            // Nothing is hidden, so the columns can follow the tab bar.
            chosen = order_ids;
        }
        let tabs: Vec<_> = chosen
            .iter()
            .filter_map(|id| order.iter().find(|t| Rc::as_ptr(t) == *id).cloned())
            .collect();
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let in_text = focus.is_some_and(|f| f.is_ancestor(&self.split.area));
        let width = self.split.area.width().max(self.tab_view.width());
        self.split.moving.set(true);
        self.split.set(&tabs, width);
        self.tab_view.set_visible(false);
        self.split.area.set_visible(true);
        self.split.moving.set(false);
        self.split.mark_active(&current);
        if in_text && !current.has_focus() {
            current.grab_focus();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::choose;

    fn check(shown: &str, active: usize, order: &str, current: char) -> String {
        let chars = |s: &str| s.chars().collect::<Vec<_>>();
        choose(&chars(shown), active, &chars(order), current).into_iter().collect()
    }

    #[test]
    fn starts_with_the_current_file_and_its_neighbours() {
        assert_eq!(check("", 0, "AB", 'B'), "AB");
        assert_eq!(check("", 0, "ABCD", 'B'), "ABC");
        assert_eq!(check("", 0, "ABCD", 'A'), "ABC");
        assert_eq!(check("", 0, "ABCDE", 'E'), "CDE");
    }

    #[test]
    fn a_hidden_file_takes_the_active_column() {
        assert_eq!(check("ABC", 1, "ABCD", 'D'), "ADC");
        assert_eq!(check("ADC", 1, "ABCD", 'C'), "ADC");
        assert_eq!(check("AB", 0, "AXB", 'X'), "AXB");
    }

    #[test]
    fn a_hidden_file_replaces_a_closed_one() {
        assert_eq!(check("ABC", 1, "ACD", 'C'), "ADC");
        assert_eq!(check("ABC", 1, "AC", 'C'), "AC");
        assert_eq!(check("ABC", 0, "BCDE", 'E'), "EBC");
    }
}
