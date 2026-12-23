//! What can be written at a place: tables, columns, types and SQL's own words.

use devforge_sql_parser::{is_reserved, parse};
use devforge_sql_syntax::kinds::{
    COLUMN_DEF, COMMA, COMMAND, COMMENT, CREATE_OBJECT, DATA, DOT, L_PAREN, NAME, QUOTED_NAME,
    STRING, TABLE_BODY, TABLE_REF, TERMINATOR, WORD,
};
use devforge_sql_syntax::{SyntaxNode, SyntaxToken};
use serde::Serialize;

use crate::Dialect;
use crate::schema::{Catalog, Column, Named, TableKind, child, creates, parts, unquoted};
use crate::scope::{cte_name, ctes, sources};
use crate::words::{
    CLAUSES, CONSTRAINTS, FUNCTIONS, MYSQL_TYPES, ORACLE_TYPES, POSTGRESQL_TYPES, SQLITE_TYPES,
    SQLSERVER_TYPES, STATEMENTS, TYPES,
};

/// One completion, as the platform takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub label: String,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub insert: String,
    pub start: usize,
    pub end: usize,
}

struct Items {
    items: Vec<Item>,
    start: usize,
    end: usize,
    dialect: Dialect,
    lower: bool,
}

impl Items {
    fn push(&mut self, label: String, kind: &'static str, detail: Option<String>, insert: String) {
        if !self
            .items
            .iter()
            .any(|i| i.kind == kind && i.label.eq_ignore_ascii_case(&label))
        {
            self.items.push(Item {
                label,
                kind,
                detail,
                insert,
                start: self.start,
                end: self.end,
            });
        }
    }

    fn words(&mut self, words: &[&str], kind: &'static str) {
        for word in words {
            let word = if self.lower {
                word.to_lowercase()
            } else {
                word.to_string()
            };
            self.push(word.clone(), kind, None, word);
        }
    }

    fn name(&mut self, name: &Named, kind: &'static str, detail: Option<String>) {
        let insert = written(name, self.dialect);
        self.push(name.name.clone(), kind, detail, insert);
    }

    fn column(&mut self, column: &Column, table: &str) {
        let detail = match &column.ty {
            Some(ty) => format!("{ty} · {table}"),
            None => table.to_string(),
        };
        self.name(&column.name, "field", Some(detail));
    }

    fn tables(&mut self, catalog: &Catalog, schema: Option<&str>) {
        for table in catalog.tables(schema) {
            let kind = match table.kind {
                TableKind::View => "interface",
                _ => "class",
            };
            // A table asked for by its schema has it written already.
            match catalog.elsewhere(table).filter(|_| schema.is_none()) {
                Some(other) => {
                    let other = table.name.quoted_alike(other);
                    let insert = format!(
                        "{}.{}",
                        written(&other, self.dialect),
                        written(&table.name, self.dialect)
                    );
                    let label = format!("{}.{}", other.name, table.name.name);
                    self.push(label, kind, None, insert);
                }
                None => self.name(&table.name, kind, table.schema.clone()),
            }
        }
    }
}

/// `name` as it has to be written: in the quotes of its declaration where it needs them.
fn written(name: &Named, dialect: Dialect) -> String {
    let plain = name
        .name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        && !name.name.starts_with(|c: char| c.is_ascii_digit())
        && !is_reserved(&name.name);
    // Names without quotes are folded to one case there.
    let folds = match dialect {
        Dialect::PostgreSql => name.name.chars().any(char::is_uppercase),
        Dialect::Oracle => name.name.chars().any(char::is_lowercase),
        _ => false,
    };
    if name.raw != name.name && (!plain || folds) {
        name.raw.clone()
    } else {
        name.name.clone()
    }
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The token before `token` that is not white space or a comment.
fn before(token: &SyntaxToken) -> Option<SyntaxToken> {
    let mut previous = token.prev_token();
    while previous
        .as_ref()
        .is_some_and(|t| t.kind() == COMMENT || t.text().trim().is_empty())
    {
        previous = previous?.prev_token();
    }
    previous
}

/// Whether SQL's words are written in lower case where `typed` is being typed.
fn in_lower_case(typed: &str, root: &SyntaxNode) -> bool {
    if typed.chars().any(char::is_alphabetic) {
        return typed.chars().any(char::is_lowercase);
    }
    let (mut lower, mut upper) = (0, 0);
    for token in root
        .descendants_with_tokens()
        .filter_map(devforge_syntax::NodeOrToken::into_token)
        .filter(|t| t.kind() == WORD && is_reserved(t.text()))
        .take(200)
    {
        if token.text().chars().any(char::is_lowercase) {
            lower += 1;
        } else {
            upper += 1;
        }
    }
    lower > upper
}

/// What can be written at byte `offset` of `text`.
pub fn complete(
    text: &str,
    dialect: Option<Dialect>,
    offset: usize,
    catalog: &Catalog,
) -> Vec<Item> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let root = parse(text, dialect).syntax();
    let Some(typed) = text.get(..offset) else {
        return Vec::new();
    };
    let start = typed
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_name(*c))
        .last()
        .map_or(offset, |(at, _)| at);
    let mut items = Items {
        items: Vec::new(),
        start,
        end: offset,
        dialect,
        lower: in_lower_case(&typed[start..], &root),
    };
    let Ok(at) = u32::try_from(offset) else {
        return Vec::new();
    };
    // Nothing is offered in a string or a comment.
    if let Some(token) = root.token_at_offset(at.into()).left_biased() {
        let range = crate::Span::from(token.text_range());
        let inside = range.start < offset && offset < range.end;
        let open = match token.kind() {
            COMMENT => inside || range.end == offset && !token.text().ends_with("*/"),
            STRING | DATA | COMMAND => inside,
            QUOTED_NAME => inside,
            _ => false,
        };
        if open {
            return Vec::new();
        }
    }
    let Some(previous) = last_token(&root, &typed[..start]) else {
        items.words(STATEMENTS, "keyword");
        return items.items;
    };
    if matches!(previous.kind(), TERMINATOR | COMMAND | DATA) {
        items.words(STATEMENTS, "keyword");
        return items.items;
    }
    if previous.kind() == DOT {
        after_dot(&previous, catalog, &mut items);
        return items.items;
    }
    if tables_follow(&previous) {
        for query in ctes(&previous.parent()) {
            if let Some(name) = cte_name(&query) {
                items.name(&name, "class", None);
            }
        }
        items.tables(catalog, None);
        items.words(&["SELECT"], "keyword");
        return items.items;
    }
    if type_follows(&previous) {
        items.words(TYPES, "struct");
        items.words(
            match dialect {
                Dialect::MySql => MYSQL_TYPES,
                Dialect::PostgreSql => POSTGRESQL_TYPES,
                Dialect::Sqlite => SQLITE_TYPES,
                Dialect::Oracle => ORACLE_TYPES,
                Dialect::SqlServer => SQLSERVER_TYPES,
                Dialect::Generic => &["INT", "TEXT", "DATETIME", "JSON"],
            },
            "struct",
        );
        return items.items;
    }
    let sources = sources(&previous, catalog);
    for source in &sources {
        for held in &source.columns {
            items.column(&held.column, &source.name.name);
        }
    }
    if previous
        .parent()
        .ancestors()
        .any(|n| n.kind() == TABLE_BODY || n.kind() == COLUMN_DEF)
    {
        items.words(CONSTRAINTS, "keyword");
        return items.items;
    }
    for source in &sources {
        items.name(&source.name, "variable", None);
    }
    items.words(CLAUSES, "keyword");
    items.words(FUNCTIONS, "function");
    items.items
}

/// The last token of `typed`, what is before a place in `root`'s text, but for comments.
fn last_token(root: &SyntaxNode, typed: &str) -> Option<SyntaxToken> {
    let at = u32::try_from(typed.trim_end().len().checked_sub(1)?).ok()?;
    let token = root.token_at_offset(at.into()).right_biased()?;
    if token.kind() == COMMENT {
        before(&token)
    } else {
        Some(token)
    }
}

/// The tables the statement at byte `offset` of `text` names, each with its schema when that
/// is written: those whose columns completing there may need.
pub fn tables_named(
    text: &str,
    dialect: Option<Dialect>,
    offset: usize,
) -> Vec<(Option<String>, String)> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let root = parse(text, dialect).syntax();
    let Some(statement) = text
        .get(..offset)
        .and_then(|typed| last_token(&root, typed))
        .filter(|token| token.kind() != TERMINATOR)
        .and_then(|token| statement_of(&token))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for name in statement
        .descendants()
        .filter(|n| n.kind() == TABLE_REF)
        .filter_map(|n| child(&n, NAME))
    {
        let mut names = parts(&name).into_iter().rev().map(|t| unquoted(t.text()));
        if let Some(table) = names.next() {
            let named = (names.next(), table);
            if !found.contains(&named) {
                found.push(named);
            }
        }
    }
    found
}

/// The columns of what is named before `dot`, or the tables of that schema.
fn after_dot(dot: &SyntaxToken, catalog: &Catalog, items: &mut Items) {
    let Some(name) = dot
        .prev_token()
        .filter(|t| t.kind() == WORD || t.kind() == QUOTED_NAME)
        .map(|t| unquoted(t.text()))
    else {
        return;
    };
    let in_table = dot
        .parent()
        .ancestors()
        .any(|n| n.kind() == TABLE_REF && n.children().any(|c| c.kind() == NAME));
    if !in_table && let Some(source) = sources(dot, catalog).iter().find(|s| s.name.is(&name)) {
        for held in &source.columns {
            items.column(&held.column, &source.name.name);
        }
        return;
    }
    items.tables(catalog, Some(&name));
}

/// Whether a table's name comes after `token`.
fn tables_follow(token: &SyntaxToken) -> bool {
    let word = token.text().to_ascii_uppercase();
    let in_name = token.parent().kind() == NAME;
    if token.kind() == WORD && !in_name {
        return match word.as_str() {
            "FROM" | "JOIN" | "STRAIGHT_JOIN" | "INTO" | "REFERENCES" => true,
            // `CREATE TABLE` names a new one.
            "TABLE" | "EXISTS" | "ONLY" => {
                let first = token
                    .parent()
                    .ancestors()
                    .last()
                    .and_then(|_| statement_word(token));
                matches!(first.as_deref(), Some("DROP" | "ALTER" | "TRUNCATE"))
            }
            "UPDATE" => before(token)
                .is_none_or(|t| t.kind() == TERMINATOR || t.kind() == L_PAREN || t.text() == ")"),
            "ON" => token.parent().ancestors().any(|n| {
                n.kind() == CREATE_OBJECT
                    && matches!(creates(&n).as_deref(), Some("INDEX" | "TRIGGER"))
            }),
            _ => false,
        };
    }
    // `FROM a, `.
    token.kind() == COMMA
        && before(token).is_some_and(|t| t.parent().ancestors().any(|n| n.kind() == TABLE_REF))
        && token.parent().kind() != TABLE_REF
}

/// The statement `token` is in.
fn statement_of(token: &SyntaxToken) -> Option<SyntaxNode> {
    token
        .parent()
        .ancestors()
        .filter(|n| n.parent().is_some_and(|p| p.parent().is_none()))
        .last()
}

/// The first word of the statement `token` is in, in upper case.
fn statement_word(token: &SyntaxToken) -> Option<String> {
    let statement = statement_of(token)?;
    let mut first = statement.first_token();
    while first
        .as_ref()
        .is_some_and(|t| t.kind() == COMMENT || t.text().trim().is_empty())
    {
        first = first?.next_token();
    }
    Some(first?.text().to_ascii_uppercase())
}

/// Whether a column's type comes after `token`, the column's name.
fn type_follows(token: &SyntaxToken) -> bool {
    let name = token.parent();
    name.kind() == NAME && name.parent().is_some_and(|p| p.kind() == COLUMN_DEF)
}

#[cfg(test)]
#[path = "complete_test.rs"]
mod tests;
