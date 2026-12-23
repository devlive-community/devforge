//! Formatting scripts: one clause to a line, long lists one item to a line, a table's columns
//! below each other. A statement short enough stays on one line.
//!
//! Only white space and, when asked, the case of SQL's own words change. Statements whose
//! layout says more than their words (routines, triggers, what clients read themselves) are
//! left as they are, and so is a script with something unclosed. What comes out is read again
//! and compared with what went in before it is given.

use devforge_sql_parser::parse;
use devforge_sql_syntax::kinds::{
    ALTER_TABLE, COMMA, COMMAND, COMMENT, CREATE_OBJECT, CREATE_TABLE, DATA, DOLLAR_QUOTE, L_PAREN,
    NAME, OPERATOR, OTHER_STATEMENT, R_PAREN, SEMICOLON, STRING, SUBQUERY, TABLE_BODY, TERMINATOR,
    WHITESPACE, WORD,
};
use devforge_sql_syntax::{SyntaxKind, SyntaxNode};
use devforge_syntax::NodeOrToken;

use crate::Dialect;
use crate::schema::creates;

/// A statement or query that takes no more than this stays on one line.
const SHORT: usize = 60;
/// Comparisons and the like, which stand between spaces.
const SPACED: &[&str] = &["=", "<", ">", "<=", ">=", "<>", "!=", "||", ":=", "<=>"];
/// Words a bracket after them stands apart from.
const APART: &[&str] = &[
    "AND", "AS", "BY", "CHECK", "ELSE", "FROM", "HAVING", "IN", "JOIN", "NOT", "ON", "OR", "OVER",
    "SELECT", "SET", "THEN", "UNION", "USING", "WHEN", "WHERE",
];
/// Words before `JOIN`.
const JOINS: &[&str] = &[
    "CROSS", "FULL", "INNER", "LEFT", "NATURAL", "OUTER", "RIGHT",
];

/// How SQL's own words are written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Case {
    /// As they are.
    #[default]
    Keep,
    Upper,
    Lower,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub indent: usize,
    pub width: usize,
    pub words: Case,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            indent: 4,
            width: 100,
            words: Case::Keep,
        }
    }
}

#[derive(Debug, Clone)]
struct Comment {
    text: String,
    /// It starts a line.
    first: bool,
    /// A line ends after it.
    last: bool,
    /// A blank line comes before it.
    blank: bool,
}

#[derive(Debug, Clone)]
struct Token {
    kind: SyntaxKind,
    text: String,
    /// SQL's own word, in upper case; empty for names and signs.
    word: String,
    /// Whether white space comes before it.
    space: bool,
    /// Whether it starts a line.
    first: bool,
    /// Whether a blank line comes before it.
    blank: bool,
    before: Vec<Comment>,
    /// The comment that ends its line.
    after: Option<String>,
    start: usize,
    end: usize,
    /// What brackets it opens hold.
    holds: Holds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Values,
    Query,
    Columns,
}

#[derive(Debug, Clone)]
enum Item {
    Token(Token),
    Group {
        open: Token,
        items: Vec<Item>,
        close: Token,
    },
}

impl Item {
    fn first(&self) -> &Token {
        match self {
            Self::Token(token) | Self::Group { open: token, .. } => token,
        }
    }

    fn word(&self) -> &str {
        match self {
            Self::Token(token) => &token.word,
            Self::Group { .. } => "",
        }
    }

    fn is_comma(&self) -> bool {
        matches!(self, Self::Token(token) if token.kind == COMMA)
    }
}

/// `text` formatted, or the message that says why it is not.
pub fn format(text: &str, dialect: Option<Dialect>, style: &Style) -> Result<String, &'static str> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    if crate::analyze(text, Some(dialect))
        .diagnostics
        .iter()
        .any(|d| d.severity == "error")
    {
        return Err("format.unclosed");
    }
    let root = parse(text, dialect).syntax();
    let mut out = Writer {
        out: String::with_capacity(text.len() + text.len() / 4),
        column: 0,
        ended: false,
        style: *style,
    };
    let (statements, rest) = statements(&root, style);
    for (kind, tokens) in &statements {
        out.statement(text, *kind, tokens);
    }
    for comment in &rest {
        out.comment(comment, 0);
    }
    let mut formatted = out.out.trim_end().to_string();
    if !formatted.is_empty() {
        formatted.push('\n');
    }
    if text.contains("\r\n") {
        formatted = formatted.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if substance(&formatted, dialect) != substance(text, dialect) {
        return Err("format.not-safe");
    }
    Ok(formatted)
}

/// Everything in `text` but its white space, and words in one case.
fn substance(text: &str, dialect: Dialect) -> Vec<(SyntaxKind, String)> {
    parse(text, dialect)
        .syntax()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| t.kind() != WHITESPACE)
        .map(|t| {
            let text = match t.kind() {
                WORD => t.text().to_lowercase(),
                COMMENT => t.text().trim_end().replace("\r\n", "\n"),
                _ => t.text().replace("\r\n", "\n"),
            };
            (t.kind(), text)
        })
        .collect()
}

/// The layout a statement gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    Query,
    Table,
    /// A view, whose query starts a line.
    View,
    /// One line, broken at its commas.
    Plain,
    AsIs,
    /// What ends a statement, a client's line or rows.
    Between,
}

fn layout(node: &SyntaxNode) -> Layout {
    let inner = node
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .any(|t| matches!(t.kind(), SEMICOLON | DOLLAR_QUOTE));
    if inner {
        return Layout::AsIs;
    }
    match node.kind() {
        CREATE_TABLE => Layout::Table,
        ALTER_TABLE => Layout::Plain,
        CREATE_OBJECT => match creates(node).as_deref() {
            Some("VIEW") => Layout::View,
            Some("INDEX") => Layout::Plain,
            _ => Layout::AsIs,
        },
        OTHER_STATEMENT => {
            let first = node
                .descendants_with_tokens()
                .filter_map(NodeOrToken::into_token)
                .find(|t| !matches!(t.kind(), WHITESPACE | COMMENT));
            let query = first.is_some_and(|t| {
                t.kind() == L_PAREN
                    || [
                        "SELECT", "WITH", "INSERT", "REPLACE", "UPDATE", "DELETE", "VALUES",
                    ]
                    .iter()
                    .any(|w| t.text().eq_ignore_ascii_case(w))
            });
            if query { Layout::Query } else { Layout::AsIs }
        }
        _ => Layout::AsIs,
    }
}

/// The tokens of each statement and of what is between them, comments with the token they
/// belong to, and the comments after the last.
fn statements(root: &SyntaxNode, style: &Style) -> (Vec<(Layout, Vec<Token>)>, Vec<Comment>) {
    let mut found: Vec<(Layout, Vec<Token>)> = Vec::new();
    let mut comments: Vec<Comment> = Vec::new();
    // The line breaks since the last token or comment, and whether anything was between.
    let (mut breaks, mut space) = (1, false);
    for child in root.children_with_tokens() {
        let (layout, tokens) = match child {
            NodeOrToken::Node(node) => (
                layout(&node),
                node.descendants_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .collect::<Vec<_>>(),
            ),
            NodeOrToken::Token(token) => (Layout::Between, vec![token]),
        };
        let mut own = Vec::new();
        for token in tokens {
            let text = token.text();
            match token.kind() {
                WHITESPACE => {
                    breaks += text.matches('\n').count();
                    space = true;
                }
                COMMENT => {
                    let ends = token.next_token().is_none_or(|t| t.text().contains('\n'));
                    let text = text.trim_end().to_string();
                    let last: Option<&mut Token> = own
                        .last_mut()
                        .or_else(|| found.last_mut().and_then(|(_, tokens)| tokens.last_mut()));
                    match last.filter(|t: &&mut Token| {
                        breaks == 0 && ends && t.after.is_none() && comments.is_empty()
                    }) {
                        Some(last) => last.after = Some(text),
                        None => comments.push(Comment {
                            text,
                            first: breaks > 0,
                            last: ends,
                            blank: breaks > 1,
                        }),
                    }
                    (breaks, space) = (0, false);
                }
                kind => {
                    let named = token.parent().kind() == NAME;
                    let own_word = crate::style(&token) == Some("keyword");
                    let range = token.text_range();
                    own.push(Token {
                        kind,
                        text: match style.words {
                            Case::Upper if own_word => text.to_uppercase(),
                            Case::Lower if own_word => text.to_lowercase(),
                            _ => text.to_string(),
                        },
                        word: if kind == WORD && !named {
                            text.to_uppercase()
                        } else {
                            String::new()
                        },
                        space,
                        first: breaks > 0,
                        blank: breaks > 1,
                        before: std::mem::take(&mut comments),
                        after: None,
                        start: range.start().into(),
                        end: range.end().into(),
                        holds: match token.parent().kind() {
                            SUBQUERY => Holds::Query,
                            TABLE_BODY => Holds::Columns,
                            _ => Holds::Values,
                        },
                    });
                    (breaks, space) = (0, false);
                }
            }
        }
        if !own.is_empty() {
            found.push((layout, own));
        }
    }
    (found, comments)
}

/// Puts spaces around comparisons, whose signs are tokens of their own.
fn space_signs(tokens: &mut [Token]) {
    let mut at = 0;
    while at < tokens.len() {
        if tokens[at].kind != OPERATOR {
            at += 1;
            continue;
        }
        let mut end = at + 1;
        while end < tokens.len() && tokens[end].kind == OPERATOR && !tokens[end].space {
            end += 1;
        }
        // `a=-1` compares with a negative number.
        let mut sign = end;
        while sign > at + 1 && matches!(tokens[sign - 1].text.as_str(), "-" | "+") {
            sign -= 1;
        }
        let text: String = tokens[at..sign].iter().map(|t| t.text.as_str()).collect();
        if SPACED.contains(&text.as_str()) {
            tokens[at].space = true;
            if let Some(next) = tokens.get_mut(sign) {
                next.space = true;
            }
        }
        at = end;
    }
}

/// The tokens with what brackets hold as one item.
fn group(tokens: Vec<Token>) -> Vec<Item> {
    let mut open: Vec<(Token, Vec<Item>)> = Vec::new();
    let mut items = Vec::new();
    for token in tokens {
        if token.kind == L_PAREN {
            open.push((token, std::mem::take(&mut items)));
        } else if token.kind == R_PAREN
            && let Some((first, outer)) = open.pop()
        {
            let inner = std::mem::replace(&mut items, outer);
            items.push(Item::Group {
                open: first,
                items: inner,
                close: token,
            });
        } else {
            items.push(Item::Token(token));
        }
    }
    // Brackets that nothing closes do not come here.
    while let Some((first, mut outer)) = open.pop() {
        outer.push(Item::Token(first));
        outer.append(&mut items);
        items = outer;
    }
    items
}

/// Whether a space comes between two items next to each other on a line.
fn spaced(previous: &Item, next: &Item) -> bool {
    let token = next.first();
    let apart = match previous {
        Item::Group { .. } => token.kind == WORD,
        Item::Token(before) => {
            before.kind == COMMA
                || before.kind == L_PAREN && token.kind != R_PAREN && token.space
                || token.kind == L_PAREN && APART.contains(&before.word.as_str())
        }
    };
    !matches!(token.kind, COMMA | R_PAREN | TERMINATOR) && (apart || token.space)
}

/// The width of `items` on one line; none when something in them ends a line.
fn flat(items: &[Item]) -> Option<usize> {
    let mut width = 0;
    let plain = |token: &Token| {
        let one = token.before.is_empty() && token.after.is_none() && !token.text.contains('\n');
        one.then(|| token.text.chars().count())
    };
    for (n, item) in items.iter().enumerate() {
        if n > 0 {
            if strings_apart(&items[n - 1], item) {
                return None;
            }
            width += usize::from(spaced(&items[n - 1], item));
        }
        width += match item {
            Item::Token(token) => plain(token)?,
            Item::Group { open, items, close } => plain(open)? + flat(items)? + plain(close)?,
        };
    }
    Some(width)
}

/// Strings on lines of their own are one string to some databases, and only there.
fn strings_apart(previous: &Item, next: &Item) -> bool {
    matches!((previous, next), (Item::Token(a), Item::Token(b))
        if a.kind == STRING && b.kind == STRING && b.first)
}

/// Where the parts of `items` at top level that `at` names start, `CASE … END` passed over.
fn starts(items: &[Item], mut at: impl FnMut(usize) -> bool) -> Vec<usize> {
    let mut depth = 0;
    let mut found = Vec::new();
    for (n, item) in items.iter().enumerate() {
        match item.word() {
            "CASE" => depth += 1,
            "END" if depth > 0 => depth -= 1,
            _ if depth == 0 && at(n) => found.push(n),
            _ => {}
        }
    }
    found
}

/// Where the conditions after the first start: at `AND` and `OR`, but for `BETWEEN … AND`.
fn conditions(items: &[Item]) -> Vec<usize> {
    let mut between = false;
    starts(items, |n| match items[n].word() {
        "BETWEEN" => {
            between = true;
            false
        }
        "AND" => !std::mem::take(&mut between),
        "OR" => true,
        _ => false,
    })
}

/// Where the clauses of a query start.
fn clauses(items: &[Item]) -> Vec<usize> {
    let word = |n: usize| items.get(n).map_or("", Item::word);
    let named = |n: usize, name: &str| {
        items
            .get(n)
            .is_some_and(|i| i.first().text.eq_ignore_ascii_case(name))
    };
    let first = word(0).to_string();
    let mut last = String::new();
    starts(items, |n| {
        let before = if n == 0 { "" } else { word(n - 1) };
        let new = match word(n) {
            "SELECT" | "WHERE" | "HAVING" | "LIMIT" | "RETURNING" | "WINDOW" | "FETCH"
            | "UNION" | "EXCEPT" | "INTERSECT" | "MINUS" => true,
            "FROM" => !matches!(before, "DELETE" | "DISTINCT"),
            "OFFSET" => last != "LIMIT",
            "VALUES" => last != "ON",
            "SET" => first == "UPDATE" && last != "SET",
            "GROUP" | "ORDER" => named(n + 1, "BY"),
            "ON" => named(n + 1, "CONFLICT") || named(n + 1, "DUPLICATE"),
            "FOR" => named(n + 1, "UPDATE") || named(n + 1, "SHARE"),
            "JOIN" | "STRAIGHT_JOIN" => !JOINS.contains(&before),
            join if JOINS.contains(&join) => {
                !JOINS.contains(&before) && (word(n + 1) == "JOIN" || JOINS.contains(&word(n + 1)))
            }
            _ => false,
        };
        if new {
            last = word(n).to_string();
        }
        new
    })
}

/// How many words name the clause `items` before what it lists.
fn heading(items: &[Item]) -> usize {
    let words = items.iter().take_while(|i| !i.word().is_empty());
    match items.first().map_or("", Item::word) {
        "GROUP" | "ORDER" => 2,
        "SELECT" => words
            .take_while(|i| {
                matches!(
                    i.word(),
                    "SELECT" | "DISTINCT" | "ALL" | "SQL_CALC_FOUND_ROWS"
                )
            })
            .count(),
        _ => 1,
    }
}

struct Writer {
    out: String,
    column: usize,
    /// A comment ended the line.
    ended: bool,
    style: Style,
}

impl Writer {
    fn write(&mut self, text: &str) {
        self.out.push_str(text);
        match text.rfind('\n') {
            Some(at) => self.column = text[at + 1..].chars().count(),
            None => self.column += text.chars().count(),
        }
    }

    /// Starts a line, unless one is started already.
    fn line(&mut self, indent: usize) {
        self.ended = false;
        while self.out.ends_with([' ', '\t']) {
            self.out.pop();
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.column = 0;
        self.write(&" ".repeat(indent * self.style.indent));
    }

    fn blank(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.line(0);
            self.out.push('\n');
        }
    }

    fn at_start(&self) -> bool {
        self.out[self.out.rfind('\n').map_or(0, |at| at + 1)..]
            .trim()
            .is_empty()
    }

    fn comment(&mut self, comment: &Comment, indent: usize) {
        if comment.first && comment.blank && indent == 0 {
            self.blank();
        }
        if comment.first || self.ended {
            self.line(indent);
        } else if !self.at_start() {
            self.write(" ");
        }
        self.write(&comment.text);
        self.ended = comment.last;
    }

    fn token(&mut self, token: &Token, space: bool, indent: usize) {
        for comment in &token.before {
            self.comment(comment, indent);
        }
        if self.ended {
            self.line(indent);
        } else if !self.at_start()
            && if token.before.is_empty() {
                space
            } else {
                token.space
            }
        {
            self.write(" ");
        }
        self.write(&token.text);
        if let Some(comment) = &token.after {
            self.write(" ");
            self.write(comment);
            self.ended = true;
        }
    }

    fn statement(&mut self, text: &str, layout: Layout, tokens: &[Token]) {
        let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
            return;
        };
        if layout == Layout::Between {
            // `;` follows its statement; what stands on a line of its own keeps it.
            if first.text == ";" || first.kind == TERMINATOR && !first.first {
                return self.token(first, first.text != ";" && first.space, 0);
            }
        }
        if first.blank && first.before.is_empty() {
            self.blank();
        }
        if first.before.first().is_none_or(|c| c.first) {
            self.line(0);
        }
        if matches!(layout, Layout::Between | Layout::AsIs) {
            for comment in &first.before {
                self.comment(comment, 0);
            }
            if first.before.last().is_some_and(|c| c.last) {
                if first.blank {
                    self.blank();
                }
                self.line(0);
            }
            if first.kind == DATA || first.kind == COMMAND || first.kind == TERMINATOR {
                self.write(&first.text);
            } else {
                let whole = text.get(first.start..last.end).unwrap_or_default();
                self.write(whole);
            }
            if let Some(comment) = &last.after {
                self.write(" ");
                self.write(comment);
                self.ended = true;
            }
            return;
        }
        let mut tokens = tokens.to_vec();
        for comment in std::mem::take(&mut tokens[0].before) {
            self.comment(&comment, 0);
        }
        if first.blank && !first.before.is_empty() {
            self.blank();
        }
        space_signs(&mut tokens);
        let items = group(tokens);
        match layout {
            Layout::Query => self.query(&items, 0),
            Layout::Plain => {
                if self.fits(&items) {
                    self.run(&items, 0);
                } else {
                    self.list(&items, 0);
                }
            }
            _ => {
                let query = starts(&items, |n| matches!(items[n].word(), "SELECT" | "WITH"))
                    .first()
                    .copied()
                    .filter(|at| {
                        items[*at].word() == "SELECT"
                            || at.checked_sub(1).is_some_and(|b| items[b].word() == "AS")
                    })
                    .unwrap_or(items.len());
                self.run(&items[..query], 0);
                if query < items.len() {
                    self.line(0);
                    self.query(&items[query..], 0);
                }
            }
        }
    }

    fn fits(&self, items: &[Item]) -> bool {
        !self.ended && flat(items).is_some_and(|w| self.column + w < self.style.width)
    }

    fn query(&mut self, items: &[Item], indent: usize) {
        if self.fits(items) && flat(items).is_some_and(|w| w <= SHORT) {
            return self.run(items, indent);
        }
        let mut starts = clauses(items);
        if starts.first() != Some(&0) {
            starts.insert(0, 0);
        }
        starts.push(items.len());
        for pair in starts.windows(2) {
            if pair[0] > 0 {
                self.line(indent);
            }
            self.clause(&items[pair[0]..pair[1]], indent);
        }
    }

    fn clause(&mut self, items: &[Item], indent: usize) {
        let conditions = conditions(items);
        let word = items.first().map_or("", Item::word);
        let filters = matches!(word, "WHERE" | "HAVING");
        if self.fits(items) && !(filters && !conditions.is_empty()) {
            return self.run(items, indent);
        }
        if word == "WITH" {
            return self.list(items, indent);
        }
        let commas = starts(items, |n| items[n].is_comma());
        if !conditions.is_empty() && (filters || commas.is_empty()) {
            return self.broken(items, &conditions, indent);
        }
        let head = heading(items);
        if !commas.is_empty()
            && head < items.len()
            && matches!(word, "SELECT" | "GROUP" | "ORDER" | "SET" | "VALUES")
        {
            self.run(&items[..head], indent);
            self.line(indent + 1);
            return self.list_from(&items[head..], indent + 1, indent + 1);
        }
        if commas.is_empty() {
            self.run(items, indent);
        } else {
            self.list_from(items, indent, indent + 1);
        }
    }

    /// `items` with a line for each of `starts` after the first.
    fn broken(&mut self, items: &[Item], starts: &[usize], indent: usize) {
        let mut from = 0;
        for &at in starts.iter().chain([&items.len()]) {
            if at == from {
                continue;
            }
            if from > 0 {
                self.line(indent + 1);
            }
            self.run(&items[from..at], if from > 0 { indent + 1 } else { indent });
            from = at;
        }
    }

    /// `items` with a line for each after a comma, further in but for `WITH`'s queries.
    fn list(&mut self, items: &[Item], indent: usize) {
        let next = if items.first().is_some_and(|i| i.word() == "WITH") {
            indent
        } else {
            indent + 1
        };
        self.list_from(items, indent, next);
    }

    fn list_from(&mut self, items: &[Item], indent: usize, next: usize) {
        let mut from = 0;
        for at in starts(items, |n| items[n].is_comma())
            .into_iter()
            .map(|at| at + 1)
            .chain([items.len()])
        {
            if from == at {
                continue;
            }
            if from > 0 {
                self.line(next);
            }
            self.run(&items[from..at], if from > 0 { next } else { indent });
            from = at;
        }
    }

    /// `items` one after another, brackets and `CASE` broken where they do not fit.
    fn run(&mut self, items: &[Item], indent: usize) {
        // Whether each `CASE` around is broken.
        let mut cases: Vec<bool> = Vec::new();
        for (n, item) in items.iter().enumerate() {
            let broken = cases.last().copied().unwrap_or(false);
            let depth = indent + cases.iter().filter(|b| **b).count();
            match item.word() {
                "WHEN" | "ELSE" if broken => self.line(depth),
                "END" if broken => self.line(depth.saturating_sub(1)),
                _ if n > 0 && strings_apart(&items[n - 1], item) => self.line(depth),
                _ => {}
            }
            let space = n > 0 && spaced(&items[n - 1], item);
            match item {
                Item::Token(token) => {
                    if token.word == "CASE" {
                        let end = case_end(&items[n..]);
                        cases.push(!self.fits(&items[n..n + end]));
                    } else if token.word == "END" {
                        cases.pop();
                    }
                    self.token(token, space, depth);
                }
                Item::Group { open, items, close } => {
                    self.group((open, items, close), space, depth);
                }
            }
        }
    }

    fn group(
        &mut self,
        (open, items, close): (&Token, &[Item], &Token),
        space: bool,
        indent: usize,
    ) {
        self.token(open, space, indent);
        let query = open.holds == Holds::Query;
        let short = flat(items).is_some_and(|w| w <= SHORT) || !query;
        let whole = close.before.is_empty() && open.after.is_none();
        if items.is_empty() || open.holds != Holds::Columns && whole && short && self.fits(items) {
            self.run(items, indent);
            return self.token(close, false, indent);
        }
        let commas = !starts(items, |n| items[n].is_comma()).is_empty();
        let conditions = conditions(items);
        if !query && !commas && conditions.is_empty() && open.holds != Holds::Columns {
            self.run(items, indent);
            return self.token(close, false, indent);
        }
        self.line(indent + 1);
        if query {
            self.query(items, indent + 1);
        } else if commas || conditions.is_empty() {
            self.list_from(items, indent + 1, indent + 1);
        } else {
            let mut from = 0;
            for at in conditions.into_iter().chain([items.len()]) {
                if from > 0 {
                    self.line(indent + 1);
                }
                self.run(&items[from..at], indent + 1);
                from = at;
            }
        }
        for comment in &close.before {
            self.comment(comment, indent + 1);
        }
        self.line(indent);
        let close = Token {
            before: Vec::new(),
            ..close.clone()
        };
        self.token(&close, false, indent);
    }
}

/// How many of `items` the `CASE` they start with takes.
fn case_end(items: &[Item]) -> usize {
    let mut depth = 0;
    for (n, item) in items.iter().enumerate() {
        match item.word() {
            "CASE" => depth += 1,
            "END" => {
                depth -= 1;
                if depth == 0 {
                    return n + 1;
                }
            }
            _ => {}
        }
    }
    items.len()
}

#[cfg(test)]
#[path = "format_test.rs"]
mod tests;
