//! The list of languages, and which one a file is written in.

use crate::grammar::{Grammar, Source};
use std::sync::{Arc, LazyLock, OnceLock};

pub struct Language {
    /// Permanent name, stored in session files.
    pub id: &'static str,
    source: &'static str,
    parsed: OnceLock<Source>,
    grammar: OnceLock<Arc<Grammar>>,
}

macro_rules! languages {
    ($($id:literal)*) => {
        static ALL: LazyLock<Vec<Language>> = LazyLock::new(|| vec![$(Language {
            id: $id,
            source: include_str!(concat!("../languages/", $id, ".toml")),
            parsed: OnceLock::new(),
            grammar: OnceLock::new(),
        }),*]);
    };
}

languages! {
    "c" "cpp" "css" "go" "html" "ini" "java" "javascript" "json" "markdown"
    "python" "rust" "shell" "sql" "toml" "typescript" "xml" "yaml"
}

pub fn all() -> &'static [Language] {
    &ALL
}

pub fn by_id(id: &str) -> Option<&'static Language> {
    ALL.iter().find(|l| l.id == id)
}

impl Language {
    pub(crate) fn source(&self) -> &Source {
        self.parsed.get_or_init(|| {
            toml::from_str(self.source).unwrap_or_else(|e| panic!("languages/{}: {e}", self.id))
        })
    }

    pub fn name(&self) -> &str {
        &self.source().name
    }

    /// What starts a line comment.
    pub fn comment(&self) -> Option<&str> {
        self.source().comment.as_deref()
    }

    /// The rules, compiled on first use.
    pub fn grammar(&self) -> Arc<Grammar> {
        self.grammar.get_or_init(|| Arc::new(Grammar::new(self))).clone()
    }
}

/// Finds the language from the file name, or else from the first line.
pub fn detect(file_name: &str, first_line: &[u8]) -> Option<&'static Language> {
    let name = file_name.to_ascii_lowercase();
    let named = |l: &&Language| l.source().files.iter().any(|f| f.eq_ignore_ascii_case(&name));
    if let Some(l) = ALL.iter().find(named) {
        return Some(l);
    }
    if let Some((_, extension)) = name.rsplit_once('.')
        && let Some(l) = ALL.iter().find(|l| l.source().extensions.iter().any(|e| e == extension))
    {
        return Some(l);
    }
    let first = String::from_utf8_lossy(&first_line[..first_line.len().min(200)]);
    let first = first.trim_start_matches('\u{feff}').trim();
    if let Some(command) = first.strip_prefix("#!") {
        let mut words = command.split_whitespace().map(|w| w.rsplit('/').next().unwrap_or(w));
        let program = match words.next()? {
            "env" => words.find(|w| !w.starts_with('-') && !w.contains('='))?,
            p => p,
        };
        let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        return ALL.iter().find(|l| l.source().interpreters.iter().any(|i| i == program));
    }
    let lower = first.to_ascii_lowercase();
    ALL.iter().find(|l| l.source().starts_with.iter().any(|s| lower.starts_with(s.as_str())))
}
