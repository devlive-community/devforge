//! The service `devforge:sql/language@1.0.0`: SQL that is in no file, such as a database
//! console's. `dialect` is a name the setting `sql.dialect` takes, or left out to tell by the
//! text. Offsets are in UTF-16, as a page counts them.
//!
//! - `analyze {text, dialect?}` → `{highlights: [{style, spans: [from, to, …]}]}`;
//! - `tables {text, dialect?, offset}` → `{tables: [{schema, name}]}`: the tables the statement
//!   there names (`schema` null where none is written), whose columns `complete` may need;
//! - `complete {text, dialect?, offset, quote, home, tables: [{schema, name, view, columns:
//!   [{name, type}]}]}` → `{items: [{label, kind, detail?, insert, from, to}]}`: what can be
//!   written there, knowing `tables`. `quote` is what the database puts around names, `home`
//!   the schema whose tables need no schema before them.

use devforge_base::{Error, Result};
use devforge_sql_ide::{
    Catalog, Column, Dialect, Named, Table, TableKind, analyze, complete, tables_named,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Args {
    text: String,
    dialect: Option<String>,
    offset: usize,
    quote: String,
    home: String,
    tables: Vec<TableArg>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TableArg {
    schema: String,
    name: String,
    view: bool,
    columns: Vec<ColumnArg>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ColumnArg {
    name: String,
    r#type: String,
}

fn given(text: String) -> Option<String> {
    Some(text).filter(|t| !t.is_empty())
}

/// The UTF-16 offset of every byte of a text; `None` when they are the same.
struct Units(Option<Vec<usize>>);

impl Units {
    fn of(text: &str) -> Self {
        if text.is_ascii() {
            return Self(None);
        }
        let mut units = Vec::with_capacity(text.len() + 1);
        let mut at = 0;
        for c in text.chars() {
            units.extend(std::iter::repeat_n(at, c.len_utf8()));
            at += c.len_utf16();
        }
        units.push(at);
        Self(Some(units))
    }

    fn unit(&self, byte: usize) -> usize {
        self.0
            .as_ref()
            .map_or(byte, |units| units[byte.min(units.len() - 1)])
    }

    fn byte(&self, unit: usize, text: &str) -> usize {
        match &self.0 {
            None => unit.min(text.len()),
            Some(units) => units.partition_point(|&at| at < unit).min(text.len()),
        }
    }
}

/// Answers `method` of the service.
pub fn answer(method: &str, args: Value) -> Result<Value> {
    let args: Args = crate::parsed(args)?;
    let dialect = args.dialect.as_deref().and_then(Dialect::named);
    let text = &args.text;
    let units = Units::of(text);
    let offset = units.byte(args.offset, text);
    match method {
        "analyze" => {
            let highlights: Vec<Value> = analyze(text, dialect)
                .highlights
                .into_iter()
                .map(|h| {
                    let spans: Vec<usize> = h.spans.iter().map(|&at| units.unit(at)).collect();
                    json!({ "style": h.style, "spans": spans })
                })
                .collect();
            Ok(json!({ "highlights": highlights }))
        }
        "tables" => {
            let tables: Vec<Value> = tables_named(text, dialect, offset)
                .into_iter()
                .map(|(schema, name)| json!({ "schema": schema, "name": name }))
                .collect();
            Ok(json!({ "tables": tables }))
        }
        "complete" => {
            let quote = args.quote.as_str();
            let tables = args
                .tables
                .into_iter()
                .map(|table| Table {
                    kind: if table.view {
                        TableKind::View
                    } else {
                        TableKind::Table
                    },
                    schema: given(table.schema),
                    name: Named::of_database(&table.name, quote),
                    columns: table
                        .columns
                        .into_iter()
                        .map(|column| Column {
                            name: Named::of_database(&column.name, quote),
                            ty: given(column.r#type),
                        })
                        .collect(),
                })
                .collect();
            let catalog = Catalog::of_database(tables, &args.home);
            let items: Vec<Value> = complete(text, dialect, offset, &catalog)
                .into_iter()
                .map(|item| {
                    let mut shown = json!({
                        "label": item.label,
                        "kind": item.kind,
                        "insert": item.insert,
                        "from": units.unit(item.start),
                        "to": units.unit(item.end),
                    });
                    if let Some(detail) = item.detail {
                        shown["detail"] = json!(detail);
                    }
                    shown
                })
                .collect();
            Ok(json!({ "items": items }))
        }
        _ => Err(Error::new("plugin.service.unsupported")
            .with("implementation", "language")
            .with("method", method)),
    }
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
