//! Laying out a YAML file. Indentation is structure in YAML, so lines stay the lines they
//! are: what changes is how far each is indented and the space between its parts.
//!
//! - What a key holds on the lines below it is indented one level; a list may also stand at
//!   the key's own column, if it did. After a `-` comes one space.
//! - One space after `:` and `,`; none before them. Brackets keep or do without the space
//!   inside them, as written (`{{ … }}` of a template stays whole).
//! - The lines of a block scalar (`|`, `>`) move together, those of a quoted or plain scalar
//!   over several lines are indented alike, which YAML reads as the same text.
//! - Comments at the end of a line keep their distance (they are often aligned); those on
//!   lines of their own go along with what they stood level with.
//! - Up to two empty lines in a row are kept, and all of those that are part of a text.
//!
//! The result is read again and must hold the same tree, texts and comments, or the file is
//! left as it was.

use std::collections::HashMap;

use devforge_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, WalkEvent};
use devforge_yaml_syntax::kinds::{
    ALIAS, ANCHOR, BLOCK_MAPPING, BLOCK_SCALAR, BLOCK_SEQUENCE, COLON, COMMA, COMMENT, DASH,
    DIRECTIVE, DOC_END, DOC_START, FLOW_MAPPING, FLOW_SEQUENCE, L_BRACK, L_CURLY, MAPPING_ENTRY,
    QUESTION, R_BRACK, R_CURLY, SCALAR, SEQUENCE_ITEM, TAG, WHITESPACE,
};

/// The most line breaks in a row: two empty lines.
const MAX_BREAKS: usize = 3;
/// The columns a `-` and the space after it take.
const DASH_WIDTH: usize = 2;

/// Why a text was not formatted: a message of the YAML plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Declined {
    /// The text has syntax errors.
    SyntaxErrors,
    /// The text would have read differently.
    Unsafe,
}

impl Declined {
    pub fn key(self) -> &'static str {
        match self {
            Declined::SyntaxErrors => "yaml.format.syntax-errors",
            Declined::Unsafe => "yaml.format.unsafe",
        }
    }
}

/// `text` laid out with `indent` spaces a level (at least two).
pub fn format(text: &str, indent: usize) -> Result<String, Declined> {
    let parse = devforge_yaml_parser::parse(text);
    if !parse.errors.is_empty() {
        return Err(Declined::SyntaxErrors);
    }
    // A carriage return alone also breaks lines in YAML; no file is written so today.
    if text.replace("\r\n", "").contains('\r') {
        return Err(Declined::Unsafe);
    }
    let root = parse.syntax();
    let source = Source::read(text, &root)?;
    if source.pieces.is_empty() {
        return Ok(text.to_string());
    }
    let mut printer = Printer {
        indent: indent.max(DASH_WIDTH),
        end: if text.contains("\r\n") { "\r\n" } else { "\n" },
        out: String::with_capacity(text.len()),
        columns: HashMap::new(),
        brackets: HashMap::new(),
    };
    if text.starts_with('\u{feff}') {
        printer.out.push('\u{feff}');
    }
    printer.stream(&source);
    let formatted = printer.out;
    let after = devforge_yaml_parser::parse(&formatted);
    let same = after.errors.is_empty()
        && shape(&root) == shape(&after.syntax())
        && Source::read(&formatted, &after.syntax())
            .is_ok_and(|after| after.says() == source.says());
    if same {
        Ok(formatted)
    } else {
        Err(Declined::Unsafe)
    }
}

/// A token but white space, with what stands before it.
struct Piece<'a> {
    token: SyntaxToken,
    kind: SyntaxKind,
    text: &'a str,
    /// Its column in the source.
    column: usize,
    breaks: usize,
    space: &'a str,
    /// Whether the token before is part of the same scalar.
    goes_on: bool,
    /// The lines of a block scalar after its header, without their indentation.
    lines: Vec<&'a str>,
}

impl Piece<'_> {
    /// Whether every empty line after the piece is part of its text (`|+`).
    fn keeps_breaks(&self) -> bool {
        self.kind == BLOCK_SCALAR && indicators(self.text).contains('+')
    }
}

struct Source<'a> {
    pieces: Vec<Piece<'a>>,
    /// The line breaks after the last piece.
    breaks: usize,
}

/// The indicators of a block scalar's header.
fn indicators(text: &str) -> &str {
    text.split(char::is_whitespace).next().unwrap_or_default()
}

fn column_at(text: &str, offset: usize) -> usize {
    let line = text[..offset].rfind('\n').map_or(0, |at| at + 1);
    text[line..offset]
        .trim_start_matches('\u{feff}')
        .chars()
        .count()
}

fn is_blank(line: &str) -> bool {
    line.chars().all(|c| c == ' ')
}

impl<'a> Source<'a> {
    fn read(text: &'a str, root: &SyntaxNode) -> Result<Self, Declined> {
        let mut pieces: Vec<Piece<'a>> = Vec::new();
        // Where the text not yet taken into a piece starts.
        let mut from = 0;
        for element in root.descendants_with_tokens() {
            let NodeOrToken::Token(token) = element else {
                continue;
            };
            if token.kind() == WHITESPACE {
                continue;
            }
            let start = usize::from(token.text_range().start());
            let mut end = usize::from(token.text_range().end());
            let space = &text[from..start];
            let scalar = Some(token.parent()).filter(|p| p.kind() == SCALAR);
            let goes_on = scalar.is_some()
                && pieces
                    .last()
                    .is_some_and(|p| p.kind != COMMENT && Some(p.token.parent()) == scalar);
            let mut lines = Vec::new();
            if token.kind() == BLOCK_SCALAR {
                (lines, end) = block_lines(text, &token)?;
            }
            pieces.push(Piece {
                kind: token.kind(),
                text: &text[start..end],
                column: column_at(text, start),
                breaks: space.matches('\n').count(),
                space,
                goes_on,
                lines,
                token,
            });
            from = end;
        }
        Ok(Self {
            pieces,
            breaks: text[from..].matches('\n').count(),
        })
    }

    /// What the pieces say, however they are laid out: the code, then the comments.
    fn says(&self) -> (Vec<String>, Vec<&str>) {
        let mut code = Vec::new();
        let mut comments = Vec::new();
        let mut kept: Option<usize> = None;
        for piece in &self.pieces {
            if let Some(at) = kept.take() {
                code.insert(at, format!("breaks {}", piece.breaks));
            }
            if piece.kind == COMMENT {
                comments.push(piece.text.trim_end());
                continue;
            }
            // Line breaks inside a scalar, and spaces on its lines, are part of its text.
            let mut said = match (piece.goes_on, piece.breaks) {
                (false, _) => String::new(),
                (true, 0) => piece.space.to_string(),
                (true, breaks) => format!("{breaks} "),
            };
            if piece.kind == BLOCK_SCALAR {
                said.push_str(header(piece.text));
                for line in &piece.lines {
                    said.push('\n');
                    said.push_str(line);
                }
            } else {
                let mut lines = piece.text.lines();
                said.push_str(lines.next().unwrap_or_default());
                for line in lines {
                    said.push('\n');
                    said.push_str(line.trim_start_matches([' ', '\t']));
                }
            }
            code.push(said);
            if piece.keeps_breaks() {
                kept = Some(code.len());
            }
        }
        if kept.is_some()
            || self
                .pieces
                .last()
                .is_some_and(|p| p.kind == BLOCK_SCALAR && self.breaks == 0)
        {
            code.push(format!("breaks {}", self.breaks));
        }
        (code, comments)
    }
}

fn header(text: &str) -> &str {
    text.lines().next().unwrap_or_default().trim_end()
}

/// The lines of a block scalar without their indentation, and where its text ends: lines of
/// spaces after it that are longer than its indentation belong to it.
fn block_lines<'a>(text: &'a str, token: &SyntaxToken) -> Result<(Vec<&'a str>, usize), Declined> {
    let start = usize::from(token.text_range().start());
    let end = usize::from(token.text_range().end());
    let explicit = indicators(token.text())
        .chars()
        .find_map(|c| c.to_digit(10))
        .map(|d| d as usize);
    let indent = match explicit {
        Some(digit) => {
            let holder = holder(token).map_or(0, |n| column_at(text, first_entry(&n)));
            holder + digit
        }
        None => text[start..end]
            .lines()
            .skip(1)
            .find(|line| !is_blank(line))
            .map_or(0, |line| line.len() - line.trim_start_matches(' ').len()),
    };
    let mut lines: Vec<&str> = text[start..end].lines().skip(1).collect();
    let mut stop = end;
    if !lines.is_empty() {
        let space = text[end..]
            .find(|c| !matches!(c, ' ' | '\n' | '\r'))
            .map_or(text.len(), |at| end + at);
        let mut at = end;
        let mut more = Vec::new();
        while let Some(line_break) = text[at..space].find('\n').map(|n| at + n) {
            let line = line_break + 1;
            let line_end = text[line..space].find('\n').map_or(space, |n| line + n);
            // The spaces before the next token are its indentation.
            if line_end == space && space < text.len() {
                break;
            }
            let content = text[line..line_end].trim_end_matches('\r');
            more.push(content);
            at = line_end;
            if content.len() > indent {
                lines.append(&mut more);
                stop = line + content.len();
            }
        }
    }
    let mut cut = Vec::with_capacity(lines.len());
    for line in lines {
        if line.is_char_boundary(indent.min(line.len()))
            && is_blank(&line[..indent.min(line.len())])
        {
            cut.push(line.get(indent..).unwrap_or_default());
        } else {
            // A line indented less than the first: not YAML, though read as such.
            return Err(Declined::Unsafe);
        }
    }
    Ok((cut, stop))
}

fn is_block(kind: SyntaxKind) -> bool {
    kind == BLOCK_MAPPING || kind == BLOCK_SEQUENCE
}

fn is_flow(kind: SyntaxKind) -> bool {
    kind == FLOW_MAPPING || kind == FLOW_SEQUENCE
}

/// The nearest block collection a token is in.
fn holder(token: &SyntaxToken) -> Option<SyntaxNode> {
    let mut node = Some(token.parent());
    while let Some(n) = node {
        if is_block(n.kind()) {
            return Some(n);
        }
        node = n.parent();
    }
    None
}

/// Where a block collection's first entry starts: after the anchor or tag of the collection.
fn first_entry(block: &SyntaxNode) -> usize {
    block
        .children()
        .find(|n| n.kind() == MAPPING_ENTRY || n.kind() == SEQUENCE_ITEM)
        .map_or(block.text_range().start(), |n| n.text_range().start())
        .into()
}

/// The nodes and tokens of a tree by their kinds, but white space and comments.
fn shape(root: &SyntaxNode) -> Vec<Option<SyntaxKind>> {
    root.preorder_with_tokens()
        .filter_map(|event| match event {
            WalkEvent::Enter(NodeOrToken::Node(node)) => Some(Some(node.kind())),
            WalkEvent::Enter(NodeOrToken::Token(token)) => Some(token.kind())
                .filter(|&kind| kind != WHITESPACE && kind != COMMENT)
                .map(Some),
            WalkEvent::Leave(NodeOrToken::Node(_)) => Some(None),
            WalkEvent::Leave(NodeOrToken::Token(_)) => None,
        })
        .collect()
}

/// A node by where it stands: no two block or flow collections start and end alike.
type Key = (usize, usize);

fn key(node: &SyntaxNode) -> Key {
    let range = node.text_range();
    (range.start().into(), range.end().into())
}

/// A column in the source and the one it became.
#[derive(Clone, Copy)]
struct Column {
    was: usize,
    is: usize,
}

struct Printer {
    indent: usize,
    end: &'static str,
    out: String,
    /// The columns of the block collections printed so far.
    columns: HashMap<Key, Column>,
    /// The columns of flow collections whose brackets open a line.
    brackets: HashMap<Key, usize>,
}

impl Printer {
    fn stream(&mut self, source: &Source<'_>) {
        // Comments on lines of their own, waiting for what comes after them.
        let mut waiting: Vec<&Piece<'_>> = Vec::new();
        let mut code: Option<&Piece<'_>> = None;
        let mut last: Option<&Piece<'_>> = None;
        for piece in &source.pieces {
            let own_line = last.is_none() || piece.breaks > 0;
            if piece.kind == COMMENT {
                if own_line {
                    waiting.push(piece);
                } else {
                    self.out.push_str(piece.space);
                    self.out.push_str(piece.text.trim_end());
                }
                last = Some(piece);
                continue;
            }
            if own_line {
                let column = self.place(piece);
                let next = Column {
                    was: piece.column,
                    is: if piece.kind == R_BRACK || piece.kind == R_CURLY {
                        column + self.indent
                    } else {
                        column
                    },
                };
                self.comments(&mut waiting, code, Some(next));
                // The comments, if any, stand between this piece and the code before.
                self.line(
                    piece,
                    code.filter(|_| last.is_some_and(|l| l.kind != COMMENT)),
                );
                self.spaces(column);
            } else if let Some(previous) = last {
                self.out.push_str(between(previous, piece));
            }
            self.print(piece, own_line);
            code = Some(piece);
            last = Some(piece);
        }
        self.comments(&mut waiting, code, None);
        let breaks = match last {
            Some(l) if l.keeps_breaks() => source.breaks,
            Some(l) if l.kind == BLOCK_SCALAR => source.breaks.min(1),
            _ => 1,
        };
        for _ in 0..breaks {
            self.out.push_str(self.end);
        }
    }

    /// Prints the comments waiting, each level with what it was level with.
    fn comments(
        &mut self,
        waiting: &mut Vec<&Piece<'_>>,
        code: Option<&Piece<'_>>,
        next: Option<Column>,
    ) {
        let mut known: Vec<Column> = Vec::new();
        let mut most = usize::MAX;
        if let Some(code) = code {
            let mut node = Some(code.token.parent());
            while let Some(n) = node {
                known.extend(self.columns.get(&key(&n)));
                node = n.parent();
            }
            // Indented more, it would be read as a line of the text above.
            if code.kind == BLOCK_SCALAR {
                most = known.first().map_or(0, |c| c.is);
            }
        }
        let mut before = code;
        for comment in waiting.drain(..) {
            let level = next
                .iter()
                .chain(&known)
                .find(|c| c.was == comment.column)
                .or_else(|| {
                    next.iter()
                        .chain(&known)
                        .filter(|c| c.was < comment.column)
                        .max_by_key(|c| c.was)
                });
            let column = level.map_or(comment.column, |c| c.is + (comment.column - c.was));
            self.line(comment, before.take());
            self.spaces(column.min(most));
            self.out.push_str(comment.text.trim_end());
        }
    }

    /// Ends the line before `piece`, which comes right after `code` unless that is `None`.
    fn line(&mut self, piece: &Piece<'_>, code: Option<&Piece<'_>>) {
        if self.out.trim_start_matches('\u{feff}').is_empty() {
            return;
        }
        let all = piece.goes_on || code.is_some_and(Piece::keeps_breaks);
        let breaks = if all {
            piece.breaks
        } else {
            piece.breaks.min(MAX_BREAKS)
        };
        for _ in 0..breaks {
            self.out.push_str(self.end);
        }
    }

    fn spaces(&mut self, n: usize) {
        self.out.extend(std::iter::repeat_n(' ', n));
    }

    /// The column of a piece that starts a line.
    fn place(&self, piece: &Piece<'_>) -> usize {
        let token = &piece.token;
        if matches!(piece.kind, DOC_START | DOC_END | DIRECTIVE) {
            return 0;
        }
        let at = usize::from(token.text_range().start());
        // How many brackets it is inside, and the outermost pair around it.
        let mut depth = 0;
        let mut bracket: Option<SyntaxNode> = None;
        let mut sequence = false;
        let mut entry = false;
        let mut node = Some(token.parent());
        while let Some(n) = node {
            let kind = n.kind();
            if is_flow(kind) {
                let open = n
                    .children_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .find(|t| t.kind() == L_BRACK || t.kind() == L_CURLY)
                    .map_or(0, |t| usize::from(t.text_range().start()));
                let closes =
                    token.text_range().end() == n.text_range().end() && token.parent() == n;
                if at > open {
                    depth += usize::from(!closes);
                    bracket = Some(n.clone());
                }
            } else if kind == MAPPING_ENTRY || kind == SEQUENCE_ITEM {
                entry = usize::from(n.text_range().start()) == at
                    || (piece.kind == COLON && token.parent() == n);
            } else if is_block(kind) {
                if let Some(column) = self.columns.get(&key(&n)) {
                    if entry {
                        return column.is;
                    }
                    let mapping = kind == BLOCK_MAPPING;
                    if sequence && mapping && piece.column == column.was {
                        return column.is;
                    }
                    let inside = column.is + if mapping { self.indent } else { DASH_WIDTH };
                    let around = if mapping { column.is } else { inside };
                    return match bracket {
                        Some(b) => self.bracket(&b).unwrap_or(around) + depth * self.indent,
                        None => inside,
                    };
                }
                if first_entry(&n) == at {
                    sequence = kind == BLOCK_SEQUENCE;
                }
                entry = false;
            }
            node = n.parent();
        }
        bracket.map_or(0, |b| self.bracket(&b).unwrap_or(0) + depth * self.indent)
    }

    fn bracket(&self, node: &SyntaxNode) -> Option<usize> {
        self.brackets.get(&key(node)).copied()
    }

    /// Prints a piece at the end of the output, and keeps the columns it sets.
    fn print(&mut self, piece: &Piece<'_>, own_line: bool) {
        let line = self.out.rfind('\n').map_or(0, |at| at + 1);
        let column = self.out[line..]
            .trim_start_matches('\u{feff}')
            .chars()
            .count();
        let at = usize::from(piece.token.text_range().start());
        let mut node = Some(piece.token.parent());
        while let Some(n) = node {
            if is_block(n.kind()) {
                if first_entry(&n) != at {
                    break;
                }
                self.columns.entry(key(&n)).or_insert(Column {
                    was: piece.column,
                    is: column,
                });
            } else if is_flow(n.kind()) && own_line && usize::from(n.text_range().start()) == at {
                self.brackets.insert(key(&n), column);
            }
            node = n.parent();
        }
        if piece.kind == BLOCK_SCALAR {
            self.block_scalar(piece);
        } else if piece.text.contains('\n') {
            // A quoted scalar over lines: how far they are indented is not part of it.
            let inside = holder(&piece.token)
                .and_then(|n| self.inside(&n))
                .unwrap_or(0);
            for (n, line) in piece.text.lines().enumerate() {
                if n > 0 {
                    self.out.push_str(self.end);
                }
                let line = if n > 0 {
                    line.trim_start_matches([' ', '\t'])
                } else {
                    line
                };
                if n > 0 && !line.is_empty() {
                    self.spaces(inside);
                }
                self.out.push_str(line);
            }
        } else {
            self.out.push_str(piece.text);
        }
    }

    /// The column of what the entries of a block collection hold.
    fn inside(&self, block: &SyntaxNode) -> Option<usize> {
        let column = self.columns.get(&key(block))?.is;
        Some(
            column
                + if block.kind() == BLOCK_MAPPING {
                    self.indent
                } else {
                    DASH_WIDTH
                },
        )
    }

    fn block_scalar(&mut self, piece: &Piece<'_>) {
        self.out.push_str(header(piece.text));
        let holder = holder(&piece.token);
        let explicit = indicators(piece.text)
            .chars()
            .find_map(|c| c.to_digit(10))
            .map(|d| d as usize);
        let indent = match (&holder, explicit) {
            (Some(n), Some(digit)) => self.columns.get(&key(n)).map_or(0, |c| c.is) + digit,
            (Some(n), None) => self.inside(n).unwrap_or(self.indent),
            (None, Some(digit)) => digit,
            (None, None) => self.indent,
        };
        for line in &piece.lines {
            self.out.push_str(self.end);
            if !line.is_empty() {
                self.spaces(indent);
                self.out.push_str(line);
            }
        }
    }
}

/// The space between two pieces of one line.
fn between<'a>(previous: &Piece<'_>, piece: &Piece<'a>) -> &'a str {
    if piece.goes_on {
        return piece.space;
    }
    let as_written = if piece.space.is_empty() { "" } else { " " };
    let (before, after) = (previous.kind, piece.kind);
    if matches!(before, L_BRACK | L_CURLY) || matches!(after, R_BRACK | R_CURLY) {
        return as_written;
    }
    match (before, after) {
        (COLON, COMMA) => as_written,
        (_, COMMA) => "",
        // An alias, anchor or tag would take the colon as part of its name.
        (COLON | COMMA | DASH | QUESTION | ALIAS | ANCHOR | TAG, _) => " ",
        (_, COLON) => "",
        _ => as_written,
    }
}

#[cfg(test)]
#[path = "format_test.rs"]
mod tests;
