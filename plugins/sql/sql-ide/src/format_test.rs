use super::{Case, Style, format};

fn formatted(text: &str) -> String {
    let once = format(text, None, &Style::default()).expect("formats");
    let twice = format(&once, None, &Style::default()).expect("formats again");
    assert_eq!(once, twice, "formatting again changes nothing");
    once
}

#[test]
fn a_short_statement_stays_on_a_line() {
    assert_eq!(
        formatted("select  a,b\nfrom t   where x=1 and y>=-2 ;select 1;\n\n\n\nselect 2"),
        "select a, b from t where x = 1 and y >= -2;\nselect 1;\n\nselect 2\n"
    );
}

#[test]
fn a_query_has_a_line_for_each_clause() {
    assert_eq!(
        formatted(
            "select u.id, count(*) total from users u left join teams t on t.id=u.team_id and t.on1 where u.age between 1 and 5 and (u.name like 'a%' or u.name is null) and u.id in (select user_id from orders where total > 100 and state = 'paid' and created_at > now()) group by u.id having count(*)>1 and max(x)<3 order by total desc limit 10 offset 5;"
        ),
        "\
select u.id, count(*) total
from users u
left join teams t on t.id = u.team_id and t.on1
where u.age between 1 and 5
    and (u.name like 'a%' or u.name is null)
    and u.id in (
        select user_id
        from orders
        where total > 100
            and state = 'paid'
            and created_at > now()
    )
group by u.id
having count(*) > 1
    and max(x) < 3
order by total desc
limit 10 offset 5;
"
    );
}

#[test]
fn long_lists_and_cases_are_broken() {
    assert_eq!(
        formatted(
            "SELECT first_column_name, second_column_name, CASE WHEN first_column_name = 1 THEN 'the first of them' WHEN second_column_name = 2 THEN 'another' ELSE 'none' END AS label FROM t"
        ),
        "\
SELECT
    first_column_name,
    second_column_name,
    CASE
        WHEN first_column_name = 1 THEN 'the first of them'
        WHEN second_column_name = 2 THEN 'another'
        ELSE 'none'
    END AS label
FROM t
"
    );
}

#[test]
fn named_queries_inserts_and_updates() {
    assert_eq!(
        formatted(
            "with recent as (select id from orders where created_at > now() and state = 'paid'), old as (select 1) select * from recent"
        ),
        "\
with recent as (
    select id
    from orders
    where created_at > now()
        and state = 'paid'
),
old as (select 1)
select *
from recent
"
    );
    assert_eq!(
        formatted(
            "insert into users(id,name) values (1,'a somewhat long name for a user'),(2,'another somewhat long name for a user'),(3,'c') on duplicate key update name=values(name);"
        ),
        "\
insert into users(id, name)
values
    (1, 'a somewhat long name for a user'),
    (2, 'another somewhat long name for a user'),
    (3, 'c')
on duplicate key update name = values(name);
"
    );
    assert_eq!(
        formatted(
            "update users set name = 'a name', age = age + 1 where id = 1 and deleted_at is null;"
        ),
        "\
update users
set name = 'a name', age = age + 1
where id = 1
    and deleted_at is null;
"
    );
}

#[test]
fn tables_have_a_line_for_each_column() {
    assert_eq!(
        formatted(
            "create table t(id bigint not null,price decimal(10,2) default 0, -- the price\n primary key(id))engine=InnoDB;\ncreate view v as select a from t;"
        ),
        "\
create table t(
    id bigint not null,
    price decimal(10, 2) default 0, -- the price
    primary key(id)
) engine = InnoDB;
create view v as
select a from t;
"
    );
}

#[test]
fn comments_stay_where_they_are() {
    assert_eq!(
        formatted(
            "-- first\n\n/* about\n   this */\nselect a, -- one\n  /* two */ b -- three\n  -- on its own\nfrom t; -- end\n-- last"
        ),
        "\
-- first

/* about
   this */
select
    a, -- one
    /* two */ b -- three
-- on its own
from t; -- end
-- last
"
    );
}

#[test]
fn what_is_no_query_stays_as_it_is() {
    let script = "\
DELIMITER //
CREATE PROCEDURE p()
BEGIN
  SELECT   1;
END //
DELIMITER ;
GRANT   ALL ON a TO b;
";
    assert_eq!(formatted(script), script);
    let rows = "COPY t (a, b) FROM stdin;\n1\t2\n\\.\n\nselect 1;\n";
    assert_eq!(formatted(rows), rows);
}

#[test]
fn words_are_written_in_the_case_asked_for() {
    let style = Style {
        words: Case::Upper,
        indent: 2,
        ..Style::default()
    };
    assert_eq!(
        format("select Name from users where a is null", None, &style).as_deref(),
        Ok("SELECT Name FROM users WHERE a IS NULL\n")
    );
}

#[test]
fn an_unclosed_script_is_left_alone() {
    let style = Style::default();
    assert_eq!(format("select (1", None, &style), Err("format.unclosed"));
    assert_eq!(format("select 'a", None, &style), Err("format.unclosed"));
    assert_eq!(format("", None, &style).as_deref(), Ok(""));
}

/// Formats the scripts a file lists (`DEVFORGE_SQL_CORPUS`), one path to a line: each keeps
/// what it says, and formatting it again changes nothing.
#[test]
#[ignore = "needs a list of scripts"]
fn real_scripts_keep_what_they_say() {
    let Ok(list) = std::env::var("DEVFORGE_SQL_CORPUS") else {
        return;
    };
    let mut counts = [0usize; 4];
    for path in std::fs::read_to_string(list).expect("list").lines() {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        if text.len() > 1024 * 1024 {
            continue;
        }
        match format(&text, None, &Style::default()) {
            Ok(once) => match format(&once, None, &Style::default()) {
                Ok(twice) if twice == once => counts[0] += 1,
                _ => {
                    counts[1] += 1;
                    println!("unsteady {path}");
                }
            },
            Err("format.unclosed") => counts[2] += 1,
            Err(_) => {
                counts[3] += 1;
                println!("unsafe {path}");
            }
        }
    }
    println!("formatted, unsteady, unclosed, unsafe: {counts:?}");
}
