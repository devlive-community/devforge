//! Where tables and columns are created, and what they are.

use std::path::PathBuf;

use devforge_sql_parser::parse;
use devforge_sql_syntax::SyntaxToken;
use devforge_sql_syntax::kinds::{ALIAS, COLUMN_DEF, NAME, QUOTED_NAME, TABLE_REF, WORD};

use crate::schema::{Catalog, Column, parts, unquoted};
use crate::scope::{cte, cte_name, sources};
use crate::{Dialect, Span};

/// A name's declaration; no path for the script being read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: Option<PathBuf>,
    pub span: Span,
}

/// What a name stands for.
enum Meaning {
    Table {
        schema: Option<String>,
        name: String,
    },
    /// Something the script itself names: an alias or a query of `WITH`.
    Here(Span),
    Column {
        table: String,
        path: Option<PathBuf>,
        column: Column,
    },
}

/// The name at byte `offset`, its place among the names around its dots, and those.
fn name_at(text: &str, dialect: Dialect, offset: usize) -> Option<(SyntaxToken, Vec<SyntaxToken>)> {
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

fn meaning(token: &SyntaxToken, parts: &[SyntaxToken], catalog: &Catalog) -> Option<Meaning> {
    let index = parts.iter().position(|t| t == token)?;
    let name = unquoted(token.text());
    let before = index.checked_sub(1).map(|at| unquoted(parts[at].text()));
    match token.parent().parent().map(|p| p.kind()) {
        Some(TABLE_REF) => {
            if index + 1 < parts.len() {
                return None;
            }
            if before.is_none()
                && let Some(query) = cte(token, &name).and_then(|c| cte_name(&c))
            {
                return Some(Meaning::Here(query.span));
            }
            return Some(Meaning::Table {
                schema: before,
                name,
            });
        }
        Some(ALIAS | COLUMN_DEF) => return None,
        _ => {}
    }
    let sources = sources(token, catalog);
    let source = |name: &str| sources.iter().find(|s| s.name.is(name));
    let column = |s: &crate::scope::Source| {
        let (path, column) = s.columns.iter().find(|(_, c)| c.name.is(&name))?;
        Some(Meaning::Column {
            table: s.name.name.clone(),
            path: path.clone(),
            column: column.clone(),
        })
    };
    if let Some(qualifier) = before {
        return column(source(&qualifier)?);
    }
    // `t.` before a column, or a column alone.
    if parts.len() == 1
        && let Some(found) = sources.iter().find_map(column)
    {
        return Some(found);
    }
    let source = source(&name)?;
    Some(if source.aliased {
        Meaning::Here(source.name.span)
    } else {
        Meaning::Table { schema: None, name }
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
    match meaning(&token, &parts, catalog) {
        Some(Meaning::Here(span)) => vec![Target { path: None, span }],
        Some(Meaning::Column { path, column, .. }) => vec![Target {
            path,
            span: column.name.span,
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
        Meaning::Column { table, column, .. } => format!(
            "{table}.{}{}",
            column.name.name,
            column.ty.map(|ty| format!(" {ty}")).unwrap_or_default()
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
