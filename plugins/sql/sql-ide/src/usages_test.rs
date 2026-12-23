use std::path::Path;
use std::sync::Arc;

use super::{Symbol, renamed, symbol, usages, words};
use crate::{Catalog, Named, Script, Span};

const SCHEMA: &str = "CREATE TABLE users (id bigint, name varchar(20), team_id int);
CREATE TABLE orders (id bigint, user_id bigint REFERENCES users(id), total int,
  CONSTRAINT id FOREIGN KEY (user_id) REFERENCES users (id));
ALTER TABLE users ADD COLUMN age int;";

fn catalog() -> Catalog {
    Catalog {
        scripts: vec![Arc::new(Script::read(Path::new("/p/s.sql"), SCHEMA, None))],
        ..Catalog::default()
    }
}

/// `text`, `|` marking the name asked about, with every place that names the same in `<>`.
fn marked(text: &str) -> String {
    let offset = text.find('|').expect("a place");
    let text = text.replace('|', "");
    let Some((found, _)) = symbol(&text, None, offset, &catalog()) else {
        return "nothing".to_string();
    };
    show(&text, &found)
}

fn show(text: &str, symbol: &Symbol) -> String {
    let mut out = text.to_string();
    for usage in usages(text, None, symbol, &catalog()).iter().rev() {
        out.insert(usage.name.span.end, '>');
        out.insert(usage.name.span.start, '<');
    }
    out
}

fn column(table: &str, name: &str) -> Symbol {
    Symbol::Column {
        schema: None,
        table: table.into(),
        name: name.into(),
    }
}

#[test]
fn a_table_is_found_where_it_is_created_read_and_named_before_a_column() {
    let users = Symbol::Table {
        schema: None,
        name: "users".into(),
    };
    assert_eq!(
        show(SCHEMA, &users),
        SCHEMA
            .replace("TABLE users", "TABLE <users>")
            .replace("REFERENCES users", "REFERENCES <users>")
    );
    assert_eq!(
        marked("SELECT users.id, 'users' FROM us|ers JOIN Users u ON u.id = users.id -- users"),
        "SELECT <users>.id, 'users' FROM <users> JOIN <Users> u ON u.id = <users>.id -- users"
    );
    // A query named like the table is not it, but reads it.
    assert_eq!(
        marked("WITH users AS (SELECT * FROM use|rs) SELECT * FROM users"),
        "WITH users AS (SELECT * FROM <users>) SELECT * FROM users"
    );
}

#[test]
fn a_column_is_told_from_those_of_other_tables() {
    assert_eq!(
        show(SCHEMA, &column("users", "id")),
        "CREATE TABLE users (<id> bigint, name varchar(20), team_id int);
CREATE TABLE orders (id bigint, user_id bigint REFERENCES users(<id>), total int,
  CONSTRAINT id FOREIGN KEY (user_id) REFERENCES users (<id>));
ALTER TABLE users ADD COLUMN age int;"
    );
    assert_eq!(
        marked("SELECT u.i|d, o.id FROM users u JOIN orders o ON o.user_id = u.id WHERE o.id > 1"),
        "SELECT u.<id>, o.id FROM users u JOIN orders o ON o.user_id = u.<id> WHERE o.id > 1"
    );
    assert_eq!(
        marked("INSERT INTO orders (id, total) SELECT i|d, 1 FROM users"),
        "INSERT INTO orders (id, total) SELECT <id>, 1 FROM users"
    );
    assert_eq!(
        marked("SELECT i|d FROM users UNION ALL SELECT id FROM orders"),
        "SELECT <id> FROM users UNION ALL SELECT id FROM orders"
    );
    assert_eq!(
        marked("UPDATE users SET na|me = upper(name) WHERE name(1) = `name` RETURNING name"),
        "UPDATE users SET <name> = upper(<name>) WHERE <name>(1) = <`name`> RETURNING <name>"
    );
}

#[test]
fn a_column_is_followed_through_the_queries_that_pass_it_on() {
    assert_eq!(
        marked("WITH q AS (SELECT i|d, name n FROM users) SELECT q.id, n FROM q"),
        "WITH q AS (SELECT <id>, name n FROM users) SELECT q.<id>, n FROM q"
    );
    assert_eq!(
        marked("SELECT a.na|me FROM (SELECT * FROM (SELECT u.* FROM users u) b) a"),
        "SELECT a.<name> FROM (SELECT * FROM (SELECT u.* FROM users u) b) a"
    );
    assert_eq!(
        marked("SELECT na|me FROM users WHERE id IN (SELECT name FROM unknown)"),
        "SELECT <name> FROM users WHERE id IN (SELECT name FROM unknown)"
    );
}

#[test]
fn aliases_are_found_in_their_statement() {
    assert_eq!(
        marked("SELECT u.id FROM users |u WHERE u.age > 1; SELECT u.id FROM users u"),
        "SELECT <u>.id FROM users <u> WHERE <u>.age > 1; SELECT u.id FROM users u"
    );
    assert_eq!(
        marked("SELECT count(*) AS na|me FROM users WHERE name > 'a' ORDER BY name"),
        "SELECT count(*) AS <name> FROM users WHERE name > 'a' ORDER BY <name>"
    );
    assert_eq!(
        marked("WITH q (a) AS (SELECT 1) SELECT |a FROM q"),
        "WITH q (<a>) AS (SELECT 1) SELECT <a> FROM q"
    );
    assert_eq!(
        marked("WITH |q AS (SELECT 1 a) SELECT q.a FROM q"),
        "WITH <q> AS (SELECT 1 a) SELECT <q>.a FROM <q>"
    );
}

#[test]
fn the_rows_of_a_trigger_are_its_tables() {
    assert_eq!(
        marked("CREATE TRIGGER t BEFORE INSERT ON users FOR EACH ROW SET NEW.na|me = 'a'"),
        "CREATE TRIGGER t BEFORE INSERT ON users FOR EACH ROW SET NEW.<name> = 'a'"
    );
}

#[test]
fn a_join_that_names_a_column_of_both_tables_says_so() {
    let text = "SELECT 1 FROM users JOIN orders USING (id)";
    let found = usages(text, None, &column("users", "id"), &catalog());
    assert!(found.len() == 1 && found[0].shared, "{found:?}");
}

#[test]
fn a_new_name_keeps_the_quotes() {
    let named = |raw: &str| Named {
        name: crate::schema::unquoted(raw),
        raw: raw.into(),
        span: Span { start: 0, end: 0 },
    };
    assert_eq!(renamed(&named("a"), "b_1").as_deref(), Some("b_1"));
    assert_eq!(renamed(&named("a"), "order"), None);
    assert_eq!(renamed(&named("a"), "a b"), None);
    assert_eq!(renamed(&named("`a`"), "a b").as_deref(), Some("`a b`"));
    assert_eq!(renamed(&named("[a]"), "b").as_deref(), Some("[b]"));
    assert_eq!(words("a_b a.b ab b", "b").len(), 2);
}

/// In the scripts a file lists (`DEVFORGE_SQL_CORPUS`), one path to a line, each name asked
/// about is among the places found for what it stands for.
#[test]
#[ignore = "needs a list of scripts"]
fn names_of_real_scripts_are_among_their_usages() {
    let Ok(list) = std::env::var("DEVFORGE_SQL_CORPUS") else {
        return;
    };
    let texts: Vec<(String, String)> = std::fs::read_to_string(list)
        .expect("list")
        .lines()
        .filter_map(|path| Some((path.to_string(), std::fs::read_to_string(path).ok()?)))
        .filter(|(_, text)| text.len() < 1024 * 1024)
        .collect();
    let scripts = texts
        .iter()
        .map(|(path, text)| Arc::new(Script::read(Path::new(path), text, None)))
        .collect();
    let catalog = Catalog {
        scripts,
        ..Catalog::default()
    };
    let (mut asked, mut slowest) = (0, std::time::Duration::ZERO);
    let start = std::time::Instant::now();
    for (path, text) in &texts {
        for step in 1..4 {
            let mut offset = text.len() * step / 4;
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            let Some((found, at)) = symbol(text, None, offset, &catalog) else {
                continue;
            };
            let now = std::time::Instant::now();
            let places = usages(text, None, &found, &catalog);
            slowest = slowest.max(now.elapsed());
            asked += 1;
            if !places.iter().any(|u| u.name.span == at.span) {
                println!("lost {path} {at:?} {found:?}");
            }
        }
        if start.elapsed().as_secs() > 45 {
            break;
        }
    }
    println!("asked {asked}, slowest in one script {slowest:?}");
    let users = Symbol::Table {
        schema: None,
        name: "users".into(),
    };
    let now = std::time::Instant::now();
    let count: usize = texts
        .iter()
        .map(|(_, t)| usages(t, None, &users, &catalog).len())
        .sum();
    println!("users: {count} in {:?}", now.elapsed());
}
