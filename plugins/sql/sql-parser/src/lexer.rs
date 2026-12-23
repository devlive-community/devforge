//! The lexer of SQL scripts. Besides cutting the text into tokens it tells the semicolons that
//! end a statement (`TERMINATOR`) from those of a routine's body (`SEMICOLON`), and knows what
//! is no SQL at all: the lines clients read themselves (`DELIMITER //`, `\connect`, `GO`) and
//! the rows after `COPY … FROM stdin`.

use devforge_parser_kit::Lexed;
use devforge_sql_syntax::SyntaxKind;
use devforge_sql_syntax::kinds::{
    COMMA, COMMAND, COMMENT, DATA, DOLLAR_QUOTE, DOT, L_PAREN, NUMBER, OPERATOR, QUOTED_NAME,
    R_PAREN, SEMICOLON, STRING, TERMINATOR, VARIABLE, WHITESPACE, WORD,
};

use crate::Dialect;

/// Cuts a script into tokens, trivia included.
pub fn lex(text: &str, dialect: Dialect) -> Lexed<'_> {
    let mut lexer = Lexer {
        text,
        dialect,
        pos: 0,
        end: text.len(),
        lexed: Lexed::new(text),
        delimiter: ";".into(),
        statement: Statement::default(),
        in_body: false,
        last: None,
    };
    while lexer.pos < text.len() {
        lexer.token();
    }
    lexer.lexed
}

struct Lexer<'a> {
    text: &'a str,
    dialect: Dialect,
    pos: usize,
    /// Where the text being read ends: that of the script, or of a `$$` body.
    end: usize,
    lexed: Lexed<'a>,
    /// What ends a statement: `;` until `DELIMITER` says otherwise.
    delimiter: String,
    statement: Statement,
    /// Between the `$$` of a routine's body.
    in_body: bool,
    /// The last token that is not trivia, and where it ends.
    last: Option<(SyntaxKind, usize)>,
}

/// What the words of a statement say so far: whether its semicolons are a routine's.
#[derive(Debug, Default)]
struct Statement {
    /// Its first words, in upper case.
    words: Vec<String>,
    /// It holds a token.
    started: bool,
    /// It makes a trigger or routine, whose body is `BEGIN … END`.
    routine: bool,
    /// It is an Oracle block, which only a line of `/` ends.
    block: bool,
    depth: usize,
    /// The last word was `END`.
    ended: bool,
    /// The last word, in upper case.
    last: String,
}

/// How many of a statement's words are kept.
const KEPT: usize = 24;

impl Statement {
    /// Reads the next word; `slashed` when a line of `/` ends an Oracle block after it.
    fn word(&mut self, word: &str, slashed: bool) {
        self.started = true;
        let word = word.to_ascii_uppercase();
        let create = self.words.first().is_some_and(|w| w == "CREATE");
        let first = self.words.is_empty();
        let ended = std::mem::take(&mut self.ended);
        match word.as_str() {
            "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT" | "PACKAGE"
                if create && !self.routine && !self.names_other() =>
            {
                self.routine = true;
                self.block = slashed;
            }
            "BODY" if create && slashed => self.block = true,
            "DECLARE" | "BEGIN" if first && slashed => self.block = true,
            // `END IF` and its like end what did not open a level here.
            "IF" | "LOOP" | "WHILE" | "REPEAT" if ended => self.depth += 1,
            "CASE" if ended => {}
            "BEGIN" | "CASE" if self.routine => self.depth += 1,
            "END" if self.routine => {
                self.depth = self.depth.saturating_sub(1);
                self.ended = true;
            }
            _ => {}
        }
        if self.words.len() < KEPT {
            self.words.push(word.clone());
        }
        self.last = word;
    }

    /// Whether what it creates is no routine, by its words so far.
    fn names_other(&self) -> bool {
        self.words.len() > 12
            || self.words.iter().any(|w| {
                matches!(
                    w.as_str(),
                    "TABLE" | "VIEW" | "INDEX" | "SEQUENCE" | "TYPE" | "SCHEMA" | "DATABASE"
                ) && !self.words.iter().any(|w| w == "BODY")
            })
    }

    /// Whether it is `COPY … FROM stdin`, whose rows follow it.
    fn copies(&self) -> bool {
        self.words.first().is_some_and(|w| w == "COPY")
            && self
                .words
                .windows(2)
                .any(|pair| pair[0] == "FROM" && pair[1] == "STDIN")
    }
}

fn starts_name(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..self.end]
    }

    fn push(&mut self, kind: SyntaxKind, len: usize) {
        if len == 0 {
            return;
        }
        self.lexed.push(kind, len);
        self.pos += len;
        if kind != WHITESPACE && kind != COMMENT {
            self.last = Some((kind, self.pos));
            if !matches!(kind, TERMINATOR | COMMAND | DATA) {
                self.statement.started = true;
            }
        }
    }

    /// The rest of the line, without its line break.
    fn line(&self) -> &'a str {
        let rest = self.rest();
        &rest[..rest.find(['\r', '\n']).unwrap_or(rest.len())]
    }

    /// Whether only white space comes before this place on its line.
    fn first_on_line(&self) -> bool {
        self.text[..self.pos]
            .chars()
            .rev()
            .find(|c| *c == '\n' || !c.is_whitespace())
            .is_none_or(|c| c == '\n')
    }

    /// Whether the last token ends right here.
    fn joined(&self, kinds: &[SyntaxKind]) -> bool {
        self.last
            .is_some_and(|(kind, end)| end == self.pos && kinds.contains(&kind))
    }

    fn end_statement(&mut self, len: usize) {
        let copies = self.statement.copies();
        self.push(TERMINATOR, len);
        self.statement = Statement::default();
        if copies {
            // The line break is white space; the rows go on to a line of `\.`.
            let rest = self.rest();
            let blank = rest
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(rest.len());
            self.push(WHITESPACE, blank);
            let rest = self.rest();
            let end = if rest.starts_with("\\.") {
                2
            } else {
                rest.find("\n\\.").map_or(rest.len(), |at| at + 3)
            };
            self.push(DATA, end);
        }
    }

    fn token(&mut self) {
        let rest = self.rest();
        let Some(first) = rest.chars().next() else {
            return;
        };
        if first.is_whitespace() || first == '\u{feff}' {
            let len = rest
                .find(|c: char| !c.is_whitespace() && c != '\u{feff}')
                .unwrap_or(rest.len());
            return self.push(WHITESPACE, len);
        }
        if !self.in_body && self.client_line(first) {
            return;
        }
        if !self.in_body && self.delimiter != ";" && rest.starts_with(self.delimiter.as_str()) {
            return self.end_statement(self.delimiter.len());
        }
        let next = rest[first.len_utf8()..].chars().next();
        match first {
            '-' if next == Some('-') && self.dashes_comment(rest) => {
                self.push(COMMENT, self.line().len());
            }
            '#' if self.hash_comment() => self.push(COMMENT, self.line().len()),
            '/' if next == Some('*') => self.block_comment(),
            '\'' => self.quoted(STRING, '\'', self.dialect == Dialect::MySql),
            '"' if self.dialect == Dialect::MySql => self.quoted(STRING, '"', true),
            '"' => self.quoted(QUOTED_NAME, '"', false),
            '`' => self.quoted(QUOTED_NAME, '`', false),
            '[' => self.bracket(),
            '$' => self.dollar(next),
            '(' => self.push(L_PAREN, 1),
            ')' => self.push(R_PAREN, 1),
            ',' => self.push(COMMA, 1),
            ';' => {
                let inner = self.in_body
                    || self.delimiter != ";"
                    || self.statement.depth > 0
                    || self.statement.block;
                if inner {
                    self.push(SEMICOLON, 1);
                } else {
                    self.end_statement(1);
                }
            }
            '.' if next.is_some_and(|c| c.is_ascii_digit())
                && !self.joined(&[WORD, QUOTED_NAME, VARIABLE]) =>
            {
                self.number();
            }
            '.' => self.push(DOT, 1),
            ':' if next == Some(':') || next == Some('=') => self.push(OPERATOR, 2),
            ':' if next.is_some_and(starts_name) && !self.joined(&[WORD, NUMBER, STRING]) => {
                self.push(VARIABLE, 1 + name_len(&rest[1..], false));
            }
            '@' if next == Some('@') || next.is_some_and(starts_name) => {
                let at = if next == Some('@') { 2 } else { 1 };
                self.push(VARIABLE, at + name_len(&rest[at..], false));
            }
            '#' if next == Some('{') => self.placeholder(),
            '#' if next.is_some_and(|c| starts_name(c) || c == '#')
                && self.dialect != Dialect::PostgreSql =>
            {
                // A temporary table of SQL Server.
                let at = if next == Some('#') { 2 } else { 1 };
                self.push(WORD, at + name_len(&rest[at..], true));
            }
            '?' => {
                let kind = match next {
                    Some('|' | '&' | '?') => OPERATOR,
                    _ => VARIABLE,
                };
                self.push(kind, 1);
            }
            c if c.is_ascii_digit() => self.number(),
            c if starts_name(c) => self.word(),
            c => self.push(OPERATOR, c.len_utf8()),
        }
    }

    /// A line the database's client reads itself.
    fn client_line(&mut self, first: char) -> bool {
        if !matches!(first, 'd' | 'D' | 'g' | 'G' | '\\' | '/' | '.') || !self.first_on_line() {
            return false;
        }
        let line = self.line();
        let trimmed = line.trim_end();
        let word = line.split_whitespace().next().unwrap_or_default();
        if word.eq_ignore_ascii_case("delimiter") {
            let delimiter = trimmed[word.len()..].trim();
            if !delimiter.is_empty() {
                self.delimiter = delimiter.to_string();
            }
            self.push(COMMAND, trimmed.len());
            self.statement = Statement::default();
            return true;
        }
        // `GO` ends what comes before it, and `/` runs an Oracle block.
        let go = word.eq_ignore_ascii_case("go")
            && trimmed[2..]
                .trim()
                .trim_end_matches(';')
                .parse::<u32>()
                .is_ok()
            || trimmed.eq_ignore_ascii_case("go");
        if go || trimmed == "/" {
            self.push(TERMINATOR, trimmed.len());
            self.statement = Statement::default();
            return true;
        }
        let sqlite = first == '.'
            && !self.statement.started
            && line[1..].starts_with(|c: char| c.is_ascii_alphabetic());
        let psql = first == '\\' && line[1..].starts_with(|c: char| c.is_ascii_graphic());
        if sqlite || psql {
            self.push(COMMAND, trimmed.len());
            return true;
        }
        false
    }

    /// MySQL takes `--` for a comment only before white space: `5--3` is 8 there. `-->` marks
    /// where a migration tool cuts its scripts.
    fn dashes_comment(&self, rest: &str) -> bool {
        self.dialect != Dialect::MySql
            || rest[2..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || c.is_control())
            || rest.starts_with("-->")
            || self.first_on_line()
    }

    fn hash_comment(&self) -> bool {
        match self.dialect {
            Dialect::MySql => !self.rest().starts_with("#{"),
            Dialect::Generic => self.first_on_line() && !self.rest().starts_with("#{"),
            _ => false,
        }
    }

    fn block_comment(&mut self) {
        let rest = self.rest();
        let nests = matches!(self.dialect, Dialect::PostgreSql | Dialect::SqlServer);
        let mut depth = 1;
        let mut at = 2;
        while depth > 0 {
            let close = rest[at..].find("*/");
            let open = rest[at..].find("/*").filter(|_| nests);
            match (close, open) {
                (Some(close), Some(open)) if open < close => {
                    depth += 1;
                    at += open + 2;
                }
                (Some(close), _) => {
                    depth -= 1;
                    at += close + 2;
                }
                (None, _) => {
                    self.push(COMMENT, rest.len());
                    self.lexed.error("sql.unterminated-comment");
                    return;
                }
            }
        }
        self.push(COMMENT, at);
    }

    /// A string or quoted name in `quote`s, a doubled one standing for itself.
    fn quoted(&mut self, kind: SyntaxKind, quote: char, escapes: bool) {
        self.quoted_after(kind, 0, quote, escapes);
    }

    /// The same after a prefix of `prefix` bytes, as in `N'…'`.
    fn quoted_after(&mut self, kind: SyntaxKind, prefix: usize, quote: char, escapes: bool) {
        let rest = self.rest();
        let mut chars = rest[prefix + 1..].char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            if escapes && c == '\\' {
                chars.next();
            } else if c == quote {
                if chars.peek().is_some_and(|(_, next)| *next == quote) {
                    chars.next();
                } else {
                    return self.push(kind, prefix + 1 + at + quote.len_utf8());
                }
            }
        }
        // Never closed: up to the end of its line, so that what follows can still be read.
        let line = self.line().trim_end().len();
        self.push(kind, line.max(prefix + 1));
        self.lexed.error(if kind == STRING {
            "sql.unterminated-string"
        } else {
            "sql.unterminated-name"
        });
    }

    /// `[name]` in SQL Server and SQLite; an array's brackets elsewhere.
    fn bracket(&mut self) {
        let line = self.line();
        let names = match self.dialect {
            Dialect::SqlServer | Dialect::Sqlite => true,
            Dialect::Generic => !self.joined(&[WORD, QUOTED_NAME, R_PAREN, OPERATOR]),
            _ => false,
        };
        match line.find(']').filter(|at| names && *at > 1) {
            Some(end) => self.push(QUOTED_NAME, end + 1),
            None => self.push(OPERATOR, 1),
        }
    }

    /// `$1`, `${placeholder}`, or `$tag$ … $tag$`.
    fn dollar(&mut self, next: Option<char>) {
        let rest = self.rest();
        if next == Some('{') {
            return self.placeholder();
        }
        if next.is_some_and(|c| c.is_ascii_digit()) {
            let len = rest[1..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - 1);
            return self.push(VARIABLE, 1 + len);
        }
        let quotes = matches!(self.dialect, Dialect::PostgreSql | Dialect::Generic);
        let tag = rest[1..]
            .find('$')
            .map(|end| &rest[..end + 2])
            .filter(|tag| {
                quotes
                    && tag[1..tag.len() - 1]
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_')
            });
        let Some(tag) = tag else {
            return self.push(OPERATOR, 1);
        };
        let Some(close) = rest[tag.len()..].find(tag) else {
            self.push(DOLLAR_QUOTE, tag.len());
            self.lexed.error("sql.unterminated-string");
            return;
        };
        // What a routine or `DO` holds is code; anything else is a string.
        let body = !self.in_body
            && (matches!(self.statement.last.as_str(), "AS" | "DO")
                || self.statement.words.first().is_some_and(|w| w == "DO"));
        if !body {
            return self.push(STRING, tag.len() * 2 + close);
        }
        self.push(DOLLAR_QUOTE, tag.len());
        let outer = std::mem::replace(&mut self.end, self.pos + close);
        self.in_body = true;
        while self.pos < self.end {
            self.token();
        }
        self.in_body = false;
        self.end = outer;
        self.push(DOLLAR_QUOTE, tag.len());
    }

    /// `${name}` or `#{name}`, which a tool fills in before the database reads it.
    fn placeholder(&mut self) {
        match self.line().find('}') {
            Some(end) => self.push(VARIABLE, end + 1),
            None => self.push(OPERATOR, 1),
        }
    }

    fn number(&mut self) {
        let rest = self.rest();
        let bytes = rest.as_bytes();
        let digits = |from: usize| {
            bytes[from..]
                .iter()
                .position(|b| !b.is_ascii_digit())
                .map_or(bytes.len(), |at| from + at)
        };
        if rest.starts_with("0x") || rest.starts_with("0X") {
            let len = rest[2..]
                .find(|c: char| !c.is_ascii_hexdigit())
                .map_or(rest.len(), |at| at + 2);
            return self.push(NUMBER, len);
        }
        let mut at = digits(0);
        // `1..10` counts from 1 to 10.
        if bytes.get(at) == Some(&b'.') && bytes.get(at + 1) != Some(&b'.') {
            at = digits(at + 1);
        }
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
            if bytes.get(at + 1 + sign).is_some_and(u8::is_ascii_digit) {
                at = digits(at + 1 + sign);
            }
        }
        let name = name_len(&rest[at..], false);
        if name > 0 && !rest[..at].contains('.') {
            // A name that starts with digits, as MySQL allows.
            self.push(WORD, at + name);
            return;
        }
        self.push(NUMBER, at);
    }

    fn word(&mut self) {
        let rest = self.rest();
        let hash = matches!(self.dialect, Dialect::Oracle | Dialect::SqlServer);
        let len = name_len(rest, hash);
        let word = &rest[..len];
        if rest[len..].starts_with('\'') {
            // `N'…'`, `E'…'` with escapes, `q'[…]'`.
            let escapes = self.dialect == Dialect::MySql || word.eq_ignore_ascii_case("e");
            if self.dialect == Dialect::Oracle
                && (word.eq_ignore_ascii_case("q") || word.eq_ignore_ascii_case("nq"))
                && let Some(open) = rest[len + 1..].chars().next()
            {
                let close = match open {
                    '[' => ']',
                    '{' => '}',
                    '(' => ')',
                    '<' => '>',
                    other => other,
                };
                if let Some(end) = rest[len + 1..].find(&format!("{close}'")) {
                    return self.push(STRING, len + 1 + end + close.len_utf8() + 1);
                }
            }
            if ["n", "e", "b", "x"]
                .iter()
                .any(|prefix| word.eq_ignore_ascii_case(prefix))
            {
                return self.quoted_after(STRING, len, '\'', escapes);
            }
        }
        // What follows a dot is a name, whatever it says.
        if !self.in_body && !self.joined(&[DOT]) {
            let slashed = self.dialect == Dialect::Oracle && rest.contains("\n/");
            self.statement.word(word, slashed);
        }
        self.push(WORD, len);
    }
}

/// How long the name `text` starts with is.
fn name_len(text: &str, hash: bool) -> usize {
    text.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$' || c == '#' && hash))
        .unwrap_or(text.len())
}

#[cfg(test)]
#[path = "lexer_test.rs"]
mod tests;
