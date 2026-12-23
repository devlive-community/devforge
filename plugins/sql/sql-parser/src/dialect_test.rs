use super::Dialect;

#[test]
fn the_database_is_told_by_what_only_it_writes() {
    let of = Dialect::detect;
    assert_eq!(of("select 1"), Dialect::Generic);
    assert_eq!(
        of("create table `t` (id int) ENGINE=InnoDB"),
        Dialect::MySql
    );
    assert_eq!(of("create table t (id bigserial)"), Dialect::PostgreSql);
    assert_eq!(of("PRAGMA foreign_keys = on;"), Dialect::Sqlite);
    assert_eq!(of("create table t (id varchar2(3))"), Dialect::Oracle);
    assert_eq!(of("select 1\r\nGO\r\nselect 2"), Dialect::SqlServer);
    assert_eq!(Dialect::named("mysql"), Some(Dialect::MySql));
    assert_eq!(Dialect::named("auto"), None);
}
