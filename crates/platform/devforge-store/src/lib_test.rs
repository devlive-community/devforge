use devforge_base::Error;
use rusqlite::params;

use super::{Migration, Store, open_database, sql_error};

const NOTES: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);",
    },
    Migration {
        version: 2,
        sql: "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
    },
];

#[test]
fn migrates_namespaces_independently_and_idempotently() {
    let store = Store::in_memory().expect("store");
    store.migrate("notes", &NOTES[..1]).expect("v1");
    assert_eq!(store.schema_version("notes").expect("version"), 1);
    store.migrate("notes", NOTES).expect("v2");
    store.migrate("notes", NOTES).expect("again");
    assert_eq!(store.schema_version("notes").expect("version"), 2);
    assert_eq!(store.schema_version("other").expect("version"), 0);

    store
        .with(|conn| {
            conn.execute("INSERT INTO notes(body, pinned) VALUES ('hi', 1)", [])
                .map_err(|err| sql_error(&err))
        })
        .expect("insert");
}

#[test]
fn refuses_databases_from_newer_versions() {
    let store = Store::in_memory().expect("store");
    store.migrate("notes", NOTES).expect("v2");
    let error = store.migrate("notes", &NOTES[..1]).expect_err("too new");
    assert_eq!(error.code(), "store.schema.too-new");
}

#[test]
fn rejects_out_of_order_migrations() {
    let store = Store::in_memory().expect("store");
    let gap = [Migration {
        version: 2,
        sql: "SELECT 1;",
    }];
    assert_eq!(
        store.migrate("x", &gap).expect_err("gap").code(),
        "store.migration.out-of-order"
    );
}

#[test]
fn a_failing_migration_rolls_back_entirely() {
    let store = Store::in_memory().expect("store");
    let broken = [
        Migration {
            version: 1,
            sql: "CREATE TABLE a (x INTEGER);",
        },
        Migration {
            version: 2,
            sql: "THIS IS NOT SQL;",
        },
    ];
    let error = store.migrate("broken", &broken).expect_err("broken");
    assert_eq!(error.code(), "store.migration.failed");
    assert_eq!(store.schema_version("broken").expect("version"), 0);
    let table_exists: i64 = store
        .with(|conn| {
            conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'a'",
                [],
                |row| row.get(0),
            )
            .map_err(|err| sql_error(&err))
        })
        .expect("query");
    assert_eq!(table_exists, 0);
}

#[test]
fn transactions_roll_back_on_error() {
    let store = Store::in_memory().expect("store");
    store.migrate("notes", NOTES).expect("migrate");
    let result: devforge_base::Result<()> = store.transaction(|tx| {
        tx.execute("INSERT INTO notes(body) VALUES (?1)", params!["lost"])
            .map_err(|err| sql_error(&err))?;
        Err(Error::new("test.abort"))
    });
    assert_eq!(result.expect_err("aborted").code(), "test.abort");
    let count: i64 = store
        .with(|conn| {
            conn.query_row("SELECT count(*) FROM notes", [], |row| row.get(0))
                .map_err(|err| sql_error(&err))
        })
        .expect("count");
    assert_eq!(count, 0);
}

#[test]
fn persists_to_disk_with_wal() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested/app.db");
    {
        let store = Store::open(&path).expect("open");
        store.migrate("notes", NOTES).expect("migrate");
        store
            .with(|conn| {
                conn.execute("INSERT INTO notes(body) VALUES ('kept')", [])
                    .map_err(|err| sql_error(&err))
            })
            .expect("insert");
    }
    let reopened = Store::open(&path).expect("reopen");
    let body: String = reopened
        .with(|conn| {
            conn.query_row("SELECT body FROM notes", [], |row| row.get(0))
                .map_err(|err| sql_error(&err))
        })
        .expect("select");
    assert_eq!(body, "kept");
    let mode: String = reopened
        .with(|conn| {
            conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .map_err(|err| sql_error(&err))
        })
        .expect("pragma");
    assert_eq!(mode, "wal");
}

/// What eight do at the same time with a new database, many times over.
fn together(work: impl Fn(&std::path::Path) + Sync) {
    for _ in 0..25 {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("new.db");
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    work(&path);
                });
            }
        });
    }
}

#[test]
fn many_may_open_a_new_database_at_once() {
    together(|path| {
        let connection = open_database(path, |setup| {
            setup.execute_batch("CREATE TABLE IF NOT EXISTS notes (body TEXT NOT NULL);")?;
            let known = setup
                .prepare("SELECT 1 FROM pragma_table_info('notes') WHERE name = 'pinned'")?
                .exists([])?;
            if known {
                return Ok(());
            }
            setup.execute_batch("ALTER TABLE notes ADD COLUMN pinned INTEGER;")
        })
        .expect("opens");
        connection
            .execute("INSERT INTO notes (body, pinned) VALUES ('a', 1)", [])
            .expect("writes");
    });
}

#[test]
fn many_may_migrate_a_new_store_at_once() {
    together(|path| {
        let store = Store::open(path).expect("opens");
        store.migrate("notes", NOTES).expect("migrates");
    });
}

#[test]
fn a_setup_that_fails_leaves_nothing() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("a.db");
    let failed = open_database(&path, |setup| {
        setup.execute_batch("CREATE TABLE notes (body TEXT); nonsense;")
    });
    assert!(failed.is_err());
    open_database(&path, |setup| {
        setup.execute_batch("CREATE TABLE notes (body TEXT);")
    })
    .expect("the table is not there");
}
