use std::path::Path;
use std::sync::Arc;

use super::{define, hover};
use crate::{Catalog, Script};

const SCHEMA: &str = "CREATE TABLE users (id bigint, name varchar(20));
ALTER TABLE users ADD age int;";

fn catalog() -> Catalog {
    Catalog {
        scripts: vec![Arc::new(Script::read(
            Path::new("/p/schema.sql"),
            SCHEMA,
            None,
        ))],
        ..Catalog::default()
    }
}

/// Where the name at `|` is declared: `script:text`, or `here:offset`.
fn at(text: &str) -> Vec<String> {
    let offset = text.find('|').expect("a place");
    define(&text.replace('|', ""), None, offset, &catalog())
        .into_iter()
        .map(|t| match t.path {
            Some(_) => format!("{} {}", t.span.start, &SCHEMA[t.span.start..t.span.end]),
            None => format!("here {}", t.span.start),
        })
        .collect()
}

#[test]
fn tables_and_columns_lead_to_their_scripts() {
    assert_eq!(at("SELECT * FROM us|ers"), ["13 users"]);
    assert_eq!(at("SELECT u.na|me FROM users u"), ["31 name"]);
    assert_eq!(at("SELECT ag|e FROM users"), ["72 age"]);
    assert_eq!(at("SELECT us|ers.id FROM users"), ["13 users"]);
    assert_eq!(at("SELECT * FROM nobody|"), Vec::<String>::new());
}

#[test]
fn aliases_and_named_queries_lead_to_the_script_itself() {
    assert_eq!(at("SELECT u|.name FROM users u"), ["here 25"]);
    assert_eq!(
        at("WITH q AS (SELECT id FROM users) SELECT * FROM q|"),
        ["here 5"]
    );
    assert_eq!(
        at("WITH q AS (SELECT id FROM users) SELECT i|d FROM q"),
        ["here 18"]
    );
}

#[test]
fn a_table_shows_its_columns() {
    let shown = |text: &str| {
        let offset = text.find('|').expect("a place");
        hover(&text.replace('|', ""), None, offset, &catalog()).map(|(shown, _)| shown)
    };
    assert_eq!(
        shown("SELECT * FROM us|ers").as_deref(),
        Some("```sql\nusers (\n  id bigint,\n  name varchar(20),\n  age int\n)\n```")
    );
    assert_eq!(
        shown("SELECT u.na|me FROM users u").as_deref(),
        Some("```sql\nu.name varchar(20)\n```")
    );
    assert_eq!(shown("SELECT 1 FROM no|body"), None);
}
