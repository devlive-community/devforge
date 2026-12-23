//! Where a table, a column or an alias is named, and what naming it anew takes.

use devforge_sql_parser::{is_reserved, parse};
use devforge_sql_syntax::kinds::{COMMENT, NAME, PARENS, QUOTED_NAME, WORD};
use devforge_sql_syntax::{SyntaxNode, SyntaxToken};
use devforge_syntax::NodeOrToken;

use crate::navigate::{Meaning, meaning, name_at};
use crate::schema::{Catalog, Named, parts};
use crate::scope::{beside, cte_name, ctes, is_word, sources};
use crate::{Dialect, Span};

/// What a name stands for, the same wherever it is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Symbol {
    Table {
        schema: Option<String>,
        name: String,
    },
    Column {
        schema: Option<String>,
        table: String,
        name: String,
    },
    /// An alias, a query of `WITH` or a value of a query's list, named at `span` of its script.
    Here { name: String, span: Span },
}

/// One place that names a symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub name: Named,
    /// `JOIN … USING (name)`: another table's column is named there too.
    pub shared: bool,
}

/// How far a column is followed through the queries it is read by.
const LEVELS: usize = 16;

impl Symbol {
    pub fn name(&self) -> &str {
        match self {
            Self::Table { name, .. } | Self::Column { name, .. } | Self::Here { name, .. } => name,
        }
    }

    fn is(&self, other: &Self) -> bool {
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let schemas = |a: &Option<String>, b: &Option<String>| match (a, b) {
            (Some(a), Some(b)) => same(a, b),
            _ => true,
        };
        match (self, other) {
            (Self::Table { schema: a, name: n }, Self::Table { schema: b, name: m }) => {
                schemas(a, b) && same(n, m)
            }
            (
                Self::Column {
                    schema: a,
                    table: t,
                    name: n,
                },
                Self::Column {
                    schema: b,
                    table: u,
                    name: m,
                },
            ) => schemas(a, b) && same(t, u) && same(n, m),
            (Self::Here { span: a, .. }, Self::Here { span: b, .. }) => a == b,
            _ => false,
        }
    }
}

fn token_at(root: &SyntaxNode, span: Span) -> Option<SyntaxToken> {
    root.token_at_offset(u32::try_from(span.start).ok()?.into())
        .right_biased()
        .filter(|t| Span::from(t.text_range()) == span)
}

/// What `token` stands for. A column that a query passes on is still its table's.
fn resolve(
    root: &SyntaxNode,
    token: &SyntaxToken,
    catalog: &Catalog,
    levels: usize,
) -> Option<Symbol> {
    let here = |span: Span| {
        Some(Symbol::Here {
            name: Named::of(&token_at(root, span)?).name,
            span,
        })
    };
    match meaning(token, &parts(&token.parent()), catalog)? {
        Meaning::Table { schema, name } => Some(Symbol::Table { schema, name }),
        Meaning::Here(span) => here(span),
        Meaning::Column { held, .. } => {
            let name = held.column.name;
            if let Some((schema, table, _)) = held.of {
                return Some(Symbol::Column {
                    schema,
                    table,
                    name: name.name,
                });
            }
            let given = token_at(root, name.span)?;
            if levels > 0
                && given != *token
                && let Some(found) = resolve(root, &given, catalog, levels - 1)
            {
                return Some(found);
            }
            here(name.span)
        }
    }
}

/// What is named at byte `offset` of `text`, and the name there.
pub fn symbol(
    text: &str,
    dialect: Option<Dialect>,
    offset: usize,
    catalog: &Catalog,
) -> Option<(Symbol, Named)> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let (token, _) = name_at(text, dialect, offset)?;
    let root = token.parent().ancestors().last()?;
    Some((resolve(&root, &token, catalog, LEVELS)?, Named::of(&token)))
}

/// Where the script `text` names `symbol`, its declarations among them. One that is
/// [`Symbol::Here`] is asked for only in its own script.
pub fn usages(
    text: &str,
    dialect: Option<Dialect>,
    symbol: &Symbol,
    catalog: &Catalog,
) -> Vec<Usage> {
    // Most scripts of a project do not say the name at all.
    if !text.to_lowercase().contains(&symbol.name().to_lowercase()) {
        return Vec::new();
    }
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let root = parse(text, dialect).syntax();
    root.descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| matches!(t.kind(), WORD | QUOTED_NAME) && t.parent().kind() == NAME)
        .filter(|t| Named::of(t).is(symbol.name()))
        .filter(|t| resolve(&root, t, catalog, LEVELS).is_some_and(|s| s.is(symbol)))
        .map(|t| Usage {
            name: Named::of(&t),
            shared: t
                .parent()
                .parent()
                .filter(|p| p.kind() == PARENS)
                .and_then(|p| beside(&p, false))
                .is_some_and(|e| is_word(&e, "USING")),
        })
        .collect()
}

/// Whether the statement at `span` calls something else `name` already.
pub fn is_called(
    text: &str,
    dialect: Option<Dialect>,
    span: Span,
    name: &str,
    catalog: &Catalog,
) -> bool {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    let root = parse(text, dialect).syntax();
    let Some(token) = token_at(&root, span) else {
        return false;
    };
    sources(&token, catalog)
        .iter()
        .any(|s| s.name.is(name) && s.name.span != span)
        || ctes(&token.parent())
            .iter()
            .filter_map(cte_name)
            .any(|n| n.is(name) && n.span != span)
}

/// Where `text`, a script, says the word `name` in comments.
pub fn mentions(text: &str, dialect: Option<Dialect>, name: &str) -> Vec<Span> {
    let dialect = dialect.unwrap_or_else(|| Dialect::detect(text));
    parse(text, dialect)
        .syntax()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| t.kind() == COMMENT)
        .flat_map(|t| {
            let from = usize::from(t.text_range().start());
            words(t.text(), name).into_iter().map(move |s| Span {
                start: from + s.start,
                end: from + s.end,
            })
        })
        .collect()
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

/// Where `text` says `name` as a whole word.
pub fn words(text: &str, name: &str) -> Vec<Span> {
    if name.is_empty() {
        return Vec::new();
    }
    text.match_indices(name)
        .map(|(start, _)| Span {
            start,
            end: start + name.len(),
        })
        .filter(|s| !text[..s.start].ends_with(in_name) && !text[s.end..].starts_with(in_name))
        .collect()
}

/// `name` as it is written in place of `old`, in the quotes that has; `None` where it would
/// need quotes and has none.
pub fn renamed(old: &Named, name: &str) -> Option<String> {
    if old.raw != old.name {
        return (!name.is_empty() && !name.contains(['\n', '\r']))
            .then(|| old.quoted_alike(name).raw);
    }
    let plain = name.chars().all(in_name)
        && name.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && !is_reserved(name);
    plain.then(|| name.to_string())
}

#[cfg(test)]
#[path = "usages_test.rs"]
mod tests;
