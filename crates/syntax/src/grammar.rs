//! Reads a language file and compiles its rules.

use crate::{Language, Style, by_id};
use regex_automata::{meta::Regex, util::syntax};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Source {
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    /// Whole file names, such as `.bashrc`.
    #[serde(default)]
    pub files: Vec<String>,
    /// Programs named in a `#!` line.
    #[serde(default)]
    pub interpreters: Vec<String>,
    /// Lowercase beginnings of the first line.
    #[serde(default)]
    pub starts_with: Vec<String>,
    pub comment: Option<String>,
    #[serde(default)]
    ignore_case: bool,
    /// A language whose words and contexts are used too.
    base: Option<String>,
    #[serde(default)]
    words: BTreeMap<Style, String>,
    #[serde(default)]
    contexts: BTreeMap<String, ContextSource>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContextSource {
    style: Option<Style>,
    #[serde(default)]
    one_line: bool,
    until: Option<String>,
    embed: Option<String>,
    close: Option<String>,
    #[serde(default)]
    close_line: bool,
    #[serde(default)]
    rules: Vec<RuleSource>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleSource {
    include: Option<String>,
    #[serde(rename = "match")]
    pattern: Option<String>,
    style: Option<Style>,
    #[serde(default)]
    groups: Vec<Style>,
    #[serde(default)]
    words: bool,
    push: Option<String>,
    #[serde(default)]
    pop: bool,
    #[serde(default)]
    next_line: bool,
}

/// The compiled rules of a language, with those of languages embedded in it.
pub struct Grammar {
    pub(crate) contexts: Vec<Context>,
    pub(crate) words: Vec<Words>,
}

/// Keywords by their text; lowercase if case does not matter.
pub(crate) struct Words {
    map: HashMap<Box<[u8]>, Style>,
    ignore_case: bool,
    longest: usize,
}

impl Words {
    pub fn get(&self, word: &[u8]) -> Option<Style> {
        if word.len() > self.longest {
            return None;
        }
        if self.ignore_case {
            return self.map.get(word.to_ascii_lowercase().as_slice()).copied();
        }
        self.map.get(word).copied()
    }
}

pub(crate) struct Context {
    /// Style of text that no rule matches.
    pub style: Style,
    /// Ends with the line, unless a backslash continues it.
    pub one_line: bool,
    /// Ends before this, whatever nested contexts are open.
    pub until: Option<Regex>,
    /// Entered right after this one.
    pub embed: Option<u16>,
    /// Ends after this text, where % stands for the captured delimiter.
    pub close: Option<(String, String)>,
    /// The delimiter must be alone on its line.
    pub close_line: bool,
    /// All patterns of the context together; the first that matches wins.
    pub regex: Regex,
    pub rules: Vec<Rule>,
    pub words: usize,
}

pub(crate) struct Rule {
    pub style: Option<Style>,
    /// Finds the groups, for rules that style them separately or that
    /// remember a delimiter.
    pub captures: Option<Regex>,
    pub groups: Vec<Style>,
    pub words: bool,
    pub push: Option<u16>,
    pub pop: bool,
    /// Take effect only when the line ends.
    pub next_line: bool,
}

/// Deepest inheritance and nesting of `include`.
const MAX_DEPTH: usize = 8;

fn compile(patterns: &[&str], ignore_case: bool, what: &str) -> Regex {
    Regex::builder()
        // Bytes, not characters: faster, and any input is valid.
        .syntax(syntax::Config::new().unicode(false).utf8(false).case_insensitive(ignore_case))
        .configure(Regex::config().utf8_empty(false).hybrid_cache_capacity(512 << 10))
        .build_many(patterns)
        .unwrap_or_else(|e| panic!("{what}: {e} in {patterns:?}"))
}

struct Builder {
    grammar: Grammar,
    /// Contexts by language and name, numbered when first mentioned.
    ids: HashMap<(String, String), u16>,
    todo: Vec<(String, String)>,
    merged: HashMap<String, (usize, bool, BTreeMap<String, ContextSource>)>,
}

impl Grammar {
    pub(crate) fn new(language: &Language) -> Self {
        let mut b = Builder {
            grammar: Self { contexts: vec![], words: vec![] },
            ids: HashMap::new(),
            todo: vec![],
            merged: HashMap::new(),
        };
        b.id(language.id, "main");
        let mut done = 0;
        while done < b.todo.len() {
            let (language, name) = b.todo[done].clone();
            let context = b.context(&language, &name);
            b.grammar.contexts.push(context);
            done += 1;
        }
        b.grammar
    }
}

impl Builder {
    fn id(&mut self, language: &str, name: &str) -> u16 {
        let key = (language.to_string(), name.to_string());
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        let id = self.todo.len() as u16;
        self.todo.push(key.clone());
        self.ids.insert(key, id);
        id
    }

    /// Loads a language, adding what it takes over from its base.
    fn load(&mut self, language: &str) {
        if self.merged.contains_key(language) {
            return;
        }
        let mut chain = vec![];
        let mut next = Some(language.to_string());
        while let Some(id) = next {
            assert!(chain.len() < MAX_DEPTH, "{language}: endless base");
            let l = by_id(&id).unwrap_or_else(|| panic!("{language}: no language {id}"));
            chain.push(l.source());
            next = l.source().base.clone();
        }
        let ignore_case = chain[0].ignore_case;
        let (mut map, mut contexts) = (HashMap::new(), BTreeMap::new());
        for s in chain.iter().rev() {
            for (style, words) in &s.words {
                for w in words.split_whitespace() {
                    let w = if ignore_case { w.to_ascii_lowercase() } else { w.to_string() };
                    map.insert(w.into_bytes().into_boxed_slice(), *style);
                }
            }
            contexts.extend(s.contexts.clone());
        }
        let longest = map.keys().map(|k| k.len()).max().unwrap_or(0);
        self.grammar.words.push(Words { map, ignore_case, longest });
        let words = self.grammar.words.len() - 1;
        self.merged.insert(language.into(), (words, ignore_case, contexts));
    }

    fn rules(&self, language: &str, name: &str, depth: usize) -> Vec<RuleSource> {
        let context = self.merged[language]
            .2
            .get(name)
            .unwrap_or_else(|| panic!("{language}: no context {name}"));
        assert!(depth < MAX_DEPTH, "{language}/{name}: endless include");
        let mut out = vec![];
        for r in &context.rules {
            match &r.include {
                Some(other) => out.extend(self.rules(language, other, depth + 1)),
                None => out.push(r.clone()),
            }
        }
        out
    }

    fn context(&mut self, language: &str, name: &str) -> Context {
        self.load(language);
        let sources = self.rules(language, name, 0);
        let (words, ignore_case, contexts) = &self.merged[language];
        let (words, ignore_case) = (*words, *ignore_case);
        let c = contexts[name].clone();
        let what = format!("{language}/{name}");
        let patterns: Vec<&str> =
            sources.iter().map(|r| r.pattern.as_deref().expect("rule without match")).collect();
        let regex = compile(&patterns, ignore_case, &what);
        let mut rules = vec![];
        for r in &sources {
            let push = r.push.as_ref().map(|p| self.id(language, p));
            let delimiter = r
                .push
                .as_ref()
                .is_some_and(|p| self.merged[language].2.get(p).is_some_and(|c| c.close.is_some()));
            let captures = (delimiter || !r.groups.is_empty())
                .then(|| compile(&[r.pattern.as_deref().unwrap()], ignore_case, &what));
            rules.push(Rule {
                style: r.style,
                captures,
                groups: r.groups.clone(),
                words: r.words,
                push,
                pop: r.pop,
                next_line: r.next_line,
            });
        }
        Context {
            style: c.style.unwrap_or(Style::Text),
            one_line: c.one_line,
            until: c.until.as_ref().map(|u| compile(&[u], true, &what)),
            embed: c.embed.as_ref().map(|e| self.id(e, "main")),
            close: c.close.as_ref().map(|s| {
                let (a, b) = s.split_once('%').expect("close without %");
                (a.into(), b.into())
            }),
            close_line: c.close_line,
            regex,
            rules,
            words,
        }
    }
}
