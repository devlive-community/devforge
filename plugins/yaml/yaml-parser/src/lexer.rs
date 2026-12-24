//! The YAML lexer. It knows the flow collections (`[…]`, `{…}`) it is inside, where `,`
//! and brackets end a plain scalar, and the indentation of the line it is on, which says how
//! far a block scalar (`|`, `>`) runs. `-`, `?` and `:` are indicators only before white space
//! (and `:` in a flow collection before a flow indicator, or right after a quoted key); `#`
//! starts a comment at the start of a line or after white space.

use devforge_parser_kit::Lexed;
use devforge_syntax::SyntaxKind;
use devforge_yaml_syntax::kinds::{
    ALIAS, ANCHOR, BLOCK_SCALAR, COLON, COMMA, COMMENT, DASH, DIRECTIVE, DOC_END, DOC_START,
    DOUBLE_QUOTED, L_BRACK, L_CURLY, PLAIN, QUESTION, R_BRACK, R_CURLY, SINGLE_QUOTED, TAG,
    WHITESPACE,
};

/// Cuts a YAML stream into tokens, trivia included.
pub fn lex(text: &str) -> Lexed<'_> {
    let mut lexer = Lexer {
        text,
        pos: 0,
        flow: Vec::new(),
        last: WHITESPACE,
        lexed: Lexed::new(text),
    };
    while lexer.pos < text.len() {
        lexer.token();
    }
    lexer.lexed
}

struct Lexer<'a> {
    text: &'a str,
    pos: usize,
    /// The flow collections open here, innermost last: their closing brackets.
    flow: Vec<char>,
    /// The last token that is not trivia.
    last: SyntaxKind,
    lexed: Lexed<'a>,
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{feff}')
}

fn is_flow_indicator(c: char) -> bool {
    matches!(c, ',' | '[' | ']' | '{' | '}')
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.text[self.pos..]
    }

    /// The character `n` bytes ahead.
    fn char_at(&self, n: usize) -> Option<char> {
        self.rest().get(n..).and_then(|s| s.chars().next())
    }

    /// Whether the character `n` bytes ahead ends a word: white space or the end.
    fn space_at(&self, n: usize) -> bool {
        self.char_at(n).is_none_or(is_space)
    }

    fn line_start(&self) -> usize {
        self.text[..self.pos]
            .rfind(['\n', '\r'])
            .map_or(0, |at| at + 1)
    }

    fn at_column_zero(&self) -> bool {
        self.line_start() == self.pos
    }

    fn line_end(&self, from: usize) -> usize {
        self.text[from..]
            .find(['\n', '\r'])
            .map_or(self.text.len(), |at| from + at)
    }

    fn push(&mut self, kind: SyntaxKind, len: usize, error: Option<&'static str>) {
        self.lexed.push(kind, len);
        if let Some(code) = error {
            self.lexed.error(code);
        }
        if kind != WHITESPACE && kind != COMMENT {
            self.last = kind;
        }
        self.pos += len;
    }

    /// Whether a node may start here: after an indicator, a property, a flow bracket or comma,
    /// or at the start of a document. Elsewhere, as at the start of a plain scalar's next
    /// line, `|`, `>`, `[` and `{` are text.
    fn node_start(&self) -> bool {
        matches!(
            self.last,
            COLON
                | DASH
                | QUESTION
                | DOC_START
                | DOC_END
                | DIRECTIVE
                | TAG
                | ANCHOR
                | L_BRACK
                | L_CURLY
                | COMMA
                | WHITESPACE
        )
    }

    fn token(&mut self) {
        let rest = self.rest();
        let c = rest.chars().next().unwrap_or(' ');
        if is_space(c) {
            let len = rest.find(|c| !is_space(c)).unwrap_or(rest.len());
            return self.push(WHITESPACE, len, None);
        }
        let after_space = self.text[..self.pos]
            .chars()
            .next_back()
            .is_none_or(is_space);
        if c == '#' && after_space {
            let len = self.line_end(self.pos) - self.pos;
            return self.push(COMMENT, len, None);
        }
        if self.at_column_zero() && self.flow.is_empty() {
            if (rest.starts_with("---") || rest.starts_with("...")) && self.space_at(3) {
                let kind = if c == '-' { DOC_START } else { DOC_END };
                return self.push(kind, 3, None);
            }
            if c == '%' {
                let len = self.line_end(self.pos) - self.pos;
                return self.push(DIRECTIVE, len, None);
            }
        }
        let indicator_end = self.space_at(1);
        match c {
            '-' if indicator_end && self.flow.is_empty() => self.push(DASH, 1, None),
            '?' if indicator_end => self.push(QUESTION, 1, None),
            ':' if indicator_end
                || (!self.flow.is_empty() && self.char_at(1).is_some_and(is_flow_indicator))
                || (!self.flow.is_empty()
                    && matches!(self.last, SINGLE_QUOTED | DOUBLE_QUOTED)) =>
            {
                self.push(COLON, 1, None);
            }
            ',' if !self.flow.is_empty() => self.push(COMMA, 1, None),
            '[' | '{' if self.node_start() => {
                self.flow.push(if c == '[' { ']' } else { '}' });
                self.push(if c == '[' { L_BRACK } else { L_CURLY }, 1, None);
            }
            ']' | '}' => {
                // A bracket that closes nothing open leaves the collections as they are.
                if self.flow.last() == Some(&c) {
                    self.flow.pop();
                }
                self.push(if c == ']' { R_BRACK } else { R_CURLY }, 1, None);
            }
            '&' | '*' | '!' => {
                let len = rest
                    .find(|c: char| is_space(c) || is_flow_indicator(c))
                    .unwrap_or(rest.len());
                let kind = match c {
                    '&' => ANCHOR,
                    '*' => ALIAS,
                    _ => TAG,
                };
                self.push(kind, len, None);
            }
            '\'' => self.quoted(SINGLE_QUOTED),
            '"' => self.quoted(DOUBLE_QUOTED),
            '|' | '>' if self.flow.is_empty() && self.node_start() => self.block_scalar(),
            _ => self.plain(),
        }
    }

    /// A quoted scalar, which may run over lines. Without its closing quote it ends with its
    /// line.
    fn quoted(&mut self, kind: SyntaxKind) {
        let rest = self.rest();
        let mut chars = rest.char_indices().skip(1).peekable();
        while let Some((at, c)) = chars.next() {
            match (kind, c) {
                (DOUBLE_QUOTED, '\\') => {
                    chars.next();
                }
                (DOUBLE_QUOTED, '"') => return self.push(kind, at + 1, None),
                (_, '\'') if chars.peek().is_some_and(|&(_, c)| c == '\'') => {
                    chars.next();
                }
                (SINGLE_QUOTED, '\'') => return self.push(kind, at + 1, None),
                _ => {}
            }
        }
        let len = self.line_end(self.pos) - self.pos;
        self.push(kind, len, Some("yaml.unterminated-string"));
    }

    /// `|` or `>` with its indicators, and the lines after it that are empty or indented as far
    /// as the first of them, which is indented more than the key or `-` that holds the scalar
    /// (or as much as the scalar's own line when that holds nothing else). An indentation
    /// indicator says how far instead.
    fn block_scalar(&mut self) {
        let line_start = self.line_start();
        let indent = holder_column(&self.text[line_start..self.pos]);
        // On a line of its own (after anchors or tags at most), the header continues an entry
        // above, indented less: its text may stand at the header line's own indentation.
        let own_line = self.text[line_start..self.pos]
            .split_whitespace()
            .all(|word| word.starts_with(['!', '&']));
        let header_end = self.line_end(self.pos);
        let header = &self.text[self.pos..header_end];
        let explicit = header
            .chars()
            .skip(1)
            .take_while(|c| !c.is_whitespace())
            .find_map(|c| c.to_digit(10))
            .map(|d| d as usize);
        let mut end = header_end;
        let mut next = header_end;
        // How far the text is indented: as its first line is, once that is seen.
        let mut least = match explicit {
            Some(d) => indent + d,
            None if own_line => indent,
            None => indent + 1,
        };
        let mut first = explicit.is_none();
        while next < self.text.len() {
            // Past the line break.
            let start = next
                + if self.text[next..].starts_with("\r\n") {
                    2
                } else {
                    1
                };
            let line_end = self.line_end(start);
            let line = &self.text[start..line_end];
            let own = line.len() - line.trim_start_matches(' ').len();
            if line.trim().is_empty() {
                next = line_end;
                continue;
            }
            if own < least {
                break;
            }
            if std::mem::take(&mut first) {
                least = own;
            }
            end = line_end;
            next = line_end;
        }
        self.push(BLOCK_SCALAR, end - self.pos, None);
    }

    /// A plain scalar on this line: up to a comment, a `:` before white space, the end of the
    /// line or, in a flow collection, a flow indicator. Trailing spaces are not part of it.
    fn plain(&mut self) {
        let rest = self.rest();
        let mut end = 0;
        let mut previous = ' ';
        for (at, c) in rest.char_indices() {
            if matches!(c, '\n' | '\r') {
                break;
            }
            if at > 0 && c == '#' && previous.is_whitespace() {
                break;
            }
            if c == ':' && at > 0 {
                let next = rest[at + 1..].chars().next();
                if next.is_none_or(is_space)
                    || (!self.flow.is_empty() && next.is_some_and(is_flow_indicator))
                {
                    break;
                }
            }
            if !self.flow.is_empty() && is_flow_indicator(c) {
                break;
            }
            if !c.is_whitespace() {
                end = at + c.len_utf8();
            }
            previous = c;
        }
        let len = end.max(rest.chars().next().map_or(1, char::len_utf8));
        self.push(PLAIN, len, None);
    }
}

/// The column of the key or `-` that holds what comes after `line`, the start of a line: in
/// `- - key: ` that of the key, in `- - ` that of the second `-`.
fn holder_column(line: &str) -> usize {
    let mut at = line.len() - line.trim_start_matches(' ').len();
    loop {
        let after = line[at..].strip_prefix('-').unwrap_or_default();
        let rest = after.trim_start_matches([' ', '\t']);
        // Anchors and tags stand between a `-` and what it holds.
        let holds = rest
            .split_whitespace()
            .any(|word| !word.starts_with(['!', '&']));
        if after.len() == rest.len() || !holds {
            return at;
        }
        at = line.len() - rest.len();
    }
}

#[cfg(test)]
#[path = "lexer_test.rs"]
mod tests;
