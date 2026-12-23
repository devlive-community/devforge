use super::lex;
use crate::Dialect;
use devforge_sql_syntax::kinds::{WHITESPACE, name};

/// The tokens of `text` but white space, as `KIND text`.
fn tokens(text: &str, dialect: Dialect) -> Vec<String> {
    let lexed = lex(text, dialect);
    (0..lexed.len())
        .filter(|&at| lexed.kind(at) != WHITESPACE)
        .map(|at| {
            format!(
                "{} {}",
                name(lexed.kind(at)).expect("a kind"),
                lexed.token_text(at)
            )
        })
        .collect()
}

fn errors(text: &str, dialect: Dialect) -> Vec<&'static str> {
    lex(text, dialect).errors().iter().map(|e| e.1).collect()
}

/// How many statements end in `text`.
fn ends(text: &str, dialect: Dialect) -> usize {
    tokens(text, dialect)
        .iter()
        .filter(|t| t.starts_with("TERMINATOR"))
        .count()
}

#[test]
fn strings_names_numbers_and_variables() {
    assert_eq!(
        tokens(
            "N'a''b' \"c d\" [e f] 1.5e-3 0xFF .5 :id ? ${x} a::int",
            Dialect::Generic
        ),
        [
            "STRING N'a''b'",
            "QUOTED_NAME \"c d\"",
            "QUOTED_NAME [e f]",
            "NUMBER 1.5e-3",
            "NUMBER 0xFF",
            "NUMBER .5",
            "VARIABLE :id",
            "VARIABLE ?",
            "VARIABLE ${x}",
            "WORD a",
            "OPERATOR ::",
            "WORD int",
        ]
    );
}

#[test]
fn a_backslash_escapes_only_where_it_does() {
    let text = r"select 'C:\', 'x'";
    assert!(errors(text, Dialect::Generic).is_empty());
    assert_eq!(errors(text, Dialect::MySql), ["sql.unterminated-string"]);
    assert!(errors(r"select 'it\'s'", Dialect::MySql).is_empty());
    assert!(errors(r"select E'it\'s'", Dialect::PostgreSql).is_empty());
}

#[test]
fn comments_by_database() {
    let count = |text, dialect| {
        tokens(text, dialect)
            .iter()
            .filter(|t| t.starts_with("COMMENT"))
            .count()
    };
    assert_eq!(count("select 5--3", Dialect::MySql), 0);
    assert_eq!(count("select 5--3", Dialect::Generic), 1);
    assert_eq!(count("select 1 # one", Dialect::MySql), 1);
    assert_eq!(count("select a #> b", Dialect::PostgreSql), 0);
    assert_eq!(count("/* a /* b */ c */", Dialect::PostgreSql), 1);
    assert_eq!(
        errors("/* a", Dialect::Generic),
        ["sql.unterminated-comment"]
    );
}

#[test]
fn an_unclosed_string_ends_with_its_line() {
    let text = "select 'a\nfrom t;";
    assert_eq!(errors(text, Dialect::Generic), ["sql.unterminated-string"]);
    assert_eq!(ends(text, Dialect::Generic), 1);
}

#[test]
fn a_routine_ends_after_its_body() {
    let trigger = "CREATE TRIGGER t AFTER INSERT ON a BEGIN
        IF x THEN SELECT 1; END IF;
        SELECT CASE WHEN 1 THEN 2 END;
    END; SELECT 2;";
    assert_eq!(ends(trigger, Dialect::Generic), 2);
    let delimiter =
        "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; END//\nDELIMITER ;\nSELECT 1;";
    assert_eq!(ends(delimiter, Dialect::MySql), 2);
    let dollars =
        "CREATE FUNCTION f() RETURNS int AS $$ BEGIN RETURN 1; END; $$ LANGUAGE plpgsql; SELECT 1;";
    assert_eq!(ends(dollars, Dialect::PostgreSql), 2);
    let oracle = "CREATE PROCEDURE p IS n NUMBER; BEGIN n := 1; END;\n/\nSELECT 1;";
    assert_eq!(ends(oracle, Dialect::Oracle), 2);
    // No routine: a table and a column named as one, and a transaction.
    let table = "CREATE TABLE event (function int, begin int); BEGIN; COMMIT;";
    assert_eq!(ends(table, Dialect::Generic), 3);
}

#[test]
fn what_clients_read_is_no_sql() {
    assert_eq!(
        tokens(
            "\\connect db\nCOPY t (a) FROM stdin;\n1\t'x\n\\.\nSELECT 1;",
            Dialect::PostgreSql
        ),
        [
            "COMMAND \\connect db",
            "WORD COPY",
            "WORD t",
            "L_PAREN (",
            "WORD a",
            "R_PAREN )",
            "WORD FROM",
            "WORD stdin",
            "TERMINATOR ;",
            "DATA 1\t'x\n\\.",
            "WORD SELECT",
            "NUMBER 1",
            "TERMINATOR ;",
        ]
    );
    assert_eq!(
        ends("SELECT 1\nGO\nSELECT 2\nGO 5\n", Dialect::SqlServer),
        2
    );
}
