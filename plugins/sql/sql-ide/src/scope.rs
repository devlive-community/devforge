//! The tables a place in a query can name columns of.

use std::path::PathBuf;

use devforge_sql_syntax::kinds::{
    ALIAS, ALTER_TABLE, COMMA, COMMENT, CREATE_OBJECT, CREATE_TABLE, CTE, DOT, NAME, NUMBER,
    OTHER_STATEMENT, PARENS, SEMICOLON, STRING, SUBQUERY, TABLE_REF, WHITESPACE, WORD,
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
    /// How many queries out from the place asked about it is named.
    pub depth: usize,
    pub columns: Vec<Held>,
}

/// A column of a source.
#[derive(Debug, Clone)]
pub struct Held {
    pub column: Column,
    /// The table it is of, with the schema when that is written, and the script that names it;
    /// none for what a query of the script being read gives a name.
    pub of: Option<(Option<String>, String, PathBuf)>,
}

/// How deep `SELECT *` is followed into the queries it reads.
const LEVELS: usize = 8;
/// Words between two queries that are one statement.
const BETWEEN: &[&str] = &["EXCEPT", "INTERSECT", "MINUS", "UNION"];

/// Whether the tables named in `node` are its own.
fn is_scope(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SUBQUERY | OTHER_STATEMENT | CREATE_TABLE | CREATE_OBJECT | ALTER_TABLE
    )
}

/// The queries around `node`, the innermost first.
pub fn scopes(node: &SyntaxNode) -> Vec<SyntaxNode> {
    node.ancestors().filter(is_scope).collect()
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

/// The element before or after a node that is not white space or a comment.
pub fn beside(node: &SyntaxNode, after: bool) -> Option<NodeOrToken<SyntaxNode, SyntaxToken>> {
    let next = |e: &NodeOrToken<SyntaxNode, SyntaxToken>| {
        if after {
            e.next_sibling_or_token()
        } else {
            e.prev_sibling_or_token()
        }
    };
    let mut found = next(&NodeOrToken::Node(node.clone()));
    while let Some(element) = &found {
        if !matches!(element.kind(), WHITESPACE | COMMENT) {
            break;
        }
        found = next(element);
    }
    found
}

/// Whether `element` is SQL's own word `word`.
pub fn is_word(element: &NodeOrToken<SyntaxNode, SyntaxToken>, word: &str) -> bool {
    matches!(element, NodeOrToken::Token(t) if t.kind() == WORD && t.text().eq_ignore_ascii_case(word))
}

/// The words, signs and nodes of `scope` that are of one query with the byte `at`: up to a
/// `UNION` or `;` on either side.
pub fn query_at(scope: &SyntaxNode, at: usize) -> Vec<NodeOrToken<SyntaxNode, SyntaxToken>> {
    let mut found = Vec::new();
    for element in scope.children_with_tokens() {
        if matches!(element.kind(), WHITESPACE | COMMENT) {
            continue;
        }
        if element.kind() == SEMICOLON || BETWEEN.iter().any(|w| is_word(&element, w)) {
            if usize::from(element.text_range().start()) >= at {
                break;
            }
            found.clear();
        } else {
            found.push(element);
        }
    }
    found
}

/// The named query `name` that can be used in `node`. One inside itself is the table it is
/// named like, if there is one, unless it says it is `RECURSIVE`.
pub fn cte(node: &SyntaxNode, name: &str, catalog: &Catalog) -> Option<SyntaxNode> {
    ctes(node).into_iter().find(|c| {
        cte_name(c).is_some_and(|n| n.is(name))
            && !(node.ancestors().any(|a| a == *c)
                && catalog.named(None, name).next().is_some()
                && !c
                    .parent()
                    .is_some_and(|p| p.children_with_tokens().any(|e| is_word(&e, "RECURSIVE"))))
    })
}

/// The named queries that can be used in `node`, the nearest first.
pub fn ctes(node: &SyntaxNode) -> Vec<SyntaxNode> {
    scopes(node).iter().flat_map(|s| own(s, CTE)).collect()
}

pub fn cte_name(cte: &SyntaxNode) -> Option<Named> {
    Some(Named::of(parts(&child(cte, NAME)?).last()?))
}

/// What a query's list gives a name.
#[derive(Debug, Clone)]
pub enum Output {
    /// `*`, or `t.*` with the `t`.
    All(Option<String>),
    /// `a` and `t.a`, or with `new` the name after a value: `… AS a`.
    One { name: Named, new: bool },
}

/// What the list of the query with the elements `query` names.
pub fn outputs(query: &[NodeOrToken<SyntaxNode, SyntaxToken>]) -> Vec<Output> {
    /// What came before in the item.
    #[derive(Clone, Copy, PartialEq)]
    enum Before {
        Nothing,
        /// `DISTINCT ON`, `TOP`: what follows is still not the item.
        Word,
        /// Something a name can be given to.
        Value,
        Other,
    }
    const ENDS: &[&str] = &[
        "FROM", "WHERE", "INTO", "GROUP", "HAVING", "ORDER", "LIMIT", "OFFSET", "FETCH", "WINDOW",
        "FOR",
    ];
    let mut found = Vec::new();
    let mut last = None;
    let mut before = Before::Nothing;
    let mut qualifier = None;
    let from = query.iter().position(|e| is_word(e, "SELECT"));
    for element in query.iter().skip(from.map_or(query.len(), |at| at + 1)) {
        match element {
            e if ENDS.iter().any(|w| is_word(e, w)) => break,
            e if ["DISTINCT", "ALL"].iter().any(|w| is_word(e, w)) => {}
            e if is_word(e, "ON") && before == Before::Nothing => before = Before::Word,
            e if is_word(e, "AS") => before = Before::Value,
            e if ["END", "NULL", "TRUE", "FALSE"]
                .iter()
                .any(|w| is_word(e, w)) =>
            {
                (last, before) = (None, Before::Value);
            }
            e if e.kind() == COMMA => {
                found.extend(last.take());
                before = Before::Nothing;
            }
            NodeOrToken::Token(token) if token.text() == "*" => {
                if before == Before::Nothing || qualifier.is_some() {
                    found.push(Output::All(qualifier.take()));
                }
                (last, before) = (None, Before::Other);
            }
            NodeOrToken::Node(node) if node.kind() == NAME => {
                let names = parts(node);
                let named = names.last().map(Named::of);
                let dotted = node.last_token().is_some_and(|t| t.kind() == DOT);
                if dotted {
                    qualifier = named.map(|n| n.name);
                    (last, before) = (None, Before::Other);
                    continue;
                }
                if before == Before::Nothing && named.as_ref().is_some_and(|n| n.is("TOP")) {
                    before = Before::Word;
                    continue;
                }
                last = named
                    .filter(|_| before != Before::Other)
                    .map(|name| Output::One {
                        name,
                        new: before == Before::Value,
                    });
                before = Before::Value;
            }
            e if matches!(e.kind(), PARENS | SUBQUERY | NUMBER | STRING) => {
                last = None;
                before = if before == Before::Word {
                    Before::Nothing
                } else {
                    Before::Value
                };
            }
            _ => (last, before) = (None, Before::Other),
        }
    }
    found.extend(last);
    found
}

/// The columns the query between brackets `query` gives, as far as its list names them.
fn query_columns(query: &SyntaxNode, catalog: &Catalog, levels: usize) -> Vec<Held> {
    let Some(first) = query
        .children_with_tokens()
        .find(|e| is_word(e, "SELECT"))
        .map(|e| usize::from(e.text_range().start()))
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for output in outputs(&query_at(query, first)) {
        match output {
            Output::One { name, .. } => found.push(Held {
                column: Column { name, ty: None },
                of: None,
            }),
            Output::All(qualifier) if levels > 0 => {
                for source in of_scope(query, first, catalog, 0, levels - 1) {
                    if qualifier.as_ref().is_none_or(|q| source.name.is(q)) {
                        found.extend(source.columns);
                    }
                }
            }
            Output::All(_) => {}
        }
    }
    found
}

fn cte_columns(cte: &SyntaxNode, catalog: &Catalog, levels: usize) -> Vec<Held> {
    if let Some(list) = child(cte, PARENS) {
        return list
            .children()
            .filter(|c| c.kind() == NAME)
            .filter_map(|c| parts(&c).last().map(Named::of))
            .map(|name| Held {
                column: Column { name, ty: None },
                of: None,
            })
            .collect();
    }
    child(cte, SUBQUERY)
        .map(|q| query_columns(&q, catalog, levels))
        .unwrap_or_default()
}

/// The columns of the table `name`.
pub fn of_table(schema: Option<&str>, name: &str, catalog: &Catalog) -> Vec<Held> {
    catalog
        .columns(schema, name)
        .into_iter()
        .map(|(path, column)| Held {
            column: column.clone(),
            of: Some((
                schema.map(str::to_string),
                name.to_string(),
                path.to_path_buf(),
            )),
        })
        .collect()
}

/// The table the reference `table` names, as those around know it.
pub fn source(
    table: &SyntaxNode,
    catalog: &Catalog,
    depth: usize,
    levels: usize,
) -> Option<Source> {
    let alias = child(table, ALIAS)
        .and_then(|a| child(&a, NAME))
        .and_then(|n| parts(&n).last().map(Named::of));
    let own_name = child(table, NAME).map(|n| parts(&n));
    let columns = match (&own_name, child(table, SUBQUERY)) {
        (_, Some(query)) => query_columns(&query, catalog, levels),
        (Some(names), None) => {
            let (last, before) = names.split_last()?;
            let name = unquoted(last.text());
            let schema = before.last().map(|t| unquoted(t.text()));
            match cte(table, &name, catalog).filter(|_| schema.is_none()) {
                Some(cte) => match levels {
                    0 => Vec::new(),
                    _ => cte_columns(&cte, catalog, levels - 1),
                },
                None => of_table(schema.as_deref(), &name, catalog),
            }
        }
        _ => Vec::new(),
    };
    Some(Source {
        aliased: alias.is_some(),
        name: alias.or_else(|| own_name.and_then(|names| names.last().map(Named::of)))?,
        depth,
        columns,
    })
}

/// The tables the query of `scope` at byte `at` names.
fn of_scope(
    scope: &SyntaxNode,
    at: usize,
    catalog: &Catalog,
    depth: usize,
    levels: usize,
) -> Vec<Source> {
    let mut found = Vec::new();
    if scope.kind() == CREATE_TABLE
        && let Some(names) = child(scope, NAME).map(|n| parts(&n))
        && let Some((last, before)) = names.split_last()
    {
        let name = Named::of(last);
        let schema = before.last().map(|t| unquoted(t.text()));
        found.push(Source {
            columns: of_table(schema.as_deref(), &name.name, catalog),
            name,
            aliased: false,
            depth,
        });
    }
    let query = query_at(scope, at);
    // The query of `INSERT INTO t SELECT …` does not see `t`; what is done on a conflict does.
    let mut inserted = None;
    let mut selects = false;
    for element in &query {
        if usize::from(element.text_range().start()) > at {
            break;
        }
        match element {
            NodeOrToken::Node(node) if node.kind() == TABLE_REF => {
                if beside(node, false).is_some_and(|e| is_word(&e, "INTO")) {
                    inserted = Some(node.clone());
                }
            }
            NodeOrToken::Node(node) if node.kind() == NAME => {
                let text = node.text().to_string();
                if ["CONFLICT", "DUPLICATE"]
                    .iter()
                    .any(|w| text.eq_ignore_ascii_case(w))
                {
                    selects = false;
                }
            }
            e if is_word(e, "SELECT") => selects = inserted.is_some(),
            _ => {}
        }
    }
    let (Some(first), Some(last)) = (query.first(), query.last()) else {
        return found;
    };
    let range = first.text_range().cover(last.text_range());
    for table in own(scope, TABLE_REF) {
        if range.contains_range(table.text_range())
            && !(selects && inserted.as_ref() == Some(&table))
        {
            found.extend(source(&table, catalog, depth, levels));
        }
    }
    found
}

/// The tables named by the queries around `token`, the nearest first.
pub fn sources(token: &SyntaxToken, catalog: &Catalog) -> Vec<Source> {
    let at = usize::from(token.text_range().start());
    scopes(&token.parent())
        .iter()
        .enumerate()
        .flat_map(|(depth, scope)| of_scope(scope, at, catalog, depth, LEVELS))
        .collect()
}
