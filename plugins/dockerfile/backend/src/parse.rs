//! A Dockerfile as its instructions, build stages and comments. All offsets are bytes.

use serde::Serialize;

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
    pub fn of(self, text: &str) -> &str {
        &text[self.start..self.end]
    }

    /// Whether the cursor at `offset` is in or right beside it.
    pub fn touches(self, offset: usize) -> bool {
        self.start <= offset && offset <= self.end
    }
}

/// A text given in the lines after an instruction (`<<EOF`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heredoc {
    /// The word that starts it.
    pub opening: Span,
    /// The line that ends it.
    pub name: String,
    pub body: Span,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub span: Span,
    pub keyword: Span,
    /// In capitals.
    pub name: String,
    /// What follows the keyword, split at white space outside quotes.
    pub words: Vec<Span>,
    pub heredocs: Vec<Heredoc>,
    /// The stage it is in; none before the first `FROM`.
    pub stage: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    pub span: Span,
    /// The name `AS` gives it.
    pub name: Option<Span>,
    /// Its `FROM` among the instructions.
    pub from: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dockerfile {
    pub instructions: Vec<Instruction>,
    pub stages: Vec<Stage>,
    pub comments: Vec<Span>,
}

impl Instruction {
    /// The instruction that does the work: for `ONBUILD` the one after it. Its name in
    /// capitals, its keyword and its words.
    pub fn work(&self, text: &str) -> (String, Span, &[Span]) {
        match (self.name.as_str(), self.words.split_first()) {
            ("ONBUILD", Some((first, rest))) => (first.of(text).to_uppercase(), *first, rest),
            _ => (self.name.clone(), self.keyword, &self.words),
        }
    }
}

/// The lines of `text` without their ends.
fn lines(text: &str) -> Vec<Span> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let end = start + line.trim_end_matches(['\n', '\r']).len();
            let span = Span { start, end };
            start += line.len();
            span
        })
        .collect()
}

/// `line` without the white space around it.
fn trimmed(text: &str, line: Span) -> Span {
    let start = line.end - line.of(text).trim_start().len();
    let end = start + text[start..line.end].trim_end().len();
    Span { start, end }
}

/// The character that continues a line: a backslash, unless the directive `escape` at the top
/// says otherwise.
fn escape(text: &str) -> char {
    for line in text.lines() {
        let Some((name, value)) = line
            .trim()
            .strip_prefix('#')
            .and_then(|directive| directive.split_once('='))
        else {
            break;
        };
        if name.trim().eq_ignore_ascii_case("escape") && value.trim() == "`" {
            return '`';
        }
    }
    '\\'
}

/// The words of `line`, split at white space outside quotes.
fn words(text: &str, line: Span, escape: char, words: &mut Vec<Span>) {
    let mut start = None;
    let mut quote = None;
    let mut chars = line.of(text).char_indices();
    while let Some((at, c)) = chars.next() {
        let at = line.start + at;
        if quote.is_none() && c.is_whitespace() {
            if let Some(start) = start.take() {
                words.push(Span { start, end: at });
            }
            continue;
        }
        start.get_or_insert(at);
        if c == escape && quote != Some('\'') {
            chars.next();
        } else if quote == Some(c) {
            quote = None;
        } else if quote.is_none() && matches!(c, '"' | '\'') {
            quote = Some(c);
        }
    }
    if let Some(start) = start {
        words.push(Span {
            start,
            end: line.end,
        });
    }
}

/// The line that ends the text `word` starts, if it starts one (`<<EOF`, `<<-"EOF"`).
fn heredoc(word: &str) -> Option<String> {
    let word = word.trim_start_matches(|c: char| c.is_ascii_digit());
    let name = word.strip_prefix("<<")?;
    let name = name.strip_prefix('-').unwrap_or(name);
    let name = ['"', '\'']
        .iter()
        .find_map(|q| name.strip_prefix(*q)?.strip_suffix(*q))
        .unwrap_or(name);
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    (starts && name.chars().all(plain)).then(|| name.to_string())
}

pub fn parse(text: &str) -> Dockerfile {
    let escape = escape(text);
    let lines = lines(text);
    let mut file = Dockerfile::default();
    let mut at = 0;
    while at < lines.len() {
        let first = trimmed(text, lines[at]);
        at += 1;
        if first.start == first.end {
            continue;
        }
        if first.of(text).starts_with('#') {
            file.comments.push(first);
            continue;
        }
        let mut found = Vec::new();
        let mut line = first;
        let mut end = first.end;
        loop {
            // A comment or an empty line among continued ones does not end them.
            let skipped = line.start == line.end || line.of(text).starts_with('#');
            let mut goes_on = skipped;
            if !skipped {
                end = line.end;
                let mut code = line;
                if line.of(text).ends_with(escape) {
                    goes_on = true;
                    code.end -= escape.len_utf8();
                }
                words(text, code, escape, &mut found);
            } else if line.start < line.end {
                file.comments.push(line);
            }
            if !goes_on || at >= lines.len() {
                break;
            }
            line = trimmed(text, lines[at]);
            at += 1;
        }
        if found.is_empty() {
            continue;
        }
        let keyword = found.remove(0);
        let mut instruction = Instruction {
            span: Span {
                start: keyword.start,
                end,
            },
            keyword,
            name: keyword.of(text).to_uppercase(),
            words: found,
            heredocs: Vec::new(),
            stage: None,
        };
        let (name, _, given) = instruction.work(text);
        if matches!(name.as_str(), "RUN" | "COPY" | "ADD") {
            let mut heredocs = Vec::new();
            for &opening in given {
                let Some(name) = heredoc(opening.of(text)) else {
                    continue;
                };
                let start = lines.get(at).map_or(text.len(), |line| line.start);
                let ends = lines[at.min(lines.len())..]
                    .iter()
                    .position(|line| line.of(text).trim_start_matches('\t') == name);
                let last = ends.map_or(lines.len(), |n| at + n);
                let body = Span {
                    start,
                    end: lines.get(last).map_or(text.len(), |line| line.start),
                };
                at = (last + 1).min(lines.len());
                end = lines.get(last).map_or(text.len(), |line| line.end);
                heredocs.push(Heredoc {
                    opening,
                    name,
                    body,
                    closed: ends.is_some(),
                });
            }
            instruction.heredocs = heredocs;
            instruction.span.end = end;
        }
        if instruction.name == "FROM" {
            let named = instruction
                .words
                .windows(2)
                .find(|pair| pair[0].of(text).eq_ignore_ascii_case("as"));
            file.stages.push(Stage {
                span: instruction.span,
                name: named.map(|pair| pair[1]),
                from: file.instructions.len(),
            });
        }
        if let Some(stage) = file.stages.last_mut() {
            stage.span.end = instruction.span.end;
        }
        instruction.stage = file.stages.len().checked_sub(1);
        file.instructions.push(instruction);
    }
    file
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
