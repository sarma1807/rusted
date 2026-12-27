//! Turns Markdown and HTML into a flat list of paragraphs for the preview.
//!
//! Markdown becomes HTML first, so both share one converter. Scripts, styles
//! and forms are left out; nothing is ever run or loaded here.

mod html;
#[cfg(test)]
mod tests;

use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Markdown,
    Html,
}

/// How a piece of text looks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub underline: bool,
    pub marked: bool,
    /// Below the line if negative, above if positive.
    pub shift: i8,
    pub link: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Image { source: String, alt: String, width: Option<u32> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub look: Look,
    pub content: Content,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub spans: Vec<Span>,
    pub header: bool,
    pub align: Align,
    pub columns: u32,
    pub rows: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Text(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code { language: String, text: String },
    Table(Vec<Vec<Cell>>),
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub kind: Kind,
    /// How many lists and quotes this is in.
    pub indent: u8,
    /// The levels of `indent` that are quotes.
    pub quotes: Vec<u8>,
    /// Bullet, number or check box in front of the paragraph.
    pub marker: Option<String>,
    /// Belongs closely to the next paragraph, as in a list.
    pub tight: bool,
    /// Names that links inside the document use for this place.
    pub anchors: Vec<String>,
}

pub fn parse(text: &str, format: Format) -> Vec<Paragraph> {
    match format {
        Format::Html => html::convert(text),
        Format::Markdown => {
            use pulldown_cmark::{Options, Parser};
            let options = Options::ENABLE_TABLES
                | Options::ENABLE_FOOTNOTES
                | Options::ENABLE_STRIKETHROUGH
                | Options::ENABLE_TASKLISTS
                | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
            let mut html = String::with_capacity(text.len() * 3 / 2);
            pulldown_cmark::html::push_html(&mut html, Parser::new_ext(text, options));
            html::convert(&html)
        }
    }
}

/// The text of spans without their looks.
pub fn plain(spans: &[Span]) -> String {
    spans
        .iter()
        .map(|s| match &s.content {
            Content::Text(t) => t.as_str(),
            Content::Image { alt, .. } => alt.as_str(),
        })
        .collect()
}
