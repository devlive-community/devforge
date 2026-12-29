//! Reads shell scripts (sh, bash, ksh and what zsh shares with them) in one pass: what each
//! piece is, the names of variables and functions, the blocks with where they end, and what is
//! left open. It never fails: what it cannot make sense of is plain text.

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

/// What a name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Variable,
    /// A function, or a command that may be one.
    Function,
}

/// A name in the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name {
    pub what: What,
    pub span: Span,
    /// Whether it is given its value, or its body, here.
    pub declares: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function {
    pub name: Span,
    pub whole: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub span: Span,
    pub key: &'static str,
    /// What is missing, or what is there for nothing.
    pub name: String,
}

/// A script as it was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Script {
    /// The pieces that have a color, by the name of their style.
    pub pieces: Vec<(&'static str, Span)>,
    pub comments: Vec<Span>,
    pub names: Vec<Name>,
    pub functions: Vec<Function>,
    /// What is between `if` and `fi`, `{` and `}`, and so on, and the texts of heredocs.
    pub blocks: Vec<Span>,
    pub words: Vec<Span>,
    pub problems: Vec<Problem>,
}

/// How deep commands may be inside each other.
const DEEPEST: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    File,
    Paren,
    Backtick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    If,
    /// `for` and `select`, whose body is yet to come.
    For,
    Loop,
    /// `patterns`: whether a pattern comes next, rather than commands.
    Case {
        patterns: bool,
    },
    Brace,
    Paren,
}

impl Kind {
    fn closer(self) -> &'static str {
        match self {
            Self::If => "fi",
            Self::For | Self::Loop => "done",
            Self::Case { .. } => "esac",
            Self::Brace => "}",
            Self::Paren => ")",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Open {
    kind: Kind,
    word: Span,
    /// The function whose body it is.
    function: Option<Function>,
}

/// What the words after a command's name are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Args {
    Plain,
    /// `export A B=1`
    Declared,
    /// `read a b`
    Read,
    /// `getopts spec name`, and the words of it seen
    Getopts(usize),
    /// `printf -v name`: whether `-v` came last
    Printf(bool),
    /// `for name in …`: whether the name came
    For(bool),
    /// `case word in`: whether the word came
    Case(bool),
}

#[derive(Debug)]
struct Heredoc {
    name: String,
    opening: Span,
    /// `<<-`: tabs may come before the end.
    tabs: bool,
    /// Its text is taken as it is.
    quoted: bool,
}

struct Scanner<'a> {
    text: &'a str,
    at: usize,
    end: usize,
    script: Script,
    heredocs: Vec<Heredoc>,
    backticks: usize,
    depth: usize,
}

pub fn scan(text: &str) -> Script {
    let mut scanner = Scanner {
        text,
        at: 0,
        end: text.len(),
        script: Script::default(),
        heredocs: Vec::new(),
        backticks: 0,
        depth: 0,
    };
    scanner.commands(End::File);
    let mut script = scanner.script;
    script.pieces.sort_by_key(|(_, span)| *span);
    script.names.sort_by_key(|name| name.span);
    script.names.dedup();
    script.functions.sort_by_key(|function| function.whole);
    script.blocks.sort_unstable();
    script.problems.sort_by_key(|problem| problem.span);
    script
}

fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub fn is_identifier(text: &str) -> bool {
    text.bytes().all(is_name) && text.bytes().next().is_some_and(|b| !b.is_ascii_digit())
}

fn ends_word(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t' | b'\r' | b'\n' | b';' | b'&' | b'|' | b'<' | b'>' | b'(' | b')'
    )
}

impl Scanner<'_> {
    fn byte(&self, ahead: usize) -> Option<u8> {
        let at = self.at + ahead;
        (at < self.end).then(|| self.text.as_bytes()[at])
    }

    fn rest(&self) -> &str {
        &self.text[self.at.min(self.end)..self.end]
    }

    /// Goes one character on.
    fn step(&mut self) {
        let len = self.rest().chars().next().map_or(0, char::len_utf8);
        self.at += len;
    }

    fn skip(&mut self, bytes: usize) {
        for _ in 0..bytes {
            if self.at < self.end {
                self.step();
            }
        }
    }

    fn piece(&mut self, style: &'static str, start: usize) {
        if start < self.at {
            self.script.pieces.push((style, Span::new(start, self.at)));
        }
    }

    fn problem(&mut self, span: Span, key: &'static str, name: &str) {
        self.script.problems.push(Problem {
            span,
            key,
            name: name.to_string(),
        });
    }

    fn name(&mut self, what: What, span: Span, declares: bool) {
        self.script.names.push(Name {
            what,
            span,
            declares,
        });
    }

    /// Passes over white space on the line, and line breaks taken back by a `\`.
    fn blanks(&mut self) {
        loop {
            match (self.byte(0), self.byte(1), self.byte(2)) {
                (Some(b' ' | b'\t' | b'\r'), ..) => self.at += 1,
                (Some(b'\\'), Some(b'\n'), _) => self.at += 2,
                (Some(b'\\'), Some(b'\r'), Some(b'\n')) => self.at += 3,
                _ => return,
            }
        }
    }

    fn comment(&mut self) {
        let start = self.at;
        let len = self.rest().find('\n').unwrap_or(self.end - self.at);
        self.at += len;
        let end = start + self.text[start..self.at].trim_end().len();
        self.script.pieces.push(("comment", Span::new(start, end)));
        self.script.comments.push(Span::new(start, end));
    }

    /// The end of a line: the texts of the heredocs it began follow.
    fn line_end(&mut self) {
        self.at += 1;
        for heredoc in std::mem::take(&mut self.heredocs) {
            let start = self.at;
            let mut closed = false;
            let mut body_end = self.end;
            while self.at < self.end {
                let line_start = self.at;
                let len = self.rest().find('\n').map_or(self.end - self.at, |p| p + 1);
                let line = self.text[line_start..line_start + len].trim_end_matches(['\n', '\r']);
                self.at += len;
                let line = if heredoc.tabs {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if line == heredoc.name {
                    (closed, body_end) = (true, line_start);
                    break;
                }
            }
            if !closed {
                self.problem(heredoc.opening, "shell.open-heredoc", &heredoc.name);
            }
            let after = self.at;
            self.body(Span::new(start, body_end), heredoc.quoted);
            if start < body_end {
                self.script.blocks.push(Span::new(start, body_end));
            }
            self.at = after;
        }
    }

    /// The text of a heredoc: a string, with expansions unless `quoted`.
    fn body(&mut self, body: Span, quoted: bool) {
        let end = std::mem::replace(&mut self.end, body.end);
        self.at = body.start;
        let mut start = self.at;
        while self.at < self.end {
            match self.byte(0) {
                Some(b'\\') if !quoted => self.skip(2),
                Some(b'$') if !quoted => {
                    self.piece("string", start);
                    self.expansion(true);
                    start = self.at;
                }
                _ => self.step(),
            }
        }
        self.piece("string", start);
        self.end = end;
    }

    /// `'…'`, with escapes when it is `$'…'`.
    fn single(&mut self, escapes: bool) {
        let start = self.at;
        self.at += 1;
        loop {
            match self.byte(0) {
                None => {
                    self.problem(Span::new(start, start + 1), "shell.open-quote", "'");
                    break;
                }
                Some(b'\'') => {
                    self.at += 1;
                    break;
                }
                Some(b'\\') if escapes => self.skip(2),
                _ => self.step(),
            }
        }
        self.piece("string", start);
    }

    fn double(&mut self) {
        let open = self.at;
        let mut start = self.at;
        self.at += 1;
        loop {
            match self.byte(0) {
                None => {
                    self.problem(Span::new(open, open + 1), "shell.open-quote", "\"");
                    break;
                }
                Some(b'"') => {
                    self.at += 1;
                    break;
                }
                Some(b'\\') => self.skip(2),
                Some(b'$') => {
                    self.piece("string", start);
                    let before = self.at;
                    self.expansion(true);
                    start = if self.at == before + 1 {
                        before
                    } else {
                        self.at
                    };
                }
                Some(b'`') if self.backticks == 0 => {
                    self.piece("string", start);
                    self.backtick();
                    start = self.at;
                }
                _ => self.step(),
            }
        }
        self.piece("string", start);
    }

    fn backtick(&mut self) {
        let open = self.at;
        self.at += 1;
        self.backticks += 1;
        self.commands(End::Backtick);
        self.backticks -= 1;
        if self.byte(0) == Some(b'`') {
            self.at += 1;
        } else {
            self.problem(Span::new(open, open + 1), "shell.open-quote", "`");
        }
    }

    /// Commands in parentheses, `self` right after the opening one at `open`.
    fn nested(&mut self, open: Span) {
        self.commands(End::Paren);
        if self.byte(0) == Some(b')') {
            self.at += 1;
        } else {
            self.problem(open, "shell.open-block", ")");
        }
    }

    /// Where the arithmetic whose text starts at `from` ends, before its `))`.
    fn arithmetic_end(&self, from: usize) -> Option<usize> {
        let mut depth = 0;
        for (at, byte) in self.text.as_bytes()[from..self.end].iter().enumerate() {
            match byte {
                b'(' => depth += 1,
                b')' if depth > 0 => depth -= 1,
                b')' => {
                    let next = self.text.as_bytes().get(from + at + 1);
                    return (next == Some(&b')') && from + at + 1 < self.end).then_some(from + at);
                }
                _ => {}
            }
        }
        None
    }

    /// `((…))`, `self` at the first parenthesis; `false` when it is something else.
    fn arithmetic(&mut self) -> bool {
        if !self.rest().starts_with("((") {
            return false;
        }
        let Some(end) = self.arithmetic_end(self.at + 2) else {
            return false;
        };
        self.at += 2;
        while self.at < end {
            match self.byte(0) {
                Some(b'$') => self.expansion(false),
                Some(b'"') => self.double(),
                Some(byte) if byte.is_ascii_digit() => {
                    let start = self.at;
                    // `0x1f` and `16#ff` too.
                    while self.byte(0).is_some_and(|b| is_name(b) || b == b'#') {
                        self.at += 1;
                    }
                    self.piece("number", start);
                }
                Some(byte) if is_name(byte) => {
                    let start = self.at;
                    while self.byte(0).is_some_and(is_name) {
                        self.at += 1;
                    }
                    let span = Span::new(start, self.at);
                    let after = self.rest().trim_start();
                    let gives = after.starts_with('=') && !after.starts_with("==");
                    self.piece("constant", start);
                    self.name(What::Variable, span, gives);
                }
                _ => self.step(),
            }
        }
        self.at = end.max(self.at) + 2;
        self.at = self.at.min(self.end);
        true
    }

    /// What a `$` stands for; only the `$` when nothing.
    fn expansion(&mut self, in_string: bool) {
        let start = self.at;
        match self.byte(1) {
            Some(b'(') => {
                self.at += 1;
                if self.arithmetic() {
                    return;
                }
                self.at += 1;
                self.nested(Span::new(start, start + 2));
            }
            Some(b'{') => self.parameter(),
            Some(b'\'') if !in_string => {
                self.at += 1;
                self.single(true);
            }
            Some(b'"') if !in_string => {
                self.at += 1;
                self.double();
            }
            Some(byte) if is_name(byte) => {
                self.at += 1;
                if byte.is_ascii_digit() {
                    self.at += 1;
                } else {
                    while self.byte(0).is_some_and(is_name) {
                        self.at += 1;
                    }
                    self.name(What::Variable, Span::new(start + 1, self.at), false);
                }
                self.piece("constant", start);
            }
            Some(b'@' | b'*' | b'#' | b'?' | b'-' | b'$' | b'!') => {
                self.at += 2;
                self.piece("constant", start);
            }
            _ => self.at += 1,
        }
    }

    /// `${name…}`
    fn parameter(&mut self) {
        let start = self.at;
        self.at += 2;
        if matches!(self.byte(0), Some(b'#' | b'!')) && self.byte(1).is_some_and(is_name) {
            self.at += 1;
        }
        let name = self.at;
        while self.byte(0).is_some_and(is_name) {
            self.at += 1;
        }
        let span = Span::new(name, self.at);
        if is_identifier(span.of(self.text)) {
            // `${name=default}` and `${name:=default}`
            let gives = self.rest().starts_with('=') || self.rest().starts_with(":=");
            self.name(What::Variable, span, gives);
        }
        self.piece("constant", start);
        loop {
            match self.byte(0) {
                None => {
                    self.problem(Span::new(start, start + 2), "shell.open-block", "}");
                    return;
                }
                Some(b'}') => {
                    let close = self.at;
                    self.at += 1;
                    self.piece("constant", close);
                    return;
                }
                Some(b'\\') => self.skip(2),
                Some(b'$') => self.expansion(false),
                Some(b'"') => self.double(),
                Some(b'`') if self.backticks == 0 => self.backtick(),
                _ => self.step(),
            }
        }
    }

    /// Reads a word, which may be empty.
    fn word(&mut self) -> Span {
        let start = self.at;
        while let Some(byte) = self.byte(0) {
            match byte {
                b'\\' => self.skip(2),
                b'\'' => self.single(false),
                b'"' => self.double(),
                b'$' => self.expansion(false),
                b'`' if self.backticks > 0 => break,
                b'`' => self.backtick(),
                // `@(a|b)` and its like are one pattern.
                b'(' if self.at > start
                    && matches!(
                        self.text.as_bytes()[self.at - 1],
                        b'@' | b'?' | b'*' | b'+' | b'!'
                    ) =>
                {
                    self.group();
                }
                byte if ends_word(byte) => break,
                _ => self.step(),
            }
        }
        let span = Span::new(start, self.at);
        if start < self.at {
            self.script.words.push(span);
        }
        span
    }

    /// Passes over `(…)` inside a pattern.
    fn group(&mut self) {
        let mut depth = 0;
        while let Some(byte) = self.byte(0) {
            match byte {
                b'\\' => {
                    self.skip(2);
                    continue;
                }
                b'\n' => return,
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            self.step();
            if depth == 0 {
                return;
            }
        }
    }

    /// The name given a value by `name=`, `name+=` or `name[…]=` here, and where the value is.
    fn assignment(&self) -> Option<(Span, usize)> {
        let rest = self.rest();
        let len = rest.bytes().take_while(|b| is_name(*b)).count();
        if !is_identifier(&rest[..len]) {
            return None;
        }
        let mut after = len;
        if rest[after..].starts_with('[') {
            after += rest[after..].find([']', '\n'])?;
            after += usize::from(rest[after..].starts_with(']'));
        }
        after += usize::from(rest[after..].starts_with('+'));
        rest[after..]
            .starts_with('=')
            .then(|| (Span::new(self.at, self.at + len), self.at + after + 1))
    }

    fn assign(&mut self, name: Span, value: usize) {
        self.at = name.end;
        self.piece("constant", name.start);
        self.name(What::Variable, name, true);
        self.at = value;
        if self.byte(0) == Some(b'(') {
            self.array();
        } else {
            self.word();
        }
    }

    /// `(a b c)` after a `name=`.
    fn array(&mut self) {
        let start = self.at;
        self.at += 1;
        loop {
            self.blanks();
            match self.byte(0) {
                None => {
                    self.problem(Span::new(start, start + 1), "shell.open-block", ")");
                    return;
                }
                Some(b')') => {
                    self.at += 1;
                    self.script.blocks.push(Span::new(start, self.at));
                    return;
                }
                Some(b'\n') => self.line_end(),
                Some(b'#') => self.comment(),
                _ => {
                    let before = self.at;
                    self.word();
                    if self.at == before {
                        self.step();
                    }
                }
            }
        }
    }

    /// `[[ … ]]`, `self` after the opening.
    fn test(&mut self, open: Span) {
        loop {
            self.blanks();
            match self.byte(0) {
                None => return self.problem(open, "shell.open-block", "]]"),
                Some(b'\n') => self.line_end(),
                Some(b']') if self.byte(1) == Some(b']') && self.byte(2).is_none_or(ends_word) => {
                    let start = self.at;
                    self.at += 2;
                    return self.piece("keyword", start);
                }
                Some(b'`') if self.backticks > 0 => {
                    return self.problem(open, "shell.open-block", "]]");
                }
                _ => {
                    let before = self.at;
                    self.word();
                    if self.at == before {
                        self.step();
                    }
                }
            }
        }
    }

    fn heredoc(&mut self) {
        let start = self.at;
        self.at += 2;
        let tabs = self.byte(0) == Some(b'-');
        self.at += usize::from(tabs);
        self.blanks();
        let from = self.at;
        while self.byte(0).is_some_and(|b| !ends_word(b)) {
            self.step();
        }
        let raw = &self.text[from..self.at];
        let name: String = raw
            .chars()
            .filter(|c| !matches!(c, '\'' | '"' | '\\'))
            .collect();
        if name.is_empty() {
            return;
        }
        let quoted = name.len() < raw.len();
        self.piece("string", from);
        self.heredocs.push(Heredoc {
            name,
            opening: Span::new(start, self.at),
            tabs,
            quoted,
        });
    }

    fn close(&mut self, open: &mut Vec<Open>, word: Span) {
        let closer = word.of(self.text);
        // One that was not closed is forgotten with those inside it.
        let Some(at) = open.iter().rposition(|open| open.kind.closer() == closer) else {
            self.problem(word, "shell.unexpected", closer);
            return;
        };
        for left in open.drain(at + 1..).collect::<Vec<_>>() {
            self.problem(left.word, "shell.open-block", left.kind.closer());
        }
        if let Some(block) = open.pop() {
            let whole = Span::new(block.word.start, word.end);
            self.script.blocks.push(whole);
            if let Some(function) = block.function {
                let whole = Span::new(function.whole.start, word.end);
                self.script.functions.push(Function { whole, ..function });
            }
        }
    }

    /// What is in front of a `)` of `case`, or its `esac`.
    fn pattern(&mut self, open: &mut Vec<Open>) {
        self.blanks();
        match self.byte(0) {
            None => return,
            Some(b'\n') => return self.line_end(),
            Some(b'#') => return self.comment(),
            Some(b'(') => self.at += 1,
            _ => {}
        }
        loop {
            self.blanks();
            match self.byte(0) {
                Some(b')') => {
                    self.at += 1;
                    break;
                }
                None | Some(b'\n') => break,
                Some(b'`') if self.backticks > 0 => break,
                _ => {}
            }
            let word = self.word();
            if word.of(self.text) == "esac" {
                self.piece("keyword", word.start);
                return self.close(open, word);
            }
            if word.start == word.end {
                self.step();
            }
        }
        if let Some(Open { kind, .. }) = open.last_mut() {
            *kind = Kind::Case { patterns: false };
        }
    }

    fn commands(&mut self, end: End) {
        self.depth += 1;
        if self.depth > DEEPEST {
            self.at = self.end;
            self.depth -= 1;
            return;
        }
        let mut open: Vec<Open> = Vec::new();
        // Whether a command's name comes next, and whether that is right after a block, where
        // only a word such as `fi` can come.
        let (mut first, mut after) = (true, false);
        let mut args = Args::Plain;
        // The function whose body comes next.
        let mut function: Option<Function> = None;
        loop {
            self.blanks();
            let Some(byte) = self.byte(0) else { break };
            if matches!(
                open.last(),
                Some(Open {
                    kind: Kind::Case { patterns: true },
                    ..
                })
            ) {
                if end == End::Backtick && byte == b'`' {
                    break;
                }
                self.pattern(&mut open);
                (first, after, args) = (true, false, Args::Plain);
                continue;
            }
            match byte {
                b'\n' => {
                    self.line_end();
                    if matches!(args, Args::Case(_)) {
                        continue;
                    }
                    (first, after, args) = (true, false, Args::Plain);
                }
                b'#' => self.comment(),
                b';' => {
                    let start = self.at;
                    while matches!(self.byte(0), Some(b';' | b'&')) {
                        self.at += 1;
                    }
                    if self.at > start + 1
                        && let Some(Open {
                            kind: Kind::Case { patterns },
                            ..
                        }) = open.last_mut()
                    {
                        *patterns = true;
                    }
                    (first, after, args) = (true, false, Args::Plain);
                }
                b'&' if self.byte(1) == Some(b'>') => {
                    self.skip(2);
                    self.skip(usize::from(self.byte(0) == Some(b'>')));
                    self.blanks();
                    self.word();
                }
                b'&' | b'|' => {
                    while matches!(self.byte(0), Some(b'&' | b'|')) {
                        self.at += 1;
                    }
                    (first, after, args) = (true, false, Args::Plain);
                }
                b'<' | b'>' => {
                    if self.byte(1) == Some(b'(') {
                        let start = self.at;
                        self.at += 2;
                        self.nested(Span::new(start, start + 2));
                    } else if self.rest().starts_with("<<") && self.byte(2) != Some(b'<') {
                        self.heredoc();
                    } else {
                        while matches!(self.byte(0), Some(b'<' | b'>' | b'&' | b'|')) {
                            self.at += 1;
                        }
                        self.blanks();
                        if self.byte(0) != Some(b'<') && self.byte(0) != Some(b'>') {
                            self.word();
                        }
                    }
                }
                b'(' if args == Args::For(false) || first => {
                    if self.arithmetic() {
                        (first, after) = (true, true);
                        args = Args::Plain;
                        continue;
                    }
                    let start = self.at;
                    self.at += 1;
                    open.push(Open {
                        kind: Kind::Paren,
                        word: Span::new(start, start + 1),
                        function: function.take(),
                    });
                    (first, after, args) = (true, false, Args::Plain);
                }
                b'(' => {
                    // Not a place for one.
                    self.at += 1;
                }
                b')' => {
                    let inside = open.iter().any(|open| open.kind == Kind::Paren);
                    if end == End::Paren && !inside {
                        break;
                    }
                    let start = self.at;
                    self.at += 1;
                    if inside {
                        self.close(&mut open, Span::new(start, start + 1));
                    } else if !first || open.is_empty() {
                        self.problem(Span::new(start, start + 1), "shell.unexpected", ")");
                    }
                    (first, after, args) = (true, true, Args::Plain);
                }
                b'`' if end == End::Backtick => break,
                _ => {
                    if (first && !after || args == Args::Declared)
                        && let Some((name, value)) = self.assignment()
                    {
                        self.assign(name, value);
                        continue;
                    }
                    let word = self.word();
                    if word.start == word.end {
                        self.step();
                        continue;
                    }
                    let written = &self.text[word.start..word.end];
                    if !first {
                        args = self.argument(args, word, &mut open);
                        continue;
                    }
                    let keyword = self.keyword(word, &mut open, &mut function);
                    match keyword {
                        Some((next, then)) => {
                            self.script.pieces.push(("keyword", word));
                            args = then;
                            first = next || matches!(written, "fi" | "done" | "esac" | "}" | "]]");
                            after = !next && first;
                        }
                        None if after => first = false,
                        None => {
                            (first, args) = self.command(word, &mut function);
                        }
                    }
                }
            }
        }
        for left in open {
            self.problem(left.word, "shell.open-block", left.kind.closer());
        }
        self.depth -= 1;
    }

    /// A command's name, or a function's: whether another command comes next, and what its
    /// arguments are.
    fn command(&mut self, word: Span, function: &mut Option<Function>) -> (bool, Args) {
        let written = word.of(self.text);
        self.script.pieces.push(("function", word));
        let before = self.at;
        self.blanks();
        if self.byte(0) == Some(b'(') {
            self.at += 1;
            self.blanks();
            if self.byte(0) == Some(b')') {
                self.at += 1;
                self.name(What::Function, word, true);
                *function = Some(Function {
                    name: word,
                    whole: word,
                });
                return (true, Args::Plain);
            }
        }
        self.at = before;
        self.name(What::Function, word, false);
        let args = match written {
            "eval" | "export" | "local" | "declare" | "readonly" | "typeset" => Args::Declared,
            "read" | "mapfile" | "readarray" => Args::Read,
            "getopts" => Args::Getopts(0),
            "printf" => Args::Printf(false),
            _ => Args::Plain,
        };
        (false, args)
    }

    /// `word` as one of the language's own: whether a command comes next, and what follows
    /// otherwise. None when it is none.
    fn keyword(
        &mut self,
        word: Span,
        open: &mut Vec<Open>,
        function: &mut Option<Function>,
    ) -> Option<(bool, Args)> {
        let written = word.of(self.text);
        if let Some(Open { kind, .. }) = open.last_mut()
            && *kind == Kind::For
        {
            match written {
                "do" => *kind = Kind::Loop,
                // The other way to write a body.
                "{" => {
                    *kind = Kind::Brace;
                    return Some((true, Args::Plain));
                }
                _ => {}
            }
        }
        let mut begin = |kind, function: Option<Function>| {
            open.push(Open {
                kind,
                word,
                function,
            });
        };
        Some(match written {
            "if" => {
                begin(Kind::If, None);
                (true, Args::Plain)
            }
            "while" | "until" => {
                begin(Kind::Loop, None);
                (true, Args::Plain)
            }
            "for" | "select" => {
                begin(Kind::For, None);
                (false, Args::For(false))
            }
            "case" => {
                begin(Kind::Case { patterns: false }, None);
                (false, Args::Case(false))
            }
            "{" => {
                begin(Kind::Brace, function.take());
                (true, Args::Plain)
            }
            "then" | "elif" | "else" | "do" => {
                let kind = if written == "do" {
                    Kind::Loop
                } else {
                    Kind::If
                };
                if !open.iter().any(|open| open.kind == kind) {
                    self.problem(word, "shell.unexpected", written);
                }
                (true, Args::Plain)
            }
            "fi" | "done" | "esac" | "}" => {
                self.close(open, word);
                (false, Args::Plain)
            }
            "[[" => {
                self.test(word);
                // `&&` or `;` comes next.
                (false, Args::Plain)
            }
            "!" | "time" | "coproc" => (true, Args::Plain),
            "function" => {
                self.blanks();
                let name = self.word();
                if name.start == name.end {
                    return Some((false, Args::Plain));
                }
                self.script.pieces.push(("function", name));
                self.name(What::Function, name, true);
                *function = Some(Function {
                    name,
                    whole: Span::new(word.start, name.end),
                });
                self.blanks();
                if self.byte(0) == Some(b'(') {
                    self.at += 1;
                    self.blanks();
                    self.at += usize::from(self.byte(0) == Some(b')'));
                }
                (true, Args::Plain)
            }
            // A test of Bats, whose name is a string: `@test "adds" {`.
            "@test" => {
                self.blanks();
                let name = self.word();
                if name.start == name.end {
                    return Some((false, Args::Plain));
                }
                self.script.pieces.push(("string", name));
                *function = Some(Function {
                    name,
                    whole: Span::new(word.start, name.end),
                });
                self.blanks();
                (true, Args::Plain)
            }
            _ => return None,
        })
    }

    /// A word after a command's name.
    fn argument(&mut self, args: Args, word: Span, open: &mut [Open]) -> Args {
        let written = word.of(self.text);
        let named = is_identifier(written);
        let declare = |scanner: &mut Self| {
            scanner.script.pieces.push(("constant", word));
            scanner.name(What::Variable, word, true);
        };
        match args {
            Args::For(false) => {
                if named {
                    declare(self);
                }
                return Args::For(true);
            }
            Args::For(true) if written == "in" => {
                self.script.pieces.push(("keyword", word));
                return Args::Plain;
            }
            Args::Case(false) => return Args::Case(true),
            Args::Case(true) if written == "in" => {
                self.script.pieces.push(("keyword", word));
                if let Some(Open { kind, .. }) = open.last_mut() {
                    *kind = Kind::Case { patterns: true };
                }
                return Args::Plain;
            }
            Args::Declared | Args::Read | Args::Getopts(1) | Args::Printf(true) if named => {
                declare(self);
            }
            _ if written.starts_with('-') && written.len() > 1 => {
                self.script.pieces.push(("property", word));
            }
            _ => {}
        }
        match args {
            Args::Getopts(seen) => Args::Getopts(seen + 1),
            Args::Printf(_) => Args::Printf(written == "-v"),
            // `declare -f name` shows a function.
            Args::Declared if matches!(written, "-f" | "-F") => Args::Plain,
            same => same,
        }
    }
}

#[cfg(test)]
#[path = "scan_test.rs"]
mod tests;
