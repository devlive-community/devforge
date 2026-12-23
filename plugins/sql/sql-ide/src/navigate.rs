//! Where tables and columns are created, and what they are.

use std::path::PathBuf;

use devforge_sql_parser::parse;
use devforge_sql_syntax::kinds::{
    ALIAS, ALTER_TABLE, COLUMN_DEF, CREATE_OBJECT, CREATE_TABLE, CTE, L_PAREN, NAME, NUMBER,
    PARENS, QUOTED_NAME, R_PAREN, TABLE_CONSTRAINT, TABLE_REF, WHITESPACE, WORD,
};
use devforge_sql_syntax::{SyntaxNode, SyntaxToken};
use devforge_syntax::NodeOrToken;

use crate::schema::{Catalog, Named, child, creates, parts, unquoted};
use crate::scope::{
    Held, Output, Source, beside, cte, cte_name, is_word, of_table, outputs, query_at, scopes,
    source, sources,
};
use crate::{Dialect, Span};

/// A name's declaration; no path for the script being read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: Option<PathBuf>,
    pub span: Span,
}

/// What a name stands for.
pub enum Meaning {
    Table {
        schema: Option<String>,
        name: String,
    },
    /// Something the script itself names: an alias, a query of `WITH`, or a value of a
    /// query's list.
    Here(Span),
    Column {
        /// The table as the query calls it.
        table: String,
        held: Held,
    },
}

/// Whether the brackets `list` hold nothing but a number, such as the length in an index.
fn is_length(list: &SyntaxNode) -> bool {
    list.children_with_tokens()
        .all(|e| matches!(e.kind(), L_PAREN | R_PAREN | NUMBER | WHITESPACE))
}

/// The name at byte `offset`, its place among the names around its dots, and those.
pub fn name_at(
    text: &str,
    dialect: Dialect,
    offset: usize,
) -> Option<(SyntaxToken, Vec<SyntaxToken>)> {
    let root = parse(text, dialect).syntax();
    let at = root.token_at_offset(u32::try_from(offset).ok()?.into());
    let named = |t: &SyntaxToken| {
        (t.kind() == WORD || t.kind() == QUOTED_NAME) && t.parent().kind() == NAME
    };
    let token = at
        .clone()
        .right_biased()
        .filter(named)
        .or_else(|| at.left_biased().filter(named))?;
    let parts = parts(&token.parent());
    Some((token, parts))
}

/// What the name `token`, one of `parts`, stands for.
pub fn meaning(token: &SyntaxToken, parts: &[SyntaxToken], catalog: &Catalog) -> Option<Meaning> {
    let index = parts.iter().position(|t| t == token)?;
    let name = unquoted(token.text());
    let before = index.checked_sub(1).map(|at| unquoted(parts[at].text()));
    let last = index + 1 == parts.len();
    let here = || Meaning::Here(token.text_range().into());
    let table = |before: Option<String>| Meaning::Table {
        schema: before,
        name: name.clone(),
    };
    let node = token.parent();
    let around = node.parent()?;
    match around.kind() {
        TABLE_REF => {
            if !last {
                return None;
            }
            if before.is_none()
                && let Some(query) = cte(&node, &name, catalog).and_then(|c| cte_name(&c))
            {
                return Some(Meaning::Here(query.span));
            }
            return Some(table(before));
        }
        ALIAS | CTE => return Some(here()),
        PARENS if around.parent().is_some_and(|p| p.kind() == CTE) => return Some(here()),
        CREATE_TABLE | CREATE_OBJECT if child(&around, NAME).as_ref() == Some(&node) => {
            let holds =
                around.kind() == CREATE_TABLE || creates(&around).as_deref() == Some("VIEW");
            return (holds && last).then(|| table(before));
        }
        // What a key or constraint is called.
        TABLE_CONSTRAINT => return None,
        _ => {}
    }
    let column = |s: &Source| {
        let held = s.columns.iter().find(|h| h.column.name.is(&name))?;
        Some(Meaning::Column {
            table: s.name.name.clone(),
            held: held.clone(),
        })
    };
    if around.kind() == COLUMN_DEF {
        let statement = around
            .ancestors()
            .find(|n| matches!(n.kind(), CREATE_TABLE | ALTER_TABLE))?;
        let named = if statement.kind() == CREATE_TABLE {
            statement
        } else {
            child(&statement, TABLE_REF)?
        };
        let names = crate::schema::parts(&child(&named, NAME)?);
        let (of, schema) = names.split_last()?;
        let schema = schema.last().map(|t| unquoted(t.text()));
        let of = unquoted(of.text());
        let held = of_table(schema.as_deref(), &of, catalog)
            .into_iter()
            .find(|h| h.column.name.is(&name))?;
        return Some(Meaning::Column { table: of, held });
    }
    if last
        && let Some(NodeOrToken::Node(list)) = beside(&node, true)
        && list.kind() == PARENS
        && !is_length(&list)
    {
        // A function.
        return None;
    }
    // `INSERT INTO t (a)`, `REFERENCES t (a)`, `INDEX i ON t (a)`: the columns are `t`'s.
    let listed = node
        .ancestors()
        .skip(1)
        .find_map(|n| (n.kind() == PARENS).then(|| beside(&n, false)).flatten());
    if let Some(NodeOrToken::Node(of)) = listed
        && of.kind() == TABLE_REF
        && child(&of, ALIAS).is_none()
        && parts.len() == 1
    {
        return column(&source(&of, catalog, 0, 0)?);
    }
    let sources = sources(token, catalog);
    let called = |name: &str| sources.iter().find(|s| s.name.is(name));
    if !last {
        // `t.` before a column.
        let source = called(&name).filter(|_| index + 2 == parts.len())?;
        return Some(if source.aliased {
            Meaning::Here(source.name.span)
        } else if before.is_none()
            && let Some(query) = cte(&node, &name, catalog).and_then(|c| cte_name(&c))
        {
            Meaning::Here(query.span)
        } else {
            table(before)
        });
    }
    if let Some(qualifier) = before {
        if let Some(source) = called(&qualifier) {
            return column(source);
        }
        // The row a trigger is for.
        if !["NEW", "OLD"]
            .iter()
            .any(|w| qualifier.eq_ignore_ascii_case(w))
        {
            return None;
        }
        let trigger = node
            .ancestors()
            .find(|n| n.kind() == CREATE_OBJECT && creates(n).as_deref() == Some("TRIGGER"))?;
        return column(&source(&child(&trigger, TABLE_REF)?, catalog, 0, 0)?);
    }
    // What the list of the query around gives a name, which `ORDER BY` sorts by first.
    let at = usize::from(token.text_range().start());
    let query = scopes(&node)
        .first()
        .filter(|scope| **scope == around)
        .map(|scope| query_at(scope, at))
        .unwrap_or_default();
    let new: Vec<Named> = outputs(&query)
        .into_iter()
        .filter_map(|o| match o {
            Output::One { name: given, new } if new && given.is(&name) => Some(given),
            _ => None,
        })
        .collect();
    let own = Span::from(token.text_range());
    if new.iter().any(|n| n.span == own) {
        return Some(here());
    }
    let sorts = query
        .iter()
        .take_while(|e| usize::from(e.text_range().start()) < at)
        .any(|e| is_word(e, "ORDER"));
    let given = new.first().map(|n| Meaning::Here(n.span));
    if sorts && given.is_some() {
        return given;
    }
    // A table whose columns are not known may have this one: what is further out is not it.
    let mut unknown = None;
    for source in &sources {
        if unknown.is_some_and(|depth| source.depth > depth) {
            break;
        }
        if let Some(found) = column(source) {
            return Some(found);
        }
        if source.columns.is_empty() {
            unknown = unknown.or(Some(source.depth));
        }
    }
    given.or_else(|| {
        let source = called(&name)?;
        Some(if source.aliased {
            Meaning::Here(source.name.span)
        } else {
            table(None)
        })
    })
}

/// Where what is at byte `offset` of `text` is declared.
pub fn define(
    text: &str,
    dialect: Option<Dialect>,
    offset: usize,
    catalog: &Catalog,
) -> Vec<Target> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let Some((token, parts)) = name_at(text, dialect, offset) else {
        return Vec::new();
    };
    // A declaration leads nowhere.
    let around = token.parent().parent().map(|p| p.kind());
    if around.is_some_and(|kind| matches!(kind, ALIAS | COLUMN_DEF)) {
        return Vec::new();
    }
    match meaning(&token, &parts, catalog) {
        Some(Meaning::Here(span)) if span == token.text_range().into() => Vec::new(),
        Some(Meaning::Here(span)) => vec![Target { path: None, span }],
        Some(Meaning::Column { held, .. }) => vec![Target {
            path: held.of.map(|(_, _, path)| path),
            span: held.column.name.span,
        }],
        Some(Meaning::Table { schema, name }) => {
            let mut found: Vec<_> = catalog.named(schema.as_deref(), &name).collect();
            if found.iter().any(|(_, t)| t.kind != crate::TableKind::Added) {
                found.retain(|(_, t)| t.kind != crate::TableKind::Added);
            }
            found
                .into_iter()
                .map(|(path, table)| Target {
                    path: Some(path.to_path_buf()),
                    span: table.name.span,
                })
                .collect()
        }
        None => Vec::new(),
    }
}

/// What to show about what is at byte `offset` of `text`, as Markdown, and where that is.
pub fn hover(
    text: &str,
    dialect: Option<Dialect>,
    offset: usize,
    catalog: &Catalog,
) -> Option<(String, Span)> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let (token, parts) = name_at(text, dialect, offset)?;
    let shown = match meaning(&token, &parts, catalog)? {
        Meaning::Here(_) => return None,
        Meaning::Column { table, held } => format!(
            "{table}.{}{}",
            held.column.name.name,
            held.column
                .ty
                .map(|ty| format!(" {ty}"))
                .unwrap_or_default()
        ),
        Meaning::Table { schema, name } => {
            catalog.named(schema.as_deref(), &name).next()?;
            let columns = catalog.columns(schema.as_deref(), &name);
            let lines: Vec<String> = columns
                .iter()
                .map(|(_, c)| {
                    let ty = c.ty.as_ref().map(|ty| format!(" {ty}")).unwrap_or_default();
                    format!("  {}{ty}", c.name.name)
                })
                .collect();
            if lines.is_empty() {
                name
            } else {
                format!("{name} (\n{}\n)", lines.join(",\n"))
            }
        }
    };
    Some((format!("```sql\n{shown}\n```"), token.text_range().into()))
}

#[cfg(test)]
#[path = "navigate_test.rs"]
mod tests;
