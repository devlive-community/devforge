use super::*;

const MIGRATION: &[devforge_store::Migration] = &[devforge_store::Migration {
    version: 1,
    sql: "CREATE TABLE ai_agent_session (id INTEGER PRIMARY KEY);
          INSERT INTO ai_agent_session VALUES (1), (2);",
}];
const LEDGER: &[devforge_store::Migration] = &[devforge_store::Migration {
    version: 1,
    sql: TABLE,
}];

fn store() -> Store {
    let store = Store::in_memory().expect("store");
    store.migrate("sessions", MIGRATION).expect("sessions");
    store.migrate("spent", LEDGER).expect("spent");
    store
}

fn usage(input: u64, cache_read: u64, output: u64) -> Usage {
    Usage {
        input,
        cache_read,
        output,
        ..Usage::default()
    }
}

/// The settings of a JSON object.
fn of(settings: Value) -> impl Fn(&str) -> Option<Value> {
    move |key| settings.get(key).cloned()
}

#[test]
fn nothing_is_kept_back_without_a_limit() {
    let store = store();
    Spending::add(&store, 1, "p", "m", &usage(9_000_000, 0, 0));
    let spending = Spending::default();
    let none = of(json!({ DAY_TOKENS: 0, SESSION_COST: 0 }));
    assert_eq!(spending.reached(&store, 1, &none).expect("none"), None);
}

#[test]
fn tokens_count_for_the_session_and_the_day() {
    let store = store();
    let spending = Spending::default();
    let setting = of(json!({ SESSION_TOKENS: 100, DAY_TOKENS: 150 }));
    let reached = |session| spending.reached(&store, session, &setting).expect("read");
    Spending::add(&store, 1, "p", "m", &usage(50, 30, 19));
    assert_eq!(reached(1), None);
    Spending::add(&store, 1, "p", "m", &usage(1, 0, 0));
    let first = reached(1).expect("session");
    assert_eq!(
        (first.span, first.currency.clone(), first.spent, first.limit),
        (Span::Session, None, 100.0, 100.0)
    );
    // As much again, and no more.
    spending.allow(&store, 1, &first).expect("allow");
    assert_eq!(reached(1), None);
    Spending::add(&store, 2, "p", "m", &usage(50, 0, 0));
    let day = reached(1).expect("day");
    assert_eq!((day.span, day.spent), (Span::Day, 150.0));
    spending.allow(&store, 1, &day).expect("allow");
    assert_eq!(reached(2), None, "the day is one for all sessions");
    Spending::add(&store, 1, "p", "m", &usage(100, 0, 0));
    assert_eq!(reached(1).map(|r| r.span), Some(Span::Session));

    // A session that is gone still counts for its day, one of before does not.
    store
        .with(|db| {
            db.execute_batch(
                "DELETE FROM ai_agent_session WHERE id = 1;
                 INSERT INTO ai_agent_spent (at, session, provider, model, usage)
                 VALUES (0, 1, 'p', 'm', '{}'), (0, 2, 'p', 'm', '{}');",
            )
            .map_err(|e| sql_error(&e))
        })
        .expect("delete");
    Spending::add(&store, 2, "p", "m", &usage(0, 0, 1));
    let kept: i64 = store
        .with(|db| {
            db.query_row("SELECT count(*) FROM ai_agent_spent", [], |row| row.get(0))
                .map_err(|e| sql_error(&e))
        })
        .expect("count");
    assert_eq!(kept, 6, "only the old one of the session that is gone went");
}

#[test]
fn money_counts_by_the_users_prices_for_each_currency() {
    let store = store();
    let spending = Spending::default();
    let setting = of(json!({
        SESSION_COST: 2,
        PRICES: {
            "p dear": { "input": 1, "cached": 0.5, "output": 4, "currency": "$" },
            "p near": { "input": 1, "output": 1, "currency": "¥" },
            "p odd": "no price",
        },
    }));
    let reached = || spending.reached(&store, 1, &setting).expect("read");
    Spending::add(&store, 1, "p", "unknown", &usage(9_000_000, 0, 0));
    Spending::add(&store, 1, "p", "near", &usage(1_000_000, 500_000, 0));
    Spending::add(&store, 1, "p", "dear", &usage(500_000, 1_000_000, 0));
    assert_eq!(reached(), None, "1.5 of one and 1 of the other");
    Spending::add(&store, 1, "p", "dear", &usage(0, 0, 250_000));
    let found = reached().expect("reached");
    assert_eq!(found.currency.as_deref(), Some("$"));
    assert!((found.spent - 2.0).abs() < 1e-9, "{found:?}");
}
