//! Syntax highlighting. Produces token styles, never colours.
//!
//! Languages are described in `languages/*.toml`; see `languages/README.md`.

mod grammar;
mod languages;
mod lexer;
#[cfg(test)]
mod tests;

pub use grammar::Grammar;
pub use languages::{Language, all, by_id, detect};
pub use lexer::{Lexer, START, StateId, Token};

/// What a piece of text is. Palettes assign a colour to each style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    Text,
    Comment,
    String,
    Escape,
    Number,
    Keyword,
    Type,
    Constant,
    Function,
    Operator,
    Preprocessor,
    Tag,
    Attribute,
    Heading,
    Emphasis,
    Link,
}
