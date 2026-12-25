//! Reads an Nginx configuration: directives of words, each ended by a `;` or holding others in
//! `{}`. It never fails.

use serde::Serialize;

use crate::words::{BLOCKS, TABLES, directive};

/// A range of bytes, sent as `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(into = "(usize, usize)")]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl From<Span> for (usize, usize) {
    fn from(span: Span) -> Self {
        (span.start, span.end)
    }
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn of(self, text: &str) -> &str {
        &text[self.start..self.end]
    }

    pub fn touches(self, offset: usize) -> bool {
        self.start <= offset && offset <= self.end
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    pub name: Span,
    pub args: Vec<Span>,
    /// With its `;` or block.
    pub whole: Span,
    /// The block with its braces, when it has one.
    pub block: Option<Span>,
    /// The directive whose block it is in.
    pub parent: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub span: Span,
    pub key: &'static str,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// In the order they begin, those in a block after it.
    pub directives: Vec<Directive>,
    pub comments: Vec<Span>,
    /// Code in another language, such as Lua.
    pub code: Vec<Span>,
    pub problems: Vec<Problem>,
}

impl Config {
    /// The names of the blocks around the directive at `index`, the nearest first.
    pub fn around<'a>(&'a self, text: &'a str, index: usize) -> impl Iterator<Item = &'a str> {
        std::iter::successors(self.directives[index].parent, |at| {
            self.directives[*at].parent
        })
        .map(move |at| self.directives[at].name.of(text))
    }

    /// The directive whose block holds `offset`.
    pub fn holder(&self, offset: usize) -> Option<usize> {
        self.directives
            .iter()
            .rposition(|d| d.block.is_some_and(|b| b.start < offset && offset < b.end))
    }
}

/// Where the word at `start` ends, and whether a quote in front of it is not closed.
fn word_end(text: &str, start: usize) -> (usize, bool) {
    let mut chars = text[start..].char_indices().peekable();
    let quote = chars
        .next_if(|(_, c)| matches!(c, '"' | '\''))
        .map(|(_, c)| c);
    while let Some((at, c)) = chars.next() {
        match (c, quote) {
            ('\\', _) => {
                chars.next();
            }
            (c, Some(quote)) if c == quote => return (start + at + 1, false),
            (_, Some(_)) => {}
            // `${name}`
            ('$', None) if chars.peek().is_some_and(|(_, c)| *c == '{') => {
                while chars.next_if(|(_, c)| *c != '}' && *c != '\n').is_some() {}
                chars.next_if(|(_, c)| *c == '}');
            }
            (c, None) if c.is_whitespace() || matches!(c, ';' | '{') => return (start + at, false),
            _ => {}
        }
    }
    (text.len(), quote.is_some())
}

/// Where the block of code that opens at `start` ends.
fn code_end(text: &str, start: usize) -> usize {
    let mut depth = 0;
    for (at, c) in text[start..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return start + at + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Ends the statement of `words` where no `;` does.
fn unended(config: &mut Config, words: &mut Vec<Span>, parent: Option<usize>) {
    let (Some(first), Some(last)) = (words.first().copied(), words.last().copied()) else {
        return;
    };
    config.problems.push(Problem {
        span: last,
        key: "nginx.no-semicolon",
        name: ";".into(),
    });
    config.directives.push(Directive {
        name: first,
        args: words.drain(..).skip(1).collect(),
        whole: Span::new(first.start, last.end),
        block: None,
        parent,
    });
}

pub fn parse(text: &str) -> Config {
    let mut config = Config::default();
    // The directives whose blocks are open.
    let mut open: Vec<usize> = Vec::new();
    let mut words: Vec<Span> = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let start = at;
        let parent = open.last().copied();
        match c {
            c if c.is_whitespace() => at += c.len_utf8(),
            '#' => {
                at += text[at..].find('\n').unwrap_or(text.len() - at);
                let end = start + text[start..at].trim_end().len();
                config.comments.push(Span::new(start, end));
            }
            ';' => {
                at += 1;
                if let Some(name) = words.first().copied() {
                    let whole = Span::new(name.start, at);
                    let args: Vec<Span> = words.drain(..).skip(1).collect();
                    let inside = parent.map(|p| config.directives[p].name.of(text));
                    let written = name.of(text);
                    let in_table = inside.is_some_and(|name| TABLES.contains(&name));
                    let block = BLOCKS.contains(&written)
                        && !in_table
                        && (written != "server" || args.is_empty() && inside != Some("upstream"));
                    if block {
                        config.problems.push(Problem {
                            span: name,
                            key: "nginx.no-block",
                            name: written.into(),
                        });
                    }
                    config.directives.push(Directive {
                        name,
                        args,
                        whole,
                        block: None,
                        parent,
                    });
                }
            }
            '{' => {
                at += 1;
                let name = words.first().copied().unwrap_or(Span::new(start, at));
                let args = words.drain(..).skip(1).collect();
                let code = name.of(text).ends_with("_by_lua_block");
                if code {
                    at = code_end(text, start);
                    config.code.push(Span::new(start, at));
                } else {
                    open.push(config.directives.len());
                }
                config.directives.push(Directive {
                    name,
                    args,
                    whole: Span::new(name.start, at),
                    block: Some(Span::new(start, if code { at } else { text.len() })),
                    parent,
                });
            }
            '}' => {
                at += 1;
                unended(&mut config, &mut words, parent);
                if let Some(closed) = open.pop() {
                    let directive = &mut config.directives[closed];
                    directive.whole.end = at;
                    if let Some(block) = &mut directive.block {
                        block.end = at;
                    }
                } else {
                    config.problems.push(Problem {
                        span: Span::new(start, at),
                        key: "nginx.unexpected",
                        name: "}".into(),
                    });
                }
            }
            _ => {
                let (end, unclosed) = word_end(text, at);
                // A word such as `a}` ends before a brace that ends the block.
                let written = &text[start..end];
                let end = if c != '"' && c != '\'' && !written.contains('{') {
                    start
                        + written
                            .find('}')
                            .filter(|p| *p > 0)
                            .unwrap_or(written.len())
                } else {
                    end
                };
                at = end;
                let word = Span::new(start, end);
                if unclosed {
                    config.problems.push(Problem {
                        span: Span::new(start, start + 1),
                        key: "nginx.open-quote",
                        name: c.to_string(),
                    });
                }
                // A known directive at the start of a line, while another has not ended.
                let lines = words
                    .last()
                    .is_some_and(|last| text[last.end..start].contains('\n'));
                let in_table =
                    parent.is_some_and(|p| TABLES.contains(&config.directives[p].name.of(text)));
                let known = |word: Span| directive(word.of(text)).is_some();
                if lines && !in_table && known(word) && known(words[0]) {
                    unended(&mut config, &mut words, parent);
                }
                words.push(word);
            }
        }
    }
    unended(&mut config, &mut words, open.last().copied());
    for left in open {
        let directive = &mut config.directives[left];
        directive.whole.end = text.len();
        let name = directive.name;
        config.problems.push(Problem {
            span: name,
            key: "nginx.open-block",
            name: "}".into(),
        });
    }
    config.problems.sort_by_key(|p| p.span);
    config
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
