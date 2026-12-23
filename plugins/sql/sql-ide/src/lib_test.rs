use super::{Structure, analyze};

const TEXT: &str = "-- users
CREATE TABLE app.users (
  id BIGINT NOT NULL, -- the id
  \"Name\" varchar(20),
  id int
);
CREATE VIEW v AS SELECT count(*) FROM app.users u WHERE u.id = 'a';
ALTER TABLE app.users ADD COLUMN age int;
SELECT 1;
";

fn styled<'a>(structure: &Structure, style: &str, text: &'a str) -> Vec<&'a str> {
    structure
        .highlights
        .iter()
        .filter(|h| h.style == style)
        .flat_map(|h| h.spans.chunks(2).map(|s| &text[s[0]..s[1]]))
        .collect()
}

#[test]
fn the_outline_lists_what_is_created() {
    let structure = analyze(TEXT, None);
    let entries: Vec<(String, &str, Option<String>, Vec<String>)> = structure
        .outline
        .into_iter()
        .map(|n| {
            let children = n
                .children
                .iter()
                .map(|c| format!("{} {}", c.name, c.detail.as_deref().unwrap_or("")))
                .collect();
            (n.name, n.kind, n.detail, children)
        })
        .collect();
    assert_eq!(
        entries,
        [
            (
                "app.users".into(),
                "class",
                None,
                vec![
                    "id BIGINT".to_string(),
                    "Name varchar(20)".into(),
                    "id int".into()
                ]
            ),
            ("v".into(), "interface", Some("VIEW".into()), vec![]),
            (
                "app.users".into(),
                "class",
                Some("ALTER".into()),
                vec!["age int".into()]
            ),
        ]
    );
}

#[test]
fn words_are_colored_by_what_they_are() {
    let structure = analyze(TEXT, None);
    assert_eq!(
        styled(&structure, "comment", TEXT),
        ["-- users", "-- the id"]
    );
    assert_eq!(styled(&structure, "string", TEXT), ["'a'"]);
    assert_eq!(styled(&structure, "function", TEXT), ["count"]);
    assert_eq!(
        styled(&structure, "class", TEXT),
        ["users", "users", "users"]
    );
    assert_eq!(
        styled(&structure, "property", TEXT),
        ["id", "\"Name\"", "id", "age"]
    );
    assert_eq!(
        styled(&structure, "keyword", TEXT),
        [
            "CREATE", "TABLE", "NOT", "NULL", "CREATE", "VIEW", "AS", "SELECT", "FROM", "WHERE",
            "ALTER", "TABLE", "ADD", "COLUMN", "SELECT"
        ]
    );
}

#[test]
fn a_tables_options_are_no_tables() {
    let text = "CREATE TABLE t (a int) ENGINE=InnoDB;";
    assert_eq!(styled(&analyze(text, None), "class", text), ["t"]);
}

#[test]
fn statements_over_several_lines_fold() {
    let structure = analyze(TEXT, None);
    let folds: Vec<&str> = structure
        .folds
        .iter()
        .map(|f| TEXT[f.start..f.end].lines().next().unwrap_or(""))
        .collect();
    assert_eq!(folds, ["CREATE TABLE app.users (", "("]);
}

#[test]
fn problems_are_shown_where_they_are() {
    let keys = |text: &str| -> Vec<(&'static str, usize)> {
        analyze(text, None)
            .diagnostics
            .iter()
            .map(|d| (d.key, d.start))
            .collect()
    };
    assert_eq!(
        keys(TEXT),
        [("sql.duplicate-column", TEXT.find("id int").expect("there"))]
    );
    assert_eq!(keys("select (1;"), [("sql.unclosed-parenthesis", 7)]);
    assert_eq!(keys("select 1);"), [("sql.unexpected-parenthesis", 8)]);
    assert_eq!(keys("select 'a"), [("sql.unterminated-string", 7)]);
}
