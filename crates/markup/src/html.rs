use crate::{Align, Cell, Content, Kind, Look, Paragraph, Span, plain};
use html5ever::{Attribute, parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::{cell::RefCell, collections::HashMap};

/// Deeper nesting is cut off, to keep the stack small.
const MAX_DEPTH: usize = 400;

pub fn convert(html: &str) -> Vec<Paragraph> {
    let dom = parse_document(RcDom::default(), Default::default()).one(html);
    let mut c = Converter::default();
    c.children(&dom.document, &Look::default(), 0);
    c.flush();
    c.paragraphs
}

#[derive(Default)]
struct Converter {
    paragraphs: Vec<Paragraph>,
    /// The paragraph being filled.
    spans: Vec<Span>,
    heading: Option<u8>,
    indent: u8,
    quotes: Vec<u8>,
    marker: Option<String>,
    tight: bool,
    anchors: Vec<String>,
    slugs: HashMap<String, usize>,
}

fn attribute(attributes: &RefCell<Vec<Attribute>>, name: &str) -> Option<String> {
    attributes.borrow().iter().find(|a| &*a.name.local == name).map(|a| a.value.to_string())
}

/// All text below a node, as it is.
fn raw_text(node: &Handle, depth: usize, out: &mut String) {
    if let NodeData::Text { contents } = &node.data {
        out.push_str(&contents.borrow());
    }
    if let NodeData::Element { name, .. } = &node.data
        && &*name.local == "br"
    {
        out.push('\n');
    }
    if depth < MAX_DEPTH {
        node.children.borrow().iter().for_each(|c| raw_text(c, depth + 1, out));
    }
}

fn code_language(node: &Handle) -> Option<String> {
    let NodeData::Element { attrs, .. } = &node.data else { return None };
    let class = attribute(attrs, "class")?;
    class.split_whitespace().find_map(|c| c.strip_prefix("language-")).map(str::to_lowercase)
}

/// The name GitHub gives a heading, for links such as `#getting-started`.
fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| match c {
            ' ' | '-' => Some('-'),
            '_' => Some('_'),
            c if c.is_alphanumeric() => c.to_lowercase().next(),
            _ => None,
        })
        .collect()
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "body"
            | "caption"
            | "center"
            | "dd"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "header"
            | "hgroup"
            | "html"
            | "legend"
            | "main"
            | "nav"
            | "p"
            | "search"
            | "section"
            | "summary"
    )
}

impl Converter {
    fn add(&mut self, kind: Kind) {
        self.paragraphs.push(Paragraph {
            kind,
            indent: self.indent,
            quotes: self.quotes.clone(),
            marker: self.marker.take(),
            tight: self.tight,
            anchors: std::mem::take(&mut self.anchors),
        });
    }

    /// Ends the current paragraph.
    fn flush(&mut self) {
        while let Some(Span { content: Content::Text(t), .. }) = self.spans.last_mut() {
            t.truncate(t.trim_end().len());
            if !t.is_empty() {
                break;
            }
            self.spans.pop();
        }
        if self.spans.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        match self.heading {
            None => self.add(Kind::Text(spans)),
            Some(level) => {
                let name = slug(&plain(&spans));
                let used = self.slugs.entry(name.clone()).or_default();
                self.anchors.push(if *used == 0 { name } else { format!("{name}-{used}") });
                *used += 1;
                self.add(Kind::Heading(level, spans));
            }
        }
    }

    fn push(&mut self, text: &str, look: &Look) {
        match self.spans.last_mut() {
            Some(Span { look: l, content: Content::Text(t) }) if l == look => t.push_str(text),
            _ => {
                let content = Content::Text(text.into());
                self.spans.push(Span { look: look.clone(), content });
            }
        }
    }

    /// Adds text with every run of white space as one space.
    fn text(&mut self, text: &str, look: &Look) {
        let mut out = String::new();
        let mut space = match self.spans.last().map(|s| &s.content) {
            None => true,
            Some(Content::Text(t)) => t.ends_with([' ', '\n']),
            Some(Content::Image { .. }) => false,
        };
        for c in text.chars() {
            let blank = matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c');
            if !blank || !space {
                out.push(if blank { ' ' } else { c });
            }
            space = blank;
        }
        if !out.is_empty() {
            self.push(&out, look);
        }
    }

    fn children(&mut self, node: &Handle, look: &Look, depth: usize) {
        if depth < MAX_DEPTH {
            node.children.borrow().iter().for_each(|c| self.node(c, look, depth + 1));
        }
    }

    fn block(&mut self, node: &Handle, look: &Look, depth: usize) {
        self.flush();
        self.children(node, look, depth);
        self.flush();
    }

    /// What is in `node`, one step further to the right.
    fn indented(&mut self, node: &Handle, look: &Look, depth: usize) {
        let outer = self.indent;
        self.indent = outer.saturating_add(1);
        self.children(node, look, depth);
        self.flush();
        self.indent = outer;
    }

    fn node(&mut self, node: &Handle, look: &Look, depth: usize) {
        let (name, attrs) = match &node.data {
            NodeData::Text { contents } => return self.text(&contents.borrow(), look),
            NodeData::Element { name, attrs, .. } => (&*name.local, attrs),
            _ => return,
        };
        let get = |key: &str| attribute(attrs, key);
        if get("hidden").is_some() {
            return;
        }
        let named = get("id").or_else(|| get("name").filter(|_| name == "a"));
        if let Some(id) = named.filter(|n| !n.is_empty()) {
            if name != "a" && is_block(name) {
                self.flush();
            }
            self.anchors.push(id);
        }
        let mut look = look.clone();
        match name {
            "script" | "style" | "head" | "template" | "noscript" | "svg" | "math" | "iframe"
            | "object" | "video" | "audio" | "canvas" | "button" | "select" | "textarea"
            | "datalist" => return,
            "b" | "strong" | "th" | "dt" | "summary" | "legend" => look.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" | "address" => look.italic = true,
            "code" | "kbd" | "samp" | "tt" => look.code = true,
            "s" | "del" | "strike" => look.strike = true,
            "u" | "ins" => look.underline = true,
            "mark" => look.marked = true,
            "sub" => look.shift = -1,
            "sup" => look.shift = 1,
            "a" => look.link = get("href").map(|h| h.trim().into()),
            "br" => return self.push("\n", &look),
            "img" => {
                let content = Content::Image {
                    source: get("src").unwrap_or_default().trim().into(),
                    alt: get("alt").unwrap_or_default(),
                    width: get("width").and_then(|w| w.trim_end_matches("px").parse().ok()),
                };
                self.spans.push(Span { look, content });
                return;
            }
            "input" => {
                if get("type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) {
                    let mark = if get("checked").is_some() { "☑" } else { "☐" };
                    if self.marker.is_some() && self.spans.is_empty() {
                        self.marker = Some(mark.into());
                    } else {
                        self.push(mark, &look);
                    }
                }
                return;
            }
            "hr" => {
                self.flush();
                return self.add(Kind::Rule);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                let before = self.heading.replace(name.as_bytes()[1] - b'0');
                self.children(node, &look, depth);
                self.flush();
                self.heading = before;
                return;
            }
            "pre" | "listing" | "xmp" => {
                self.flush();
                let mut text = String::new();
                raw_text(node, depth, &mut text);
                let language = code_language(node)
                    .or_else(|| node.children.borrow().iter().find_map(code_language));
                let text = text.trim_end_matches('\n').to_string();
                return self.add(Kind::Code { language: language.unwrap_or_default(), text });
            }
            "blockquote" => {
                self.flush();
                let tight = std::mem::take(&mut self.tight);
                self.quotes.push(self.indent);
                self.indented(node, &look, depth);
                self.quotes.pop();
                self.tight = tight;
                return;
            }
            "ul" | "ol" | "menu" | "dir" => {
                self.flush();
                let start = get("start").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
                return self.list(node, &look, (name == "ol").then_some(start), depth);
            }
            // An item outside of any list.
            "li" => return self.item(node, &look, "•".into(), depth),
            "table" => {
                self.flush();
                return self.table(node, &look, depth);
            }
            "dd" => {
                self.flush();
                return self.indented(node, &look, depth);
            }
            _ => {}
        }
        if is_block(name) {
            self.block(node, &look, depth);
        } else {
            self.children(node, &look, depth);
        }
    }

    fn list(&mut self, node: &Handle, look: &Look, mut number: Option<i64>, depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        for child in node.children.borrow().iter() {
            let NodeData::Element { name, attrs, .. } = &child.data else { continue };
            if &*name.local != "li" {
                // Wrong, but common: a list directly in a list.
                self.node(child, look, depth + 1);
                continue;
            }
            let own = attribute(attrs, "value").and_then(|v| v.trim().parse().ok());
            if let (Some(n), Some(own)) = (number.as_mut(), own) {
                *n = own;
            }
            let bullet = if self.indent.is_multiple_of(2) { "•" } else { "◦" };
            let marker = number.map_or(bullet.to_string(), |n| format!("{n}."));
            self.item(child, look, marker, depth + 1);
            number = number.map(|n| n.saturating_add(1));
        }
        // Leave room after the list, but not between its items.
        if !self.tight
            && let Some(last) = self.paragraphs.last_mut()
        {
            last.tight = false;
        }
    }

    fn item(&mut self, node: &Handle, look: &Look, marker: String, depth: usize) {
        self.flush();
        if let NodeData::Element { attrs, .. } = &node.data {
            self.anchors.extend(attribute(attrs, "id"));
        }
        let before = (self.tight, self.marker.replace(marker));
        let outer = self.indent;
        self.indent = outer.saturating_add(1);
        self.tight = true;
        self.children(node, look, depth);
        self.flush();
        if self.marker.is_some() {
            self.add(Kind::Text(vec![]));
        }
        self.indent = outer;
        (self.tight, self.marker) = before;
    }

    fn table(&mut self, node: &Handle, look: &Look, depth: usize) {
        let mut rows = vec![];
        self.rows(node, look, depth, &mut rows);
        rows.retain(|r: &Vec<Cell>| !r.is_empty());
        if !rows.is_empty() {
            self.add(Kind::Table(rows));
        }
    }

    fn rows(&mut self, node: &Handle, look: &Look, depth: usize, rows: &mut Vec<Vec<Cell>>) {
        if depth >= MAX_DEPTH {
            return;
        }
        for child in node.children.borrow().iter() {
            let NodeData::Element { name, attrs, .. } = &child.data else { continue };
            match &*name.local {
                "tr" => rows.push(vec![]),
                "thead" | "tbody" | "tfoot" => {}
                "caption" => {
                    self.block(child, look, depth + 1);
                    continue;
                }
                kind @ ("td" | "th") => {
                    let mut look = look.clone();
                    look.bold |= kind == "th";
                    let cell = Self::cell(child, &look, kind == "th", attrs, depth + 1);
                    if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                    continue;
                }
                _ => continue,
            }
            self.rows(child, look, depth + 1, rows);
        }
    }

    fn cell(
        node: &Handle,
        look: &Look,
        header: bool,
        attrs: &RefCell<Vec<Attribute>>,
        depth: usize,
    ) -> Cell {
        // Whatever a cell holds becomes lines of text.
        let mut inner = Self::default();
        inner.children(node, look, depth);
        inner.flush();
        let mut spans: Vec<Span> = vec![];
        for p in inner.paragraphs {
            let plain = |t: String| Span { look: Look::default(), content: Content::Text(t) };
            if !spans.is_empty() {
                spans.push(plain("\n".into()));
            }
            spans.extend(p.marker.map(|m| plain(m + " ")));
            match p.kind {
                Kind::Text(s) | Kind::Heading(_, s) => spans.extend(s),
                Kind::Code { text, .. } => spans.push(Span {
                    look: Look { code: true, ..Look::default() },
                    content: Content::Text(text),
                }),
                Kind::Table(rows) => {
                    for (i, cell) in rows.into_iter().flatten().enumerate() {
                        if i > 0 {
                            spans.push(plain("\n".into()));
                        }
                        spans.extend(cell.spans);
                    }
                }
                Kind::Rule => {}
            }
        }
        let align = attribute(attrs, "align").unwrap_or_default().to_lowercase();
        let style = attribute(attrs, "style").unwrap_or_default().to_lowercase().replace(' ', "");
        let is = |a: &str| align == a || style.contains(&format!("text-align:{a}"));
        let count = |name: &str| {
            attribute(attrs, name).and_then(|n| n.trim().parse().ok()).unwrap_or(1).clamp(1, 100)
        };
        Cell {
            spans,
            header,
            align: if is("center") {
                Align::Center
            } else if is("right") {
                Align::End
            } else {
                Align::Start
            },
            columns: count("colspan"),
            rows: count("rowspan"),
        }
    }
}
