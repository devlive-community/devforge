use std::path::Path;
use std::sync::Arc;

use super::{Item, complete, tables_named};
use crate::{Catalog, Column, Dialect, Named, Script, Table, TableKind};

const SCHEMA: &str = "CREATE TABLE app.users (id bigint, name text, \"Order\" int);
CREATE TABLE teams (id bigint, title text);
CREATE VIEW active AS SELECT 1;
ALTER TABLE teams ADD COLUMN city text;";

/// What is offered at `|` in `text`.
fn at(text: &str) -> Vec<Item> {
    let offset = text.find('|').expect("a place");
    let text = text.replace('|', "");
    let catalog = Catalog {
        scripts: vec![Arc::new(Script::read(
            Path::new("/p/schema.sql"),
            SCHEMA,
            None,
        ))],
        ..Catalog::default()
    };
    complete(&text, None, offset, &catalog)
}

fn labels(text: &str) -> Vec<String> {
    at(text).into_iter().map(|i| i.label).collect()
}

fn of_kind(text: &str, kind: &str) -> Vec<String> {
    at(text)
        .into_iter()
        .filter(|i| i.kind == kind)
        .map(|i| i.label)
        .collect()
}

#[test]
fn tables_come_where_a_table_goes() {
    for text in [
        "SELECT * FROM |",
        "SELECT * FROM te|",
        "SELECT * FROM a JOIN |",
        "SELECT * FROM a x, |",
        "INSERT INTO |",
        "UPDATE |",
        "DROP TABLE IF EXISTS |",
        "CREATE INDEX i ON |",
    ] {
        assert_eq!(of_kind(text, "class"), ["teams", "users"], "{text}");
        assert_eq!(of_kind(text, "interface"), ["active"], "{text}");
    }
    assert_eq!(labels("SELECT * FROM app.|"), ["users"]);
    assert_eq!(of_kind("CREATE TABLE |", "class"), Vec::<String>::new());
}

#[test]
fn columns_are_those_of_the_tables_named() {
    assert_eq!(
        labels("SELECT u.| FROM app.users u"),
        ["id", "name", "Order"]
    );
    assert_eq!(labels("SELECT x.| FROM app.users u"), Vec::<String>::new());
    assert_eq!(
        of_kind("SELECT | FROM teams", "field"),
        ["id", "title", "city"]
    );
    assert_eq!(
        of_kind("INSERT INTO teams (|)", "field"),
        ["id", "title", "city"]
    );
    assert_eq!(
        of_kind(
            "SELECT * FROM teams t WHERE t.id IN (SELECT | FROM users)",
            "field"
        ),
        ["id", "name", "Order", "title", "city"]
    );
    let order = at("SELECT u.O| FROM users u");
    assert_eq!(order[2].insert, "\"Order\"");
    assert_eq!((order[2].start, order[2].end), (9, 10));
}

#[test]
fn queries_name_their_columns() {
    assert_eq!(
        labels("WITH q AS (SELECT a, t.b, count(*) AS n FROM t) SELECT q.| FROM q"),
        ["a", "b", "n"]
    );
    assert_eq!(
        labels("SELECT s.| FROM (SELECT id, 1 + 1 two FROM t) s"),
        ["id", "two"]
    );
    assert!(labels("WITH q AS (SELECT 1) SELECT * FROM |").contains(&"q".to_string()));
}

#[test]
fn words_follow_the_case_being_typed() {
    assert!(labels("|").contains(&"SELECT".to_string()));
    assert!(labels("sel|").contains(&"select".to_string()));
    assert!(labels("select a from t wh|").contains(&"where".to_string()));
    assert!(labels("select a from t |").contains(&"order by".to_string()));
}

#[test]
fn types_come_after_a_column() {
    let types = labels("CREATE TABLE t (id | ) ENGINE=InnoDB");
    assert!(types.contains(&"BIGINT UNSIGNED".to_string()));
    assert!(!types.contains(&"JSONB".to_string()));
    assert!(labels("CREATE TABLE t (id int | )").contains(&"NOT NULL".to_string()));
}

#[test]
fn nothing_in_strings_and_comments() {
    for text in ["select '|a'", "-- a|", "select 1 /* | */"] {
        assert!(at(text).is_empty(), "{text}");
    }
}

#[test]
fn a_databases_tables_are_named_as_the_connection_must() {
    let table = |schema: &str, name: &str, columns: &[&str]| Table {
        kind: TableKind::Table,
        schema: Some(schema.to_string()),
        name: Named::of_database(name, "\""),
        columns: columns
            .iter()
            .map(|c| Column {
                name: Named::of_database(c, "\""),
                ty: None,
            })
            .collect(),
    };
    let tables = vec![
        table("audit", "users", &["seen"]),
        table("public", "users", &["id", "Full Name"]),
        table("Old", "Order", &["at"]),
    ];
    let catalog = Catalog::of_database(tables, "public");
    let offered = |text: &str, kind: &str| -> Vec<(String, String)> {
        let offset = text.find('|').expect("a place");
        let text = text.replace('|', "");
        complete(&text, Some(Dialect::PostgreSql), offset, &catalog)
            .into_iter()
            .filter(|i| i.kind == kind)
            .map(|i| (i.label, i.insert))
            .collect()
    };
    let pairs = |of: &[(&str, &str)]| -> Vec<(String, String)> {
        of.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    assert_eq!(
        offered("select * from |", "class"),
        pairs(&[
            ("users", "users"),
            ("Old.Order", "\"Old\".\"Order\""),
            ("audit.users", "audit.users")
        ])
    );
    assert_eq!(
        offered("select * from audit.|", "class"),
        pairs(&[("users", "users")])
    );
    assert_eq!(
        offered("select u.| from users u", "field"),
        pairs(&[("id", "id"), ("Full Name", "\"Full Name\"")])
    );
    assert_eq!(
        offered("select u.| from audit.users u", "field"),
        pairs(&[("seen", "seen")])
    );
}

#[test]
fn the_tables_of_the_statement_are_named() {
    let text = "select 1 from a; select  from app.\"B\" b join c using (id) where x in (select 1 from c); select 1 from d";
    let at = text.find("from app").expect("there");
    let named = |schema: Option<&str>, name: &str| (schema.map(String::from), name.to_string());
    assert_eq!(
        tables_named(text, None, at),
        [named(Some("app"), "B"), named(None, "c")]
    );
    assert_eq!(tables_named("select 1 from a; ", None, 17), []);
}
