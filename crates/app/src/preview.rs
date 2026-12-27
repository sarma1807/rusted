//! The rendered view of Markdown and HTML, in place of the text of a tab.
//!
//! A read-only GtkTextView shows everything: it only lays out what is near the
//! visible part, and its text can be selected. Nothing is loaded from the
//! internet and no scripts run.

use crate::{files::blocking, palette::Palette, tab::Tab, window::Window};
use adw::prelude::*;
use editor_core::settings;
use editor_markup::{Align, Cell, Content, Format, Kind, Look, Paragraph, Span, parse, plain};
use editor_syntax::{Lexer, START, Style, by_id, detect};
use gtk::{gdk, gio, glib, graphene, gsk, pango, subclass::prelude::*};
use std::{
    cell::{Cell as Value, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// Sizes in pixels.
const TEXT_WIDTH: i32 = 820;
const MARGIN: i32 = 24;
const INDENT: i32 = 28;
const GAP: i32 = 12;
const CODE_PADDING: i32 = 10;
/// Tables are made of widgets, which are too slow in large numbers.
const MAX_TABLE_ROWS: usize = 300;
const MAX_IMAGE_BYTES: u64 = 50 << 20;

/// Something drawn behind lines of text.
struct Decoration {
    /// Characters, from the start of the first to the end of the last line.
    start: i32,
    end: i32,
    shape: Shape,
}

enum Shape {
    Code { indent: i32 },
    Quote { indent: i32 },
    Rule { indent: i32 },
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PreviewText {
        pub(super) decorations: RefCell<Vec<Decoration>>,
        pub(super) colors: RefCell<Option<(gdk::RGBA, gdk::RGBA)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreviewText {
        const NAME: &'static str = "EditorPreviewText";
        type Type = super::PreviewText;
        type ParentType = gtk::TextView;
    }

    impl ObjectImpl for PreviewText {}
    impl WidgetImpl for PreviewText {}
    impl TextViewImpl for PreviewText {
        fn snapshot_layer(&self, layer: gtk::TextViewLayer, snapshot: gtk::Snapshot) {
            if layer == gtk::TextViewLayer::BelowText {
                self.obj().draw_decorations(&snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct PreviewText(ObjectSubclass<imp::PreviewText>)
        @extends gtk::TextView, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable,
            gtk::AccessibleText;
}

impl PreviewText {
    fn draw_decorations(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let Some((card, line)) = *imp.colors.borrow() else { return };
        let visible = self.visible_rect();
        let at = |y: i32| self.line_at_y(y).0.offset();
        let (first, last) = (at(visible.y()), at(visible.y() + visible.height()));
        let left = self.left_margin();
        let right = self.width() - self.right_margin();
        let buffer = self.buffer();
        let decorations = imp.decorations.borrow();
        for d in decorations.iter().take_while(|d| d.start <= last).filter(|d| d.end >= first) {
            let (top, _) = self.line_yrange(&buffer.iter_at_offset(d.start));
            let (y, height) = self.line_yrange(&buffer.iter_at_offset(d.end));
            let bottom = y + height;
            let rect = |x: i32, y: i32, w: i32, h: i32| {
                graphene::Rect::new(x as f32, y as f32, w.max(1) as f32, h.max(1) as f32)
            };
            match d.shape {
                Shape::Code { indent } => {
                    let x = left + indent;
                    let area = rect(x, top, right - x, bottom - GAP - top);
                    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(area, 8.0));
                    snapshot.append_color(&card, &area);
                    snapshot.pop();
                }
                Shape::Quote { indent } => {
                    snapshot
                        .append_color(&line, &rect(left + indent + 6, top, 3, bottom - GAP - top));
                }
                Shape::Rule { indent } => {
                    let x = left + indent;
                    snapshot.append_color(&line, &rect(x, (top + bottom - GAP) / 2, right - x, 1));
                }
            }
        }
    }
}

pub struct Preview {
    pub scroll: gtk::ScrolledWindow,
    text: PreviewText,
    links: RefCell<HashMap<gtk::TextTag, Arc<str>>>,
    anchors: RefCell<HashMap<String, i32>>,
    /// Tables, to keep them within the width of the text.
    tables: RefCell<Vec<gtk::ScrolledWindow>>,
    /// Loaded pictures with the size each should have if there is room.
    pictures: Rc<RefCell<Vec<Picture>>>,
    /// Counts the times it was filled, to notice outdated background work.
    generation: Value<u64>,
    first_width: i32,
}

/// Colours of code, found in the background: end of each part and its style.
type Colored = Vec<(usize, Style)>;

fn color_code(language: &str, text: &str) -> Colored {
    let name = language.split([',', ' ', '{']).next().unwrap_or_default();
    let found = by_id(name).or_else(|| detect(&format!("x.{name}"), b""));
    let Some(language) = found.filter(|_| !name.is_empty()) else { return vec![] };
    let mut lexer = Lexer::new(language.grammar());
    let (mut state, mut start, mut tokens, mut out) = (START, 0, vec![], vec![]);
    for line in text.split('\n') {
        state = lexer.line(state, line.as_bytes(), &mut tokens);
        out.extend(tokens.iter().map(|t| (start + t.end as usize, t.style)));
        start += line.len() + 1;
        out.push((start, Style::Text));
    }
    out
}

/// What the language of a tab is rendered as.
pub fn format_of(tab: &Tab) -> Option<Format> {
    match tab.shown_language.get()? {
        "markdown" => Some(Format::Markdown),
        "html" => Some(Format::Html),
        _ => None,
    }
}

fn is_web(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|p| url.starts_with(p))
}

/// The local file that a link or image means, and the place inside it.
fn local_file(url: &str, folder: &Path) -> Option<(PathBuf, String)> {
    let (path, place) = url.split_once('#').unwrap_or((url, ""));
    let path = path.split('?').next().unwrap_or_default();
    let path = match path.strip_prefix("file://") {
        Some(p) => p,
        None if glib::Uri::peek_scheme(path).is_some() || path.starts_with("//") => return None,
        None => path,
    };
    let path = glib::Uri::unescape_string(path, None::<&str>)?;
    Some((folder.join(path.as_str()), place.to_string()))
}

struct Tags {
    table: gtk::TextTagTable,
    known: HashMap<String, gtk::TextTag>,
}

impl Tags {
    /// The tag of this name, made on first use.
    fn get(&mut self, name: &str, make: impl FnOnce() -> gtk::TextTag) -> gtk::TextTag {
        if let Some(t) = self.known.get(name) {
            return t.clone();
        }
        let tag = make();
        self.table.add(&tag);
        self.known.insert(name.to_string(), tag.clone());
        tag
    }
}

impl Preview {
    pub fn new(window: &Rc<Window>, tab: &Rc<Tab>) -> Rc<Self> {
        let text: PreviewText = glib::Object::builder()
            .property("editable", false)
            .property("cursor-visible", false)
            .property("wrap-mode", gtk::WrapMode::WordChar)
            .property("top-margin", MARGIN)
            .property("bottom-margin", MARGIN)
            .build();
        text.update_property(&[gtk::accessible::Property::Label("Preview")]);
        let scroll = gtk::ScrolledWindow::builder()
            .child(&text)
            // Not Never, which would make the window as wide as the widest
            // picture when the preview moves to a narrow column.
            .hscrollbar_policy(gtk::PolicyType::External)
            .vexpand(true)
            // GTK can lose the thin lines of the bars above and below when it
            // redraws what lies under them.
            .margin_top(1)
            .margin_bottom(1)
            .build();
        let this = Rc::new(Self {
            scroll,
            text,
            links: RefCell::default(),
            anchors: RefCell::default(),
            tables: RefCell::default(),
            pictures: Rc::default(),
            generation: Value::default(),
            first_width: tab.root.width(),
        });
        let weak = Rc::downgrade(&this);
        this.scroll.hadjustment().connect_page_size_notify(move |_| {
            // Not while GTK is still giving out sizes.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(p) = weak.upgrade() {
                    p.fit_width();
                }
            });
        });
        this.connect_input(window, tab);
        this
    }

    fn width(&self) -> i32 {
        match self.scroll.hadjustment().page_size() as i32 {
            // Not shown yet.
            0 => self.first_width,
            w => w,
        }
    }

    fn text_width(&self) -> i32 {
        let width = self.width();
        (width - 2 * MARGIN).clamp(100, TEXT_WIDTH)
    }

    fn fit_width(&self) {
        let width = self.width();
        let margin = ((width - TEXT_WIDTH) / 2).max(MARGIN);
        if self.text.left_margin() != margin {
            self.text.set_left_margin(margin);
            self.text.set_right_margin(margin);
        }
        let most = self.text_width();
        for table in self.tables.borrow().iter() {
            let Some(grid) = table.child() else { continue };
            // Text views give widgets the least size they accept, so ask for
            // the size that is wanted.
            let (least, wanted, ..) = grid.measure(gtk::Orientation::Horizontal, -1);
            let width = wanted.min(most);
            let (height, ..) = grid.measure(gtk::Orientation::Vertical, width.max(least));
            table.set_size_request(width, height);
        }
        for (picture, w, h) in self.pictures.borrow().iter() {
            if let Some(p) = picture.upgrade() {
                fit_picture(&p, (*w, *h), most);
            }
        }
    }

    fn link_at(&self, x: f64, y: f64) -> Option<Arc<str>> {
        let (x, y) =
            self.text.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let tags = self.text.iter_at_location(x, y)?.tags();
        let links = self.links.borrow();
        tags.iter().find_map(|t| links.get(t).cloned())
    }

    fn connect_input(self: &Rc<Self>, window: &Rc<Window>, tab: &Rc<Tab>) {
        let click = gtk::GestureClick::new();
        let (p, w, t) = (Rc::downgrade(self), Rc::downgrade(window), Rc::downgrade(tab));
        click.connect_released(move |_, _, x, y| {
            let (Some(p), Some(w), Some(t)) = (p.upgrade(), w.upgrade(), t.upgrade()) else {
                return;
            };
            if !p.text.buffer().has_selection()
                && let Some(url) = p.link_at(x, y)
            {
                w.follow_link(&t, &url);
            }
        });
        self.text.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        let p = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            let Some(p) = p.upgrade() else { return };
            let link = p.link_at(x, y);
            p.text.set_cursor_from_name(Some(if link.is_some() { "pointer" } else { "text" }));
            // Show where a link leads before it is clicked.
            if p.text.tooltip_text().as_deref() != link.as_deref() {
                p.text.set_tooltip_text(link.as_deref());
            }
        });
        self.text.add_controller(motion);

        // The invisible cursor should not have to reach the edge first.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (p, w, t) = (Rc::downgrade(self), Rc::downgrade(window), Rc::downgrade(tab));
        keys.connect_key_pressed(move |_, key, _, state| {
            use gdk::Key;
            let (Some(p), Some(w), Some(t)) = (p.upgrade(), w.upgrade(), t.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            let mods = state & gtk::accelerator_get_default_mod_mask();
            let ctrl = mods == gdk::ModifierType::CONTROL_MASK;
            if !(mods.is_empty() || ctrl && matches!(key, Key::Home | Key::End)) {
                return glib::Propagation::Proceed;
            }
            let v = p.scroll.vadjustment();
            let to = match key {
                Key::Escape => {
                    w.leave_preview(&t);
                    return glib::Propagation::Stop;
                }
                Key::Up | Key::KP_Up => v.value() - 60.0,
                Key::Down | Key::KP_Down => v.value() + 60.0,
                Key::Page_Up | Key::KP_Page_Up => v.value() - v.page_size() * 0.9,
                Key::Page_Down | Key::KP_Page_Down | Key::space => v.value() + v.page_size() * 0.9,
                Key::Home | Key::KP_Home => 0.0,
                Key::End | Key::KP_End => {
                    p.show_offset(p.text.buffer().end_iter().offset());
                    return glib::Propagation::Stop;
                }
                _ => return glib::Propagation::Proceed,
            };
            v.set_value(to);
            glib::Propagation::Stop
        });
        self.text.add_controller(keys);

        let zoom = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        zoom.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = Rc::downgrade(window);
        zoom.connect_scroll(move |c, _, dy| {
            if !c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            if let Some(w) = w.upgrade() {
                w.zoom(if dy < 0.0 { 1 } else { -1 });
            }
            glib::Propagation::Stop
        });
        self.scroll.add_controller(zoom);
    }

    pub fn grab_focus(&self) {
        self.text.grab_focus();
    }

    /// Scrolls so that a place is at the top.
    fn show_offset(&self, offset: i32) {
        let buffer = self.text.buffer();
        let mark = buffer.create_mark(None, &buffer.iter_at_offset(offset), true);
        self.text.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
        buffer.delete_mark(&mark);
    }

    fn show_anchor(&self, name: &str) -> bool {
        let name = glib::Uri::unescape_string(name, None::<&str>).unwrap_or_else(|| name.into());
        let at = self.anchors.borrow().get(name.as_str()).copied();
        if let Some(at) = at {
            self.show_offset(at);
        }
        at.is_some() || name.is_empty()
    }

    fn fill(
        self: &Rc<Self>,
        window: &Rc<Window>,
        tab: &Rc<Tab>,
        paragraphs: &[Paragraph],
        colors: &[Colored],
        palette: &Palette,
        font: &pango::FontDescription,
    ) {
        let table = gtk::TextTagTable::new();
        let mut tags = Tags { table: table.clone(), known: HashMap::new() };
        let mut writer = Writer { text: String::new(), at: 0, marks: vec![], widgets: vec![] };
        let mut decorations: Vec<Decoration> = vec![];
        let mut open_quotes: Vec<(u8, usize)> = vec![];
        let mut links = HashMap::new();
        let mut anchors = HashMap::new();
        let mut colors = colors.iter();

        // The interface font for text, the editor's font for code.
        let size = font.size();
        let base = tags.get("base", || {
            let system = self.text.pango_context().font_description().unwrap_or_default();
            let family = system.family().unwrap_or_else(|| "sans".into());
            gtk::TextTag::builder()
                .family(family)
                .size_points(f64::from(size) * 0.9 / 1024.0)
                .build()
        });
        let mono = font.family().unwrap_or_else(|| "monospace".into());
        let look_tags = |look: &Look, tags: &mut Tags, links: &mut HashMap<_, _>| {
            let mut out = vec![];
            let mut on = |yes: bool, name: &str, make: &dyn Fn() -> gtk::TextTag| {
                if yes {
                    out.push(tags.get(name, make));
                }
            };
            let builder = gtk::TextTag::builder;
            on(look.bold, "bold", &|| builder().weight(700).build());
            on(look.italic, "italic", &|| builder().style(pango::Style::Italic).build());
            on(look.strike, "strike", &|| builder().strikethrough(true).build());
            on(look.underline, "underline", &|| {
                builder().underline(pango::Underline::Single).build()
            });
            on(look.marked, "marked", &|| builder().background_rgba(&palette.search_match).build());
            on(look.code, "code", &|| {
                builder().family(mono.as_str()).background_rgba(&palette.current_line).build()
            });
            on(look.shift != 0, if look.shift > 0 { "sup" } else { "sub" }, &|| {
                builder().rise(i32::from(look.shift) * size / 3).scale(0.75).build()
            });
            if let Some(url) = &look.link {
                let tag = tags.get(&format!("link {url}"), || {
                    builder()
                        .foreground_rgba(&palette.token(Style::Link))
                        .underline(pango::Underline::Single)
                        .build()
                });
                links.insert(tag.clone(), url.clone());
                out.push(tag);
            }
            out
        };

        for p in paragraphs {
            let start = writer.at;
            for a in &p.anchors {
                anchors.entry(a.clone()).or_insert(start);
            }
            // Quotes go on until a paragraph that is not in them.
            let same = p.quotes.iter().zip(&open_quotes).take_while(|(a, b)| **a == b.0).count();
            open_quotes.truncate(same);
            for level in &p.quotes[same..] {
                open_quotes.push((*level, decorations.len()));
                let shape = Shape::Quote { indent: i32::from(*level) * INDENT };
                decorations.push(Decoration { start, end: start, shape });
            }

            let indent = i32::from(p.indent) * INDENT;
            let marked = p.marker.is_some();
            let mut line_tags = vec![base.clone()];
            line_tags.push(tags.get(&format!("indent {} {marked}", p.indent), || {
                let first = if marked { INDENT } else { 0 };
                let tag = gtk::TextTag::builder()
                    .accumulative_margin(true)
                    .left_margin(indent - first)
                    .indent(-first)
                    .build();
                if marked {
                    let mut tabs = pango::TabArray::new(1, true);
                    tabs.set_tab(0, pango::TabAlign::Left, INDENT);
                    tag.set_tabs(Some(&tabs));
                }
                tag
            }));
            let gap = if p.tight { 4 } else { GAP };
            if let Some(m) = &p.marker {
                writer.put(&format!("{m}\t"), &[]);
            }

            let mut spans = |writer: &mut Writer, tags: &mut Tags, spans: &[Span]| {
                for span in spans {
                    let look = look_tags(&span.look, tags, &mut links);
                    match &span.content {
                        Content::Text(t) => {
                            // Line breaks inside a paragraph.
                            writer.put(&t.replace('\n', "\u{2028}"), &look);
                        }
                        Content::Image { source, alt, width } => {
                            if let Some(widget) = self.image(tab, source, alt, *width) {
                                writer.widget(widget);
                                continue;
                            }
                            // Pictures from the internet are only a link.
                            let name = source.rsplit('/').next().unwrap_or_default();
                            let name = if alt.is_empty() { name } else { alt.as_str() };
                            let mut look = span.look.clone();
                            if look.link.is_none() && is_web(source) {
                                look.link = Some(source.as_str().into());
                            }
                            let look = look_tags(&look, tags, &mut links);
                            writer.put(&format!("[Picture: {}]", name.replace('\n', " ")), &look);
                        }
                    }
                }
            };
            match &p.kind {
                Kind::Text(s) => spans(&mut writer, &mut tags, s),
                Kind::Heading(level, s) => {
                    let scale =
                        [2.0, 1.6, 1.3, 1.15, 1.0, 0.9][usize::from(*level).clamp(1, 6) - 1];
                    line_tags.push(tags.get(&format!("heading {level}"), || {
                        gtk::TextTag::builder()
                            .scale(scale)
                            .weight(700)
                            .pixels_above_lines(if start == 0 { 0 } else { GAP })
                            .build()
                    }));
                    spans(&mut writer, &mut tags, s);
                }
                Kind::Code { text, .. } => {
                    let mut from = 0;
                    for (to, style) in colors.next().into_iter().flatten() {
                        let to = (*to).min(text.len());
                        let tag = (*style != Style::Text).then(|| {
                            tags.get(&format!("{style:?}"), || {
                                gtk::TextTag::builder()
                                    .foreground_rgba(&palette.token(*style))
                                    .build()
                            })
                        });
                        writer.put(&text[from..to], tag.as_slice());
                        from = to;
                    }
                    writer.put(&text[from..], &[]);
                    line_tags.push(tags.get("code block", || {
                        gtk::TextTag::builder().family(mono.as_str()).build()
                    }));
                    line_tags.push(tags.get(&format!("code indent {}", p.indent), || {
                        gtk::TextTag::builder()
                            .accumulative_margin(true)
                            .left_margin(indent + CODE_PADDING)
                            .right_margin(CODE_PADDING)
                            .build()
                    }));
                    decorations.push(Decoration {
                        start,
                        end: writer.at,
                        shape: Shape::Code { indent },
                    });
                }
                Kind::Table(rows) => {
                    writer.widget(self.table(window, tab, rows, palette, font));
                }
                Kind::Rule => {
                    let shape = Shape::Rule { indent };
                    decorations.push(Decoration { start, end: start, shape });
                }
            }
            open_quotes.iter().for_each(|q| decorations[q.1].end = writer.at);
            let code = matches!(p.kind, Kind::Code { .. });
            let end = writer.at;
            writer.put("\n", &[]);
            writer.marks.extend(line_tags.into_iter().map(|t| (t, start, writer.at)));
            // Room above the first and below the last line.
            if code {
                let first = tags.get("code first", || {
                    gtk::TextTag::builder().pixels_above_lines(CODE_PADDING).build()
                });
                let Kind::Code { text, .. } = &p.kind else { unreachable!() };
                let line = |s: Option<&str>| s.unwrap_or_default().chars().count() as i32;
                writer.marks.push((first, start, start + line(text.split('\n').next()) + 1));
                let below = tags.get("code last", || {
                    gtk::TextTag::builder().pixels_below_lines(CODE_PADDING + GAP).build()
                });
                writer.marks.push((below, end - line(text.rsplit('\n').next()), writer.at));
            } else {
                let below = tags.get(&format!("below {gap}"), || {
                    gtk::TextTag::builder().pixels_below_lines(gap).build()
                });
                writer.marks.push((below, start, writer.at));
            }
        }

        let buffer = gtk::TextBuffer::new(Some(&table));
        buffer.set_text(&writer.text);
        self.text.set_buffer(Some(&buffer));
        self.tables.borrow_mut().clear();
        self.pictures.borrow_mut().clear();
        for (at, widget) in writer.widgets {
            let anchor = buffer.create_child_anchor(&mut buffer.iter_at_offset(at));
            if let Some(t) = widget.downcast_ref::<gtk::ScrolledWindow>() {
                self.tables.borrow_mut().push(t.clone());
            }
            self.text.add_child_at_anchor(&widget, &anchor);
        }
        for (tag, from, to) in writer.marks {
            buffer.apply_tag(&tag, &buffer.iter_at_offset(from), &buffer.iter_at_offset(to));
        }
        buffer.place_cursor(&buffer.start_iter());
        self.links.replace(links);
        self.anchors.replace(anchors);
        let imp = self.text.imp();
        imp.decorations.replace(decorations);
        imp.colors.replace(Some((palette.current_line, palette.selection_unfocused)));
        self.fit_width();
    }

    /// A picture from a local file, which appears when it is loaded.
    fn image(&self, tab: &Tab, source: &str, alt: &str, width: Option<u32>) -> Option<gtk::Widget> {
        let folder = tab.path().parent()?.to_path_buf();
        let (path, _) = local_file(source, &folder)?;
        let usable = path.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_IMAGE_BYTES);
        if !usable {
            return None;
        }
        let picture = gtk::Picture::builder().alternative_text(alt).can_shrink(true).build();
        let (p, most) = (picture.clone(), self.text_width());
        let pictures = self.pictures.clone();
        glib::spawn_future_local(async move {
            let Ok(image) = blocking(move || gdk::Texture::from_filename(path)).await else {
                return;
            };
            let (w, h) = (image.width().max(1), image.height().max(1));
            let wanted = width.map_or(w, |w| w.clamp(1, 10_000) as i32);
            let height = (f64::from(wanted) * f64::from(h) / f64::from(w)).round() as i32;
            fit_picture(&p, (wanted, height), most);
            p.set_paintable(Some(&image));
            pictures.borrow_mut().push((p.downgrade(), wanted, height));
        });
        Some(picture.upcast())
    }

    fn table(
        &self,
        window: &Rc<Window>,
        tab: &Rc<Tab>,
        rows: &[Vec<Cell>],
        palette: &Palette,
        font: &pango::FontDescription,
    ) -> gtk::Widget {
        let grid = gtk::Grid::builder().css_classes(["preview-table"]).build();
        let size = font.size() * 9 / 10;
        let mono = font.family().unwrap_or_else(|| "monospace".into());
        // Cells that reach down from rows above.
        let mut taken = HashSet::new();
        for (y, row) in rows.iter().take(MAX_TABLE_ROWS).enumerate() {
            let (mut x, y) = (0, y as i32);
            for cell in row {
                while taken.contains(&(x, y)) {
                    x += 1;
                }
                let markup =
                    cell.spans.iter().map(|s| markup(s, palette, &mono)).collect::<String>();
                let label = gtk::Label::builder()
                    .use_markup(true)
                    .label(format!("<span size=\"{size}\">{markup}</span>"))
                    .selectable(true)
                    .wrap(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .max_width_chars(48)
                    .xalign(match cell.align {
                        Align::Start => 0.0,
                        Align::Center => 0.5,
                        Align::End => 1.0,
                    })
                    .yalign(0.0)
                    .build();
                if cell.header {
                    label.add_css_class("preview-header");
                }
                let (w, t) = (Rc::downgrade(window), Rc::downgrade(tab));
                label.connect_activate_link(move |_, url| {
                    if let (Some(w), Some(t)) = (w.upgrade(), t.upgrade()) {
                        w.follow_link(&t, url);
                    }
                    glib::Propagation::Stop
                });
                let (columns, down) = (cell.columns as i32, cell.rows as i32);
                grid.attach(&label, x, y, columns, down);
                for dy in 1..down {
                    for dx in 0..columns {
                        taken.insert((x + dx, y + dy));
                    }
                }
                x += columns;
            }
        }
        if rows.len() > MAX_TABLE_ROWS {
            let more = format!("… and {} more rows, not shown here", rows.len() - MAX_TABLE_ROWS);
            let columns = rows[0].iter().map(|c| c.columns as i32).sum::<i32>().max(1);
            grid.attach(&gtk::Label::new(Some(&more)), 0, MAX_TABLE_ROWS as i32 + 100, columns, 1);
        }
        gtk::ScrolledWindow::builder()
            .child(&grid)
            .vscrollbar_policy(gtk::PolicyType::External)
            .build()
            .upcast()
    }
}

/// A picture, its width and its height.
type Picture = (glib::WeakRef<gtk::Picture>, i32, i32);

fn fit_picture(picture: &gtk::Picture, (width, height): (i32, i32), most: i32) {
    let shown = width.min(most);
    let height = (f64::from(shown) * f64::from(height) / f64::from(width)).round() as i32;
    picture.set_size_request(shown, height.max(1));
}

fn markup(span: &Span, palette: &Palette, mono: &str) -> String {
    let escape = |t: &str| glib::markup_escape_text(t).to_string();
    let mut out = escape(&plain(std::slice::from_ref(span)));
    let look = &span.look;
    let mut wrap = |on: bool, open: &str, close: &str| {
        if on {
            out = format!("<{open}>{out}</{close}>");
        }
    };
    wrap(look.code, &format!("span font_family=\"{}\"", escape(mono)), "span");
    wrap(look.bold, "b", "b");
    wrap(look.italic, "i", "i");
    wrap(look.strike, "s", "s");
    wrap(look.underline, "u", "u");
    wrap(look.marked, &format!("span background=\"{}\"", hex(&palette.search_match)), "span");
    wrap(look.shift > 0, "sup", "sup");
    wrap(look.shift < 0, "sub", "sub");
    if let Some(url) = &look.link {
        out = format!("<a href=\"{0}\" title=\"{0}\">{out}</a>", escape(url));
    }
    out
}

fn hex(c: &gdk::RGBA) -> String {
    let part = |v: f32| (v * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", part(c.red()), part(c.green()), part(c.blue()))
}

/// Collects the text first and its looks separately, which is much faster than
/// adding small pieces to a text buffer.
struct Writer {
    text: String,
    /// Characters so far, including widgets.
    at: i32,
    marks: Vec<(gtk::TextTag, i32, i32)>,
    widgets: Vec<(i32, gtk::Widget)>,
}

impl Writer {
    fn put(&mut self, text: &str, tags: &[gtk::TextTag]) {
        // Not allowed in text buffers.
        let text = text.replace(['\0', '\r'], "");
        let start = self.at;
        self.at += text.chars().count() as i32;
        self.text.push_str(&text);
        self.marks.extend(tags.iter().map(|t| (t.clone(), start, self.at)));
    }

    fn widget(&mut self, widget: gtk::Widget) {
        self.widgets.push((self.at, widget));
        self.at += 1;
    }
}

impl Window {
    pub async fn toggle_preview(self: &Rc<Self>, tab: &Rc<Tab>) {
        if tab.preview.borrow().is_some() {
            self.leave_preview(tab);
            return;
        }
        if format_of(tab).is_none() {
            self.toast("The preview is for Markdown and HTML files");
            return;
        }
        if tab.loading.get().is_some() {
            self.toast("The file is still being read");
            return;
        }
        let preview = Preview::new(self, tab);
        tab.preview.replace(Some(preview.clone()));
        let shown = self.render_preview(tab).await;
        // It may have been closed, or opened again, in the meantime.
        if !tab.preview.borrow().as_ref().is_some_and(|p| Rc::ptr_eq(p, &preview)) {
            return;
        }
        if !shown {
            tab.preview.replace(None);
            return;
        }
        // Start near the place that was visible in the text.
        let part = tab.view.top_line() as f64 / tab.doc().borrow().text().lines().max(1) as f64;
        tab.editor.set_visible(false);
        tab.root.append(&preview.scroll);
        if part > 0.0 {
            let buffer = preview.text.buffer();
            let line = (part * f64::from(buffer.line_count())) as i32;
            if let Some(at) = buffer.iter_at_line(line) {
                preview.show_offset(at.offset());
            }
        }
        if self.current().is_some_and(|t| Rc::ptr_eq(&t, tab)) {
            preview.grab_focus();
        }
        self.update_status();
    }

    pub fn leave_preview(&self, tab: &Rc<Tab>) {
        let Some(preview) = tab.preview.take() else { return };
        if preview.scroll.parent().is_some() {
            tab.root.remove(&preview.scroll);
        }
        tab.editor.set_visible(true);
        // In split view, another column may be in use.
        if self.current().is_some_and(|t| Rc::ptr_eq(&t, tab)) {
            tab.grab_focus();
        }
        self.update_status();
    }

    /// Fills an open preview from the current text, colours and font.
    pub async fn render_preview(self: &Rc<Self>, tab: &Rc<Tab>) -> bool {
        let Some(preview) = tab.preview.borrow().clone() else { return false };
        let Some(format) = format_of(tab) else {
            self.leave_preview(tab);
            return false;
        };
        let generation = preview.generation.get() + 1;
        preview.generation.set(generation);
        let text = tab.doc().borrow().text().clone();
        if text.len() > settings::PREVIEW_MAX_BYTES {
            self.toast(&format!(
                "Too large to preview: the limit is {} MB",
                settings::PREVIEW_MAX_BYTES >> 20
            ));
            self.leave_preview(tab);
            return false;
        }
        let parsed = blocking(move || {
            let data = text.read(0..text.len())?;
            let paragraphs = parse(&String::from_utf8_lossy(&data), format);
            let colors: Vec<_> = paragraphs
                .iter()
                .filter_map(|p| match &p.kind {
                    Kind::Code { language, text } => Some(color_code(language, text)),
                    _ => None,
                })
                .collect();
            std::io::Result::Ok((paragraphs, colors))
        })
        .await;
        if preview.generation.get() != generation {
            return true;
        }
        if !tab.preview.borrow().as_ref().is_some_and(|p| Rc::ptr_eq(p, &preview)) {
            return false;
        }
        let (paragraphs, colors) = match parsed {
            Ok(p) => p,
            Err(e) => {
                self.toast(&format!("The preview failed: {e}"));
                self.leave_preview(tab);
                return false;
            }
        };
        let place = preview.scroll.vadjustment().value();
        preview.fill(self, tab, &paragraphs, &colors, &self.palette(), &self.editor_font());
        if place > 0.0 {
            let v = preview.scroll.vadjustment();
            glib::idle_add_local_once(move || v.set_value(place));
        }
        true
    }

    /// Links only open on a click: web pages in the browser, files in a tab.
    fn follow_link(self: &Rc<Self>, tab: &Rc<Tab>, url: &str) {
        if is_web(url) {
            let w = self.clone();
            gtk::UriLauncher::new(url).launch(
                Some(&self.window),
                None::<&gio::Cancellable>,
                move |r| {
                    if let Err(e) = r {
                        w.toast(&format!("The link could not be opened: {e}"));
                    }
                },
            );
            return;
        }
        let folder = tab.path().parent().map(PathBuf::from).unwrap_or_default();
        match local_file(url, &folder) {
            Some(_) if url.starts_with('#') => {
                let preview = tab.preview.borrow().clone();
                if !preview.is_some_and(|p| p.show_anchor(&url[1..])) {
                    self.toast("This document has no such place");
                }
            }
            Some((path, _)) if path.is_file() => {
                let w = self.clone();
                glib::spawn_future_local(async move {
                    w.open(path).await;
                });
            }
            Some((path, _)) => self.toast(&format!("Not found: {}", path.display())),
            None => self.toast("Links of this kind are not supported"),
        }
    }
}
