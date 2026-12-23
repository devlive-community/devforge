//! The tables and views scripts create, with their columns: what completion, navigation and
//! hover know of a database.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_sql_parser::{Dialect, parse};
use devforge_sql_syntax::kinds::{
    ALTER_TABLE, COLUMN_DEF, CREATE_OBJECT, CREATE_TABLE, DATA_TYPE, NAME, QUOTED_NAME, TABLE_BODY,
    TABLE_REF, WORD,
};
use devforge_sql_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};
use devforge_syntax::NodeOrToken;

use crate::Span;

/// A name as it is written, and what it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// Without quotes.
    pub name: String,
    /// As written.
    pub raw: String,
    pub span: Span,
}

impl Named {
    pub fn of(token: &SyntaxToken) -> Self {
        Self {
            name: unquoted(token.text()),
            raw: token.text().to_string(),
            span: token.text_range().into(),
        }
    }

    /// A database's own `name`, which it quotes with `quote` (none when that is empty).
    pub fn of_database(name: &str, quote: &str) -> Self {
        let raw = match quote.trim() {
            "" => name.to_string(),
            "[" => format!("[{}]", name.replace(']', "]]")),
            quote => format!(
                "{quote}{}{quote}",
                name.replace(quote, &format!("{quote}{quote}"))
            ),
        };
        Self {
            name: name.to_string(),
            raw,
            span: Span { start: 0, end: 0 },
        }
    }

    /// `name` quoted as this one is.
    pub fn quoted_alike(&self, name: &str) -> Self {
        let quote = if self.raw == self.name {
            ""
        } else {
            self.raw.get(..1).unwrap_or("")
        };
        Self::of_database(name, quote)
    }

    /// Databases compare names without quotes in any case.
    pub fn is(&self, name: &str) -> bool {
        let lower = |text: &str| {
            text.chars()
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        self.name.eq_ignore_ascii_case(name)
            || !(self.name.is_ascii() && name.is_ascii()) && lower(&self.name) == lower(name)
    }
}

/// `text` without the quotes around a name.
pub fn unquoted(text: &str) -> String {
    let mut chars = text.chars();
    let close = match chars.next() {
        Some('"') => '"',
        Some('`') => '`',
        Some('[') => ']',
        _ => return text.to_string(),
    };
    let inner = chars.as_str();
    let inner = inner.strip_suffix(close).unwrap_or(inner);
    inner.replace(&format!("{close}{close}"), &close.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: Named,
    /// Its type as written, blanks joined.
    pub ty: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableKind {
    Table,
    View,
    /// Columns an `ALTER TABLE` adds to a table.
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub kind: TableKind,
    pub schema: Option<String>,
    pub name: Named,
    pub columns: Vec<Column>,
}

/// The names of a `NAME` node, the outermost first.
pub fn parts(name: &SyntaxNode) -> Vec<SyntaxToken> {
    name.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| t.kind() == WORD || t.kind() == QUOTED_NAME)
        .collect()
}

pub fn child(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == kind)
}

/// The text of `node`, its white space joined.
pub fn joined(node: &SyntaxNode) -> String {
    let text = node.text().to_string();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn columns(node: &SyntaxNode) -> Vec<Column> {
    node.children()
        .filter(|c| c.kind() == COLUMN_DEF)
        .filter_map(|column| {
            let name = child(&column, NAME)?;
            Some(Column {
                name: Named::of(parts(&name).last()?),
                ty: child(&column, DATA_TYPE).map(|ty| joined(&ty)),
            })
        })
        .collect()
}

/// The tables and views the statement `node` creates or adds columns to.
fn table(node: &SyntaxNode) -> Option<Table> {
    let (kind, name) = match node.kind() {
        CREATE_TABLE => (TableKind::Table, child(node, NAME)?),
        CREATE_OBJECT if creates(node).as_deref() == Some("VIEW") => {
            (TableKind::View, child(node, NAME)?)
        }
        ALTER_TABLE => (TableKind::Added, child(&child(node, TABLE_REF)?, NAME)?),
        _ => return None,
    };
    let names = parts(&name);
    let (last, before) = names.split_last()?;
    let mut found = columns(node);
    if let Some(body) = child(node, TABLE_BODY) {
        found.extend(columns(&body));
    }
    if kind == TableKind::Added && found.is_empty() {
        return None;
    }
    Some(Table {
        kind,
        schema: before.last().map(|t| unquoted(t.text())),
        name: Named::of(last),
        columns: found,
    })
}

/// What a `CREATE` statement creates, in upper case: `VIEW`, `INDEX`…
pub fn creates(node: &SyntaxNode) -> Option<String> {
    node.children_with_tokens()
        .take_while(|c| c.kind() != NAME)
        .filter_map(NodeOrToken::into_token)
        .filter(|t| t.kind() == WORD)
        .map(|t| t.text().to_ascii_uppercase())
        .find(|w| {
            matches!(
                w.as_str(),
                "VIEW"
                    | "INDEX"
                    | "FUNCTION"
                    | "PROCEDURE"
                    | "TRIGGER"
                    | "SEQUENCE"
                    | "TYPE"
                    | "SCHEMA"
                    | "DATABASE"
                    | "EVENT"
                    | "PACKAGE"
                    | "DOMAIN"
                    | "TABLE"
            )
        })
}

/// The tables of the script whose tree is `root`.
pub fn tables(root: &SyntaxNode) -> Vec<Table> {
    root.children().filter_map(|node| table(&node)).collect()
}

/// A script and the tables it creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub path: PathBuf,
    pub tables: Vec<Table>,
}

impl Script {
    /// Reads the script at `path`, whose text is `text`.
    pub fn read(path: &Path, text: &str, dialect: Option<Dialect>) -> Self {
        let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
        Self {
            path: path.to_path_buf(),
            tables: tables(&parse(text, dialect).syntax()),
        }
    }
}

/// The scripts of a project, or what a database holds.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub scripts: Vec<Arc<Script>>,
    /// The schema a connection is in: tables of others are named with theirs. `None` where
    /// names say nothing of schemas, as for scripts.
    pub home: Option<String>,
}

impl Catalog {
    /// What a connection in the schema `home` sees.
    pub fn of_database(tables: Vec<Table>, home: &str) -> Self {
        let script = Script {
            path: PathBuf::new(),
            tables,
        };
        Self {
            scripts: vec![Arc::new(script)],
            home: Some(home.to_string()),
        }
    }

    /// The schema to name `table` with, when it is not the connection's.
    pub fn elsewhere<'a>(&self, table: &'a Table) -> Option<&'a str> {
        let home = self.home.as_ref()?;
        table
            .schema
            .as_deref()
            .filter(|s| !s.eq_ignore_ascii_case(home))
    }

    fn all(&self) -> impl Iterator<Item = (&Path, &Table)> {
        self.scripts
            .iter()
            .flat_map(|s| s.tables.iter().map(|t| (s.path.as_path(), t)))
    }

    /// What creates table `name`, or adds columns to it. The schema counts only where both
    /// say one.
    pub fn named<'a>(
        &'a self,
        schema: Option<&'a str>,
        name: &'a str,
    ) -> impl Iterator<Item = (&'a Path, &'a Table)> {
        self.all().filter(move |(_, t)| {
            t.name.is(name)
                && match (&t.schema, schema) {
                    (Some(own), Some(asked)) => own.eq_ignore_ascii_case(asked),
                    (Some(_), None) => self.elsewhere(t).is_none(),
                    _ => true,
                }
        })
    }

    /// Every table and view once, by name; those of `schema` only when one is given.
    pub fn tables(&self, schema: Option<&str>) -> Vec<&Table> {
        let mut found: Vec<&Table> = self
            .all()
            .map(|(_, t)| t)
            .filter(|t| t.kind != TableKind::Added)
            .filter(|t| {
                schema.is_none_or(|s| t.schema.as_ref().is_some_and(|o| o.eq_ignore_ascii_case(s)))
            })
            .collect();
        // The connection's own schema first.
        found.sort_by_key(|t| (self.elsewhere(t), t.name.name.to_lowercase()));
        found.dedup_by(|a, b| self.elsewhere(a) == self.elsewhere(b) && a.name.is(&b.name.name));
        found
    }

    /// The columns of table `name`, each once, with the script that names it first.
    pub fn columns<'a>(
        &'a self,
        schema: Option<&'a str>,
        name: &'a str,
    ) -> Vec<(&'a Path, &'a Column)> {
        let mut found: Vec<(&Path, &Column)> = Vec::new();
        for (path, table) in self.named(schema, name) {
            for column in &table.columns {
                if !found.iter().any(|(_, c)| c.name.is(&column.name.name)) {
                    found.push((path, column));
                }
            }
        }
        found
    }
}
