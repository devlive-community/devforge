use std::path::Path;
use std::sync::Arc;

use super::{Item, complete};
use crate::{Catalog, Script};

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
