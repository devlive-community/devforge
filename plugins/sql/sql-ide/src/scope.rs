//! The tables a place in a query can name columns of.

use std::path::{Path, PathBuf};

use devforge_sql_syntax::kinds::{
    ALIAS, ALTER_TABLE, COMMA, CREATE_OBJECT, CREATE_TABLE, CTE, NAME, OTHER_STATEMENT, PARENS,
    SUBQUERY, TABLE_REF, WORD,
};
use devforge_sql_syntax::{SyntaxNode, SyntaxToken};
use devforge_syntax::NodeOrToken;

use crate::schema::{Catalog, Column, Named, child, parts, unquoted};

/// A table as a query names it.
#[derive(Debug, Clone)]
pub struct Source {
    /// Its alias, or its own name.
    pub name: Named,
    /// Whether that is an alias.
    pub aliased: bool,
    /// Its columns, each with the script that names it; none for the one being read.
    pub columns: Vec<(Option<PathBuf>, Column)>,
}

/// Whether the tables named in `node` are its own.
fn is_scope(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SUBQUERY | OTHER_STATEMENT | CREATE_TABLE | CREATE_OBJECT | ALTER_TABLE
    )
}

/// The queries around `token`, the innermost first.
fn scopes(token: &SyntaxToken) -> Vec<SyntaxNode> {
    token.parent().ancestors().filter(is_scope).collect()
}

/// The nodes of a kind that belong to the query `scope`, not to one inside it.
fn own(scope: &SyntaxNode, kind: devforge_sql_syntax::SyntaxKind) -> Vec<SyntaxNode> {
    let mut found = Vec::new();
    let mut pending: Vec<SyntaxNode> = scope.children().collect();
    pending.reverse();
    while let Some(node) = pending.pop() {
        let is = node.kind() == kind;
        if !is_scope(&node) {
            let mut children: Vec<SyntaxNode> = node.children().collect();
            children.reverse();
            pending.extend(children);
        }
        if is {
            found.push(node);
        }
    }
    found
}

/// The named query `name` that can be used at `token`.
pub fn cte(token: &SyntaxToken, name: &str) -> Option<SyntaxNode> {
    ctes(token)
        .into_iter()
        .find(|c| cte_name(c).is_some_and(|n| n.is(name)))
}

/// The named queries that can be used at `token`, the nearest first.
pub fn ctes(token: &SyntaxToken) -> Vec<SyntaxNode> {
    scopes(token).iter().flat_map(|s| own(s, CTE)).collect()
}

pub fn cte_name(cte: &SyntaxNode) -> Option<Named> {
    Some(Named::of(parts(&child(cte, NAME)?).last()?))
}

/// The columns a query between brackets gives, as far as its list names them: `a`, `t.b`, and
/// `… AS c`.
fn query_columns(query: &SyntaxNode) -> Vec<Column> {
    let mut found = Vec::new();
    let mut last: Option<Named> = None;
    let mut selecting = false;
    for element in query.children_with_tokens() {
        match element {
            NodeOrToken::Token(token) if token.kind() == WORD => {
                let word = token.text().to_ascii_uppercase();
                match word.as_str() {
                    "SELECT" => selecting = true,
                    "FROM" | "UNION" | "WHERE" if selecting => break,
                    "AS" | "DISTINCT" => {}
                    _ => last = None,
                }
            }
            NodeOrToken::Token(token) if token.kind() == COMMA => {
                found.extend(last.take().filter(|_| selecting));
            }
            NodeOrToken::Token(token)
                if token.text().trim().is_empty() || token.text().starts_with(['-', '/']) => {}
            NodeOrToken::Node(node) if node.kind() == NAME => {
                last = parts(&node).last().map(Named::of);
            }
            _ => last = None,
        }
    }
    found.extend(last.filter(|_| selecting));
    found
        .into_iter()
        .map(|name| Column { name, ty: None })
        .collect()
}

fn cte_columns(cte: &SyntaxNode) -> Vec<Column> {
    if let Some(list) = child(cte, PARENS) {
        return list
            .children()
            .filter(|c| c.kind() == NAME)
            .filter_map(|c| parts(&c).last().map(Named::of))
            .map(|name| Column { name, ty: None })
            .collect();
    }
    child(cte, SUBQUERY)
        .map(|q| query_columns(&q))
        .unwrap_or_default()
}

fn here(columns: Vec<Column>) -> Vec<(Option<PathBuf>, Column)> {
    columns.into_iter().map(|c| (None, c)).collect()
}

/// The tables named by the queries around `token`, the nearest first.
pub fn sources(token: &SyntaxToken, catalog: &Catalog) -> Vec<Source> {
    let of_table = |schema: Option<&str>, name: &str| -> Vec<(Option<PathBuf>, Column)> {
        catalog
            .columns(schema, name)
            .into_iter()
            .map(|(path, column): (&Path, &Column)| (Some(path.to_path_buf()), column.clone()))
            .collect()
    };
    let mut found = Vec::new();
    for scope in scopes(token) {
        if scope.kind() == CREATE_TABLE
            && let Some(names) = child(&scope, NAME).map(|n| parts(&n))
            && let Some(last) = names.last()
        {
            let name = Named::of(last);
            let columns = of_table(None, &name.name);
            found.push(Source {
                name,
                aliased: false,
                columns,
            });
        }
        for table in own(&scope, TABLE_REF) {
            let alias = child(&table, ALIAS)
                .and_then(|a| child(&a, NAME))
                .and_then(|n| parts(&n).last().map(Named::of));
            let own_name = child(&table, NAME).map(|n| parts(&n));
            let columns = match (&own_name, child(&table, SUBQUERY)) {
                (_, Some(query)) => here(query_columns(&query)),
                (Some(names), None) => {
                    let Some((last, before)) = names.split_last() else {
                        continue;
                    };
                    let name = unquoted(last.text());
                    let schema = before.last().map(|t| unquoted(t.text()));
                    match cte(token, &name).filter(|_| schema.is_none()) {
                        Some(cte) => here(cte_columns(&cte)),
                        None => of_table(schema.as_deref(), &name),
                    }
                }
                _ => Vec::new(),
            };
            let aliased = alias.is_some();
            let Some(name) =
                alias.or_else(|| own_name.and_then(|names| names.last().map(Named::of)))
            else {
                continue;
            };
            found.push(Source {
                name,
                aliased,
                columns,
            });
        }
    }
    found
}
