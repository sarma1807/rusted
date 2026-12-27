//! Splits lines into tokens, one line at a time.

use crate::{Grammar, Style, grammar::Context};
use memchr::memmem;
use regex_automata::{Input, util::captures::Captures};
use std::{collections::HashMap, ops::Range, sync::Arc};

/// Contexts nested deeper than this are ignored.
const MAX_DEPTH: usize = 40;

/// Everything that a line needs to know about the lines before it.
pub type StateId = u32;

/// The state at the beginning of a document.
pub const START: StateId = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// Where the token ends in its line; it starts where the last one ended.
    pub end: u32,
    pub style: Style,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Frame {
    context: u16,
    delimiter: Option<Arc<[u8]>>,
}

type Stack = Vec<Frame>;

pub struct Lexer {
    grammar: Arc<Grammar>,
    states: Vec<Stack>,
    ids: HashMap<Stack, StateId>,
}

fn emit(out: &mut Vec<Token>, end: usize, style: Style) {
    let start = out.last().map_or(0, |t| t.end);
    if end as u32 <= start {
        return;
    }
    match out.last_mut() {
        Some(t) if t.style == style => t.end = end as u32,
        _ => out.push(Token { end: end as u32, style }),
    }
}

impl Lexer {
    pub fn new(grammar: Arc<Grammar>) -> Self {
        let start = vec![Frame { context: 0, delimiter: None }];
        Self { grammar, states: vec![start.clone()], ids: HashMap::from([(start, START)]) }
    }

    /// Finds the tokens of a line, given without its line ending. Returns
    /// the state for the next line.
    pub fn line(&mut self, state: StateId, line: &[u8], out: &mut Vec<Token>) -> StateId {
        out.clear();
        let grammar = self.grammar.clone();
        let mut stack = self.states[state as usize].clone();
        let mut later: Vec<Frame> = vec![];
        let mut at = 0;
        loop {
            let (end, closing) = self.limit(&grammar, &stack, line, at);
            self.run(&grammar, &mut stack, &mut later, line, at..end, out);
            let Some((depth, close)) = closing else { break };
            emit(out, close, grammar.contexts[stack[depth].context as usize].style);
            stack.truncate(depth);
            // `until` ends before its text, which the outer context reads.
            at = close;
        }
        if !line.ends_with(b"\\") {
            while stack.len() > 1 && grammar.contexts[top(&stack)].one_line {
                stack.pop();
            }
        }
        for f in later {
            push(&grammar, &mut stack, f);
        }
        // The rules see bytes, so a match can end inside of a character.
        let mut before = 0;
        out.retain_mut(|t| {
            while line.get(t.end as usize).is_some_and(|b| b & 0xC0 == 0x80) {
                t.end += 1;
            }
            t.end > std::mem::replace(&mut before, t.end)
        });
        if let Some(id) = self.ids.get(&stack) {
            return *id;
        }
        let id = self.states.len() as StateId;
        self.states.push(stack.clone());
        self.ids.insert(stack, id);
        id
    }

    /// How far the innermost context may go: to the end of the line, or to
    /// where an outer context ends (its depth and the end of the closing).
    fn limit(
        &self,
        grammar: &Grammar,
        stack: &Stack,
        line: &[u8],
        at: usize,
    ) -> (usize, Option<(usize, usize)>) {
        let mut best = (line.len(), None);
        for (depth, frame) in stack.iter().enumerate().skip(1) {
            let c = &grammar.contexts[frame.context as usize];
            let found: Option<Range<usize>> = if let Some(until) = &c.until {
                until.find(Input::new(line).range(at..)).map(|m| m.start()..m.start())
            } else if let Some((before, after)) = &c.close {
                let delimiter = frame.delimiter.as_deref().unwrap_or_default();
                if c.close_line {
                    (at == 0 && line.trim_ascii() == delimiter).then_some(0..line.len())
                } else {
                    let text = [before.as_bytes(), delimiter, after.as_bytes()].concat();
                    memmem::find(&line[at..], &text).map(|p| at + p..at + p + text.len())
                }
            } else {
                None
            };
            if let Some(f) = found
                && (best.1.is_none() || f.start < best.0)
            {
                best = (f.start, Some((depth, f.end)));
            }
        }
        best
    }

    fn run(
        &self,
        grammar: &Grammar,
        stack: &mut Stack,
        later: &mut Vec<Frame>,
        line: &[u8],
        range: Range<usize>,
        out: &mut Vec<Token>,
    ) {
        let (mut at, end) = (range.start, range.end);
        // Matches of zero length may change the context, but not forever.
        let mut idle = 0;
        while at < end {
            let context: &Context = &grammar.contexts[top(stack)];
            let Some(m) = context.regex.search(&Input::new(line).range(at..end)) else {
                break;
            };
            let rule = &context.rules[m.pattern().as_usize()];
            let style = rule.style.unwrap_or(context.style);
            emit(out, m.start(), context.style);
            let mut stop = m.end();
            let mut delimiter = None;
            if let Some(re) = &rule.captures {
                let mut caps: Captures = re.create_captures();
                re.captures(Input::new(line).range(m.start()..end), &mut caps);
                if !rule.groups.is_empty() {
                    // Only the groups are used up; the rest of the match is
                    // read again. This stands in for look-ahead.
                    for (i, group_style) in rule.groups.iter().enumerate() {
                        let Some(g) = caps.get_group(i + 1) else { continue };
                        let word = rule
                            .words
                            .then(|| grammar.words[context.words].get(&line[g.start..g.end]));
                        emit(out, g.start, style);
                        emit(out, g.end, word.flatten().unwrap_or(*group_style));
                        stop = g.end;
                    }
                }
                delimiter = (1..caps.group_len())
                    .find_map(|i| caps.get_group(i))
                    .map(|g| line[g.start..g.end].into());
            }
            if rule.groups.is_empty() {
                let word =
                    rule.words.then(|| grammar.words[context.words].get(&line[m.start()..stop]));
                emit(out, stop, word.flatten().unwrap_or(style));
            }
            if rule.pop && stack.len() > 1 {
                stack.pop();
                // An embedded language ends together with its host context.
            }
            let changed = rule.pop || rule.push.is_some();
            if let Some(context) = rule.push {
                let frame = Frame {
                    context,
                    delimiter: grammar.contexts[context as usize]
                        .close
                        .is_some()
                        .then(|| delimiter.unwrap_or_else(|| [].into())),
                };
                if rule.next_line {
                    later.push(frame);
                } else {
                    push(grammar, stack, frame);
                    let c = &grammar.contexts[context as usize];
                    if c.until.is_some() || c.close.is_some() {
                        // The new context may end on this line already.
                        let (limit, closing) = self.limit(grammar, stack, line, stop);
                        if let Some((depth, close)) = closing
                            && limit < end
                        {
                            self.run(grammar, stack, later, line, stop..limit, out);
                            emit(out, close, grammar.contexts[stack[depth].context as usize].style);
                            stack.truncate(depth);
                            stop = close;
                        }
                    }
                }
            }
            if stop > at {
                (at, idle) = (stop, 0);
            } else {
                idle += 1;
                if !changed || idle > 4 {
                    emit(out, at + 1, context.style);
                    (at, idle) = (at + 1, 0);
                }
            }
        }
        emit(out, end, grammar.contexts[top(stack)].style);
    }
}

fn top(stack: &Stack) -> usize {
    stack[stack.len() - 1].context as usize
}

fn push(grammar: &Grammar, stack: &mut Stack, frame: Frame) {
    if stack.len() >= MAX_DEPTH {
        return;
    }
    let embed = grammar.contexts[frame.context as usize].embed;
    stack.push(frame);
    if let Some(context) = embed {
        stack.push(Frame { context, delimiter: None });
    }
}
