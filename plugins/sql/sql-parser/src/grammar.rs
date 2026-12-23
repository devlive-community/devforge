//! The grammar: statements up to their terminators, and in them names, brackets, queries and
//! the tables used.

use devforge_parser_kit::{CompletedMarker, Marker, Parser};
use devforge_sql_syntax::SyntaxKind;
use devforge_sql_syntax::kinds::{
    ALIAS, ALTER_TABLE, COLUMN_DEF, COMMA, COMMAND, CREATE_OBJECT, CREATE_TABLE, CTE, DATA,
    DATA_TYPE, DOT, L_PAREN, NAME, OTHER_STATEMENT, PARENS, QUOTED_NAME, R_PAREN, SEMICOLON,
    STRING, SUBQUERY, TABLE_BODY, TABLE_CONSTRAINT, TABLE_REF, TERMINATOR, WORD,
};

use crate::is_reserved;

const TOO_DEEP: &str = "sql.too-deep";
const UNEXPECTED_CLOSE: &str = "sql.unexpected-parenthesis";
/// How far after `CREATE` the word that says what is created may be.
const AHEAD: usize = 24;

pub fn script(p: &mut Parser<'_>) {
    while !p.at_end() {
        if at_end_of_statement(p) {
            p.bump_any();
        } else {
            statement(p);
        }
    }
}

fn at_end_of_statement(p: &Parser<'_>) -> bool {
    p.at_end() || matches!(p.current(), TERMINATOR | COMMAND | DATA)
}

/// Whether the token `n` places ahead is the word `word`.
fn nth_word(p: &Parser<'_>, n: usize, word: &str) -> bool {
    p.nth_at(n, WORD) && p.nth_text(n).eq_ignore_ascii_case(word)
}

fn at_word(p: &Parser<'_>, word: &str) -> bool {
    nth_word(p, 0, word)
}

fn nth_any(p: &Parser<'_>, n: usize, words: &[&str]) -> bool {
    p.nth_at(n, WORD) && words.iter().any(|w| p.nth_text(n).eq_ignore_ascii_case(w))
}

fn eat_word(p: &mut Parser<'_>, word: &str) -> bool {
    let at = at_word(p, word);
    if at {
        p.bump_any();
    }
    at
}

/// Consumes `words` when all of them come next.
fn eat_words(p: &mut Parser<'_>, words: &[&str]) -> bool {
    let all = words.iter().enumerate().all(|(n, w)| nth_word(p, n, w));
    if all {
        for _ in words {
            p.bump_any();
        }
    }
    all
}

/// Whether a name can start `n` places ahead.
fn nth_name(p: &Parser<'_>, n: usize) -> bool {
    p.nth_at(n, QUOTED_NAME) || p.nth_at(n, WORD) && !is_reserved(p.nth_text(n))
}

fn statement(p: &mut Parser<'_>) {
    let m = p.start();
    let kind = if at_word(p, "CREATE") {
        create(p)
    } else if at_word(p, "ALTER") && nth_word(p, 1, "TABLE") {
        alter_table(p)
    } else {
        Elements::query().read(p);
        OTHER_STATEMENT
    };
    // What the statement's own grammar left, up to its end. A closing bracket here closes one
    // that an earlier statement opened and that ended with it.
    while !at_end_of_statement(p) {
        Elements::rest().read(p);
        if p.at(R_PAREN) {
            p.error(UNEXPECTED_CLOSE);
            p.bump_any();
        }
    }
    m.complete(p, kind);
}

/// Reads `name`, `schema.name` and longer. After a dot any word is a name, but one that means
/// something to SQL and stands apart is what follows a name still being typed.
fn name(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    p.bump_any();
    while p.at(DOT) {
        let joined = p.nth_joined(0);
        p.bump_any();
        let named = p.at(QUOTED_NAME)
            || p.at(WORD) && (joined || !is_reserved(p.nth_text(0)) && !p.nth_column(0).1);
        if !named {
            break;
        }
        p.bump_any();
    }
    m.complete(p, NAME)
}

/// What a statement or a pair of brackets holds, token by token.
#[derive(Clone, Copy)]
struct Elements {
    /// Its words name tables where a query's do (`FROM`, `JOIN`…).
    query: bool,
    /// It is at the start of a statement or query, where `WITH` and `UPDATE` can stand.
    start: bool,
    /// Stops at a comma.
    list: bool,
}

impl Elements {
    fn query() -> Self {
        Self {
            query: true,
            start: true,
            list: false,
        }
    }

    fn rest() -> Self {
        Self {
            start: false,
            ..Self::query()
        }
    }

    fn brackets() -> Self {
        Self {
            query: false,
            start: false,
            list: false,
        }
    }

    fn item() -> Self {
        Self {
            list: true,
            ..Self::brackets()
        }
    }

    /// Reads up to the statement's end, a closing bracket of a group around, or, in a list, a
    /// comma. A closing bracket nothing opened is reported and passed over.
    fn read(self, p: &mut Parser<'_>) {
        let mut start = self.start;
        while !at_end_of_statement(p) && !(self.list && p.at(COMMA)) {
            if p.at(R_PAREN) {
                if p.nth_paired(0) {
                    break;
                }
                p.error(UNEXPECTED_CLOSE);
                p.bump_any();
                continue;
            }
            let was_start = std::mem::take(&mut start);
            match p.current() {
                L_PAREN => {
                    parens(p);
                    // `WITH … AS (…) UPDATE t` and `(SELECT …) UNION …`.
                    start = self.start;
                }
                SEMICOLON => {
                    p.bump_any();
                    start = self.query;
                }
                WORD if self.query => start = self.word(p, was_start),
                WORD if !nth_name(p, 0) => p.bump_any(),
                WORD | QUOTED_NAME => {
                    name(p);
                }
                _ => p.bump_any(),
            }
        }
    }

    /// Reads a word of a query and, when it is one that tables follow, them. Whether a
    /// statement can start after it.
    fn word(self, p: &mut Parser<'_>, start: bool) -> bool {
        if start && at_word(p, "WITH") {
            p.bump_any();
            eat_word(p, "RECURSIVE");
            while nth_name(p, 0) {
                cte(p);
                if !p.eat(COMMA) {
                    break;
                }
            }
            return true;
        }
        if nth_any(
            p,
            0,
            &["BEGIN", "THEN", "ELSE", "LOOP", "DO", "EXPLAIN", "ANALYZE"],
        ) {
            p.bump_any();
            return true;
        }
        if start && at_word(p, "UPDATE") {
            p.bump_any();
            while nth_any(p, 0, &["LOW_PRIORITY", "IGNORE", "ONLY"]) {
                p.bump_any();
            }
            table_refs(p);
            return false;
        }
        if nth_word(p, 0, "DISTINCT") && nth_word(p, 1, "FROM") {
            p.bump_any();
            p.bump_any();
            return false;
        }
        if nth_any(p, 0, &["FROM", "JOIN", "STRAIGHT_JOIN"]) {
            p.bump_any();
            while nth_any(p, 0, &["LATERAL", "ONLY"]) {
                p.bump_any();
            }
            table_refs(p);
            return false;
        }
        if at_word(p, "USING") && nth_name(p, 1) {
            p.bump_any();
            table_refs(p);
            return false;
        }
        if nth_any(p, 0, &["INTO", "TABLE", "REFERENCES"]) {
            let list = at_word(p, "TABLE");
            p.bump_any();
            eat_words(p, &["IF", "EXISTS"]);
            loop {
                if !nth_name(p, 0) {
                    break;
                }
                // The columns after `INSERT INTO t` are the table's.
                table_ref(p);
                if !(list && p.eat(COMMA)) {
                    break;
                }
            }
            return false;
        }
        if nth_name(p, 0) {
            name(p);
        } else {
            p.bump_any();
        }
        false
    }
}

/// `a, b AS x, (SELECT …) y`.
fn table_refs(p: &mut Parser<'_>) {
    while nth_name(p, 0) || p.at(L_PAREN) {
        table_ref(p);
        if !p.at(COMMA) {
            break;
        }
        p.bump_any();
        while nth_any(p, 0, &["LATERAL", "ONLY"]) {
            p.bump_any();
        }
    }
}

fn table_ref(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(L_PAREN) {
        parens(p);
    } else {
        name(p);
    }
    alias(p);
    m.complete(p, TABLE_REF);
}

fn alias(p: &mut Parser<'_>) {
    let says_as = at_word(p, "AS") && (nth_name(p, 1) || p.nth_at(1, STRING));
    if !says_as && !nth_name(p, 0) {
        return;
    }
    let m = p.start();
    if says_as {
        p.bump_any();
    }
    if p.at(STRING) {
        p.bump_any();
    } else {
        name(p);
    }
    m.complete(p, ALIAS);
}

fn cte(p: &mut Parser<'_>) {
    let m = p.start();
    name(p);
    if p.at(L_PAREN) {
        parens(p);
    }
    if eat_word(p, "AS") {
        eat_word(p, "NOT");
        eat_word(p, "MATERIALIZED");
        if p.at(L_PAREN) {
            parens(p);
        }
    }
    m.complete(p, CTE);
}

/// What brackets hold: a query, or anything else.
fn parens(p: &mut Parser<'_>) {
    let m = p.start();
    let mut inner = 1;
    while p.nth_at(inner, L_PAREN) && inner < AHEAD {
        inner += 1;
    }
    let query = nth_any(
        p,
        inner,
        &[
            "SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "VALUES", "TABLE",
        ],
    );
    let elements = if query {
        Elements::query()
    } else {
        Elements::brackets()
    };
    group(p, |p| elements.read(p));
    m.complete(p, if query { SUBQUERY } else { PARENS });
}

/// `(`, what `inside` reads, and `)`.
fn group(p: &mut Parser<'_>, inside: impl FnOnce(&mut Parser<'_>)) {
    let group = p.open(L_PAREN);
    if p.nested(inside).is_none() {
        p.error(TOO_DEEP);
        while !p.at_close(&group) && !at_end_of_statement(p) {
            p.bump_any();
        }
    }
    p.close(group, R_PAREN);
}

/// `CREATE …`: what it creates is said by the first word of a few; the words before it
/// (`OR REPLACE`, `UNIQUE`, `DEFINER = …`) are passed over.
fn create(p: &mut Parser<'_>) -> SyntaxKind {
    const OBJECTS: &[&str] = &[
        "TABLE",
        "VIEW",
        "INDEX",
        "FUNCTION",
        "PROCEDURE",
        "TRIGGER",
        "SEQUENCE",
        "TYPE",
        "SCHEMA",
        "DATABASE",
        "EVENT",
        "PACKAGE",
        "DOMAIN",
        "EXTENSION",
        "ROLE",
        "USER",
        "SYNONYM",
        "POLICY",
        "RULE",
        "TABLESPACE",
        "AGGREGATE",
    ];
    let at = (1..AHEAD)
        .take_while(|&n| !matches!(p.nth(n), TERMINATOR | COMMAND | SyntaxKind::EOF))
        .find(|&n| nth_any(p, n, OBJECTS));
    let Some(at) = at else {
        p.bump_any();
        return CREATE_OBJECT;
    };
    for _ in 0..at {
        p.bump_any();
    }
    let table = at_word(p, "TABLE");
    let index = at_word(p, "INDEX");
    p.bump_any();
    eat_word(p, "BODY");
    eat_word(p, "CONCURRENTLY");
    eat_words(p, &["IF", "NOT", "EXISTS"]);
    if nth_name(p, 0) {
        name(p);
    }
    if table {
        if p.at(L_PAREN) && !nth_any(p, 1, &["SELECT", "WITH"]) {
            table_body(p);
        }
        return CREATE_TABLE;
    }
    // `… ON table`, of an index or a trigger.
    while !at_end_of_statement(p) && !p.at(L_PAREN) {
        if nth_any(p, 0, &["AS", "BEGIN", "RETURNS", "SELECT"]) {
            break;
        }
        if at_word(p, "ON") && nth_name(p, 1) {
            p.bump_any();
            eat_word(p, "ONLY");
            let m = p.start();
            name(p);
            m.complete(p, TABLE_REF);
            break;
        }
        p.bump_any();
    }
    if index {
        Elements::brackets().read(p);
    } else {
        Elements::query().read(p);
    }
    CREATE_OBJECT
}

fn table_body(p: &mut Parser<'_>) {
    let m = p.start();
    group(p, |p| {
        while !at_end_of_statement(p) && !(p.at(R_PAREN) && p.nth_paired(0)) {
            if p.at(COMMA) {
                p.bump_any();
                continue;
            }
            table_item(p);
        }
    });
    m.complete(p, TABLE_BODY);
}

fn table_item(p: &mut Parser<'_>) {
    if at_constraint(p) {
        let m = p.start();
        constraint(p, m);
    } else if p.at(QUOTED_NAME) || p.at(WORD) {
        column(p);
    } else {
        Elements::item().read(p);
    }
}

/// Whether a table's constraint comes next, and not a column named `key` or `index`.
fn at_constraint(p: &Parser<'_>) -> bool {
    if nth_any(p, 0, &["KEY", "INDEX", "FULLTEXT", "SPATIAL", "PERIOD"]) {
        return p.nth_at(1, L_PAREN)
            || nth_any(p, 1, &["KEY", "INDEX"])
            || (p.nth_at(1, QUOTED_NAME) || p.nth_at(1, WORD))
                && (p.nth_at(2, L_PAREN) && !sizes_a_type(p, 1) || nth_word(p, 2, "USING"));
    }
    nth_any(
        p,
        0,
        &[
            "CONSTRAINT",
            "PRIMARY",
            "FOREIGN",
            "UNIQUE",
            "CHECK",
            "EXCLUDE",
            "LIKE",
        ],
    )
}

/// Whether `word(` `n` places ahead reads as a type with its size: `varchar(20)`.
fn sizes_a_type(p: &Parser<'_>, n: usize) -> bool {
    p.nth_at(n, WORD) && !p.nth_at(n + 2, WORD) && !p.nth_at(n + 2, QUOTED_NAME)
}

fn constraint(p: &mut Parser<'_>, m: Marker) {
    while !at_end_of_statement(p) && !p.at(COMMA) && !(p.at(R_PAREN) && p.nth_paired(0)) {
        if at_word(p, "REFERENCES") {
            references(p);
        } else if p.at(L_PAREN) {
            parens(p);
        } else if nth_name(p, 0) && !nth_any(p, 0, &["KEY", "INDEX"]) {
            name(p);
        } else {
            p.bump_any();
        }
    }
    m.complete(p, TABLE_CONSTRAINT);
}

fn references(p: &mut Parser<'_>) {
    p.bump_any();
    if nth_name(p, 0) {
        let m = p.start();
        name(p);
        m.complete(p, TABLE_REF);
    }
}

/// `name type …`. The name may be any word: databases let many keywords name a column.
fn column(p: &mut Parser<'_>) {
    let m = p.start();
    let named = p.start();
    p.bump_any();
    named.complete(p, NAME);
    if p.at(WORD) && !is_reserved(p.nth_text(0)) || p.at(QUOTED_NAME) {
        let ty = p.start();
        p.bump_any();
        // `double precision`, `character varying`, `timestamp with time zone`.
        while nth_any(
            p,
            0,
            &[
                "PRECISION",
                "VARYING",
                "UNSIGNED",
                "SIGNED",
                "ZEROFILL",
                "LARGE",
                "OBJECT",
            ],
        ) {
            p.bump_any();
        }
        while p.at(DOT) {
            p.bump_any();
            if p.at(WORD) || p.at(QUOTED_NAME) {
                p.bump_any();
            }
        }
        if p.at(L_PAREN) {
            parens(p);
        }
        for zone in [["WITH", "TIME", "ZONE"], ["WITHOUT", "TIME", "ZONE"]] {
            eat_words(p, &zone);
        }
        nth_any(p, 0, &["UNSIGNED"]).then(|| p.bump_any());
        ty.complete(p, DATA_TYPE);
    }
    while !at_end_of_statement(p) && !p.at(COMMA) && !(p.at(R_PAREN) && p.nth_paired(0)) {
        if at_word(p, "REFERENCES") {
            references(p);
        } else {
            match p.current() {
                L_PAREN => parens(p),
                R_PAREN => {
                    p.error(UNEXPECTED_CLOSE);
                    p.bump_any();
                }
                _ => p.bump_any(),
            }
        }
    }
    m.complete(p, COLUMN_DEF);
}

/// `ALTER TABLE t ADD COLUMN c type, …`.
fn alter_table(p: &mut Parser<'_>) -> SyntaxKind {
    p.bump_any();
    p.bump_any();
    eat_words(p, &["IF", "EXISTS"]);
    eat_word(p, "ONLY");
    if nth_name(p, 0) {
        let m = p.start();
        name(p);
        m.complete(p, TABLE_REF);
    }
    while !at_end_of_statement(p) {
        if !eat_word(p, "ADD") {
            Elements::item().read(p);
            if !p.eat(COMMA) {
                break;
            }
            continue;
        }
        let says_column = eat_word(p, "COLUMN");
        eat_words(p, &["IF", "NOT", "EXISTS"]);
        if p.at(L_PAREN) {
            table_body(p);
        } else if says_column && (p.at(WORD) || p.at(QUOTED_NAME))
            || !at_constraint(p) && (nth_name(p, 0))
        {
            column(p);
        }
    }
    ALTER_TABLE
}
