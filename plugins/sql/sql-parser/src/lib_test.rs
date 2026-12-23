use super::{Dialect, parse};
use devforge_sql_syntax::SyntaxNode;
use devforge_sql_syntax::kinds::name;

/// The nodes under `node`, as `KIND[…]`, a name as its text.
fn shape(node: &SyntaxNode) -> String {
    let kind = name(node.kind()).unwrap_or("ERROR");
    if kind == "NAME" {
        return node.text().to_string().trim().to_string();
    }
    let children: Vec<String> = node.children().map(|c| shape(&c)).collect();
    if children.is_empty() {
        kind.to_string()
    } else {
        format!("{kind}[{}]", children.join(" "))
    }
}

/// The shape of the only statement of `text`, read without problems.
fn one(text: &str) -> String {
    let parse = parse(text, Dialect::detect(text));
    assert!(parse.errors.is_empty(), "{text}: {:?}", parse.errors);
    assert_eq!(parse.syntax().text().to_string(), text);
    let shapes: Vec<String> = parse.syntax().children().map(|c| shape(&c)).collect();
    shapes.join(" ")
}

#[test]
fn a_table_has_its_columns_and_constraints() {
    assert_eq!(
        one(
            "CREATE TABLE IF NOT EXISTS app.users (id BIGINT UNSIGNED NOT NULL, `key` varchar(20),
             price double precision DEFAULT 0, PRIMARY KEY (id), KEY idx (`key`),
             team int REFERENCES teams (id)) ENGINE=InnoDB;"
        ),
        "CREATE_TABLE[app.users TABLE_BODY[COLUMN_DEF[id DATA_TYPE] \
         COLUMN_DEF[`key` DATA_TYPE[PARENS]] COLUMN_DEF[price DATA_TYPE] \
         TABLE_CONSTRAINT[PARENS[id]] TABLE_CONSTRAINT[idx PARENS[`key`]] \
         COLUMN_DEF[team DATA_TYPE TABLE_REF[teams] PARENS[id]]] ENGINE InnoDB]"
    );
}

#[test]
fn a_column_may_be_named_as_a_word_of_constraints() {
    assert_eq!(
        one("CREATE TABLE t (key varchar(20), index int, period text)"),
        "CREATE_TABLE[t TABLE_BODY[COLUMN_DEF[key DATA_TYPE[PARENS]] \
         COLUMN_DEF[index DATA_TYPE] COLUMN_DEF[period DATA_TYPE]]]"
    );
}

#[test]
fn a_query_names_its_tables() {
    assert_eq!(
        one(
            "SELECT u.name, count(*) FROM app.users AS u, roles r LEFT JOIN teams ON u.team = teams.id WHERE u.id = 1"
        ),
        "OTHER_STATEMENT[u.name count PARENS TABLE_REF[app.users ALIAS[u]] \
         TABLE_REF[roles ALIAS[r]] TABLE_REF[teams] u.team teams.id u.id]"
    );
    assert_eq!(
        one(
            "WITH a AS (SELECT 1 FROM t), b (x) AS (SELECT 2) SELECT * FROM a JOIN (SELECT id FROM c) d USING (id)"
        ),
        "OTHER_STATEMENT[CTE[a SUBQUERY[TABLE_REF[t]]] CTE[b PARENS[x] SUBQUERY] TABLE_REF[a] \
         TABLE_REF[SUBQUERY[id TABLE_REF[c]] ALIAS[d]] PARENS[id]]"
    );
}

#[test]
fn what_is_written_names_its_table() {
    assert_eq!(
        one("INSERT INTO t (a, b) VALUES (1, 2)"),
        "OTHER_STATEMENT[TABLE_REF[t] PARENS[a b] PARENS]"
    );
    assert_eq!(
        one("UPDATE t SET a = 1 WHERE b"),
        "OTHER_STATEMENT[TABLE_REF[t] a b]"
    );
    assert_eq!(
        one("INSERT INTO t VALUES (1) ON CONFLICT (id) DO UPDATE SET a = 2"),
        "OTHER_STATEMENT[TABLE_REF[t] PARENS CONFLICT PARENS[id] a]"
    );
}

#[test]
fn from_in_a_function_names_no_table() {
    assert_eq!(
        one("SELECT EXTRACT(year FROM born) FROM p WHERE a IS DISTINCT FROM b"),
        "OTHER_STATEMENT[EXTRACT PARENS[year born] TABLE_REF[p] a b]"
    );
}

#[test]
fn other_things_are_created() {
    assert_eq!(
        one("CREATE UNIQUE INDEX i ON t USING btree (a)"),
        "CREATE_OBJECT[i TABLE_REF[t] btree PARENS[a]]"
    );
    assert_eq!(
        one("CREATE OR REPLACE VIEW v AS SELECT a FROM t"),
        "CREATE_OBJECT[v a TABLE_REF[t]]"
    );
    assert_eq!(
        one("ALTER TABLE t ADD COLUMN a int, ADD b text, DROP COLUMN c"),
        "ALTER_TABLE[TABLE_REF[t] COLUMN_DEF[a DATA_TYPE] COLUMN_DEF[b DATA_TYPE] COLUMN c]"
    );
}

#[test]
fn a_name_being_typed_does_not_take_the_next_clause() {
    assert_eq!(
        one("SELECT u. FROM users u"),
        "OTHER_STATEMENT[u. TABLE_REF[users ALIAS[u]]]"
    );
    assert_eq!(
        one("SELECT u.\nfrom_date FROM users u"),
        "OTHER_STATEMENT[u. from_date TABLE_REF[users ALIAS[u]]]"
    );
}

#[test]
fn brackets_are_the_only_mistakes() {
    let codes = |text: &str| -> Vec<&'static str> {
        parse(text, Dialect::Generic)
            .errors
            .iter()
            .map(|e| e.code)
            .collect()
    };
    assert_eq!(codes("select (1; select 2;"), ["syntax.expected"]);
    assert_eq!(
        codes("select 1); select 2;"),
        ["sql.unexpected-parenthesis"]
    );
    assert_eq!(codes("create table t (a int, b int"), ["syntax.expected"]);
    assert!(codes("selct frm where , , =").is_empty());
}

#[test]
fn any_text_reads_back_the_same() {
    let pieces = [
        "(",
        ")",
        "create table t",
        "select",
        "from",
        " ",
        ",",
        ";",
        "'",
        "\"",
        "$$",
        "as ",
        "--",
        "\n",
        "/*",
        "*/",
        "with",
        "a",
        ".",
        "begin",
        "end",
        "alter table t add ",
        "[",
        "é",
        "1.",
        "delimiter //\n",
        "//",
        "references",
        "values",
        "create function f() ",
    ];
    let mut seed = 7u64;
    for _ in 0..4000 {
        let mut text = String::new();
        for _ in 0..24 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
        }
        for dialect in [Dialect::Generic, Dialect::MySql, Dialect::Oracle] {
            assert_eq!(parse(&text, dialect).syntax().text().to_string(), text);
        }
    }
    let deep = "(".repeat(20_000);
    assert_eq!(
        parse(&deep, Dialect::Generic).syntax().text().to_string(),
        deep
    );
}

/// Reads the scripts listed in the file `DEVFORGE_SQL_CORPUS` names, one path a line, and
/// prints the problems found.
#[test]
#[ignore = "needs a list of scripts"]
fn scripts_of_a_list_read_back_the_same() {
    let list = std::env::var("DEVFORGE_SQL_CORPUS").expect("DEVFORGE_SQL_CORPUS");
    let (mut read, mut slowest) = (0, (std::time::Duration::ZERO, String::new()));
    for path in std::fs::read_to_string(list).expect("list").lines() {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        read += 1;
        let dialect = Dialect::detect(&text);
        println!("reading {path}");
        let started = std::time::Instant::now();
        let parse = parse(&text, dialect);
        if started.elapsed() > slowest.0 {
            slowest = (started.elapsed(), format!("{path} ({} bytes)", text.len()));
        }
        assert_eq!(parse.syntax().text().to_string(), text, "{path}");
        for error in parse.errors.iter().take(3) {
            let at = usize::from(error.offset);
            let line = text[..at].matches('\n').count() + 1;
            println!("{path}:{line}: {} ({dialect:?})", error.code);
        }
    }
    println!("{read} scripts, the slowest {slowest:?}");
}
