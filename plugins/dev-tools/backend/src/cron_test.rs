use super::*;

/// The first runs of `text` after Friday 2026-01-30 10:07:30.
fn runs(dialect: Dialect, text: &str, count: usize) -> Vec<String> {
    let now: ZonedDateTime = "2026-01-30T10:07:30[UTC]".parse().expect("a time");
    match explained(text, dialect, &now) {
        Ok(answer) => answer["next"]
            .as_array()
            .expect("runs")
            .iter()
            .take(count)
            .map(|run| run["at"].as_str().expect("a time").to_string())
            .collect(),
        Err(error) => vec![error.code().to_string()],
    }
}

#[test]
fn crontab_lines_run_when_cron_does() {
    use Dialect::Unix;
    assert_eq!(
        runs(Unix, "*/15 9-17 * * MON-FRI", 2),
        ["2026-01-30 10:15:00", "2026-01-30 10:30:00"]
    );
    assert_eq!(runs(Unix, "0 0 * * 7", 1), ["2026-02-01 00:00:00"]);
    assert_eq!(
        runs(Unix, "@monthly", 2),
        ["2026-02-01 00:00:00", "2026-03-01 00:00:00"]
    );
    // Either of the two day fields will do.
    assert_eq!(
        runs(Unix, "0 0 13 * 5", 3),
        [
            "2026-02-06 00:00:00",
            "2026-02-13 00:00:00",
            "2026-02-20 00:00:00"
        ]
    );
    assert_eq!(runs(Unix, "0 0 29 2 *", 1), ["2028-02-29 00:00:00"]);
    assert!(runs(Unix, "0 0 31 2 *", 1).is_empty());
}

#[test]
fn spring_and_quartz_have_their_own_days() {
    use Dialect::{Quartz, Spring};
    assert_eq!(
        runs(Spring, "0 0 0 L * *", 2),
        ["2026-01-31 00:00:00", "2026-02-28 00:00:00"]
    );
    assert_eq!(
        runs(Spring, "0 0 0 LW * *", 2),
        ["2026-02-27 00:00:00", "2026-03-31 00:00:00"]
    );
    // 1 February 2026 is a Sunday, 15 February too.
    assert_eq!(runs(Spring, "0 0 0 1W * *", 1), ["2026-02-02 00:00:00"]);
    assert_eq!(runs(Spring, "0 0 0 15W * ?", 1), ["2026-02-16 00:00:00"]);
    assert_eq!(
        runs(Spring, "0 0 0 ? * 5L", 2),
        ["2026-02-27 00:00:00", "2026-03-27 00:00:00"]
    );
    assert_eq!(runs(Spring, "0 0 0 ? * MON#2", 1), ["2026-02-09 00:00:00"]);
    // Both day fields must fit, unlike in crontab.
    assert_eq!(
        runs(Spring, "0 0 0 13 * FRI", 2),
        ["2026-02-13 00:00:00", "2026-03-13 00:00:00"]
    );
    assert_eq!(
        runs(Spring, "5/20 * * * * *", 2),
        ["2026-01-30 10:07:45", "2026-01-30 10:08:05"]
    );
    // 6 is Friday to Quartz, and Saturday to Spring.
    assert_eq!(runs(Quartz, "0 0 12 ? * 6", 1), ["2026-01-30 12:00:00"]);
    assert_eq!(runs(Spring, "0 0 12 ? * 6", 1), ["2026-01-31 12:00:00"]);
    assert_eq!(
        runs(Quartz, "0 0 12 ? * SAT-SUN 2027", 1),
        ["2027-01-02 12:00:00"]
    );
    assert_eq!(runs(Quartz, "0 0 12 L-2 * ?", 1), ["2026-02-26 12:00:00"]);
}

#[test]
fn what_is_wrong_is_said() {
    use Dialect::{Quartz, Spring, Unix};
    assert_eq!(runs(Unix, "0 0 * *", 1), ["tools.cron-count"]);
    assert_eq!(runs(Spring, "0 0 * * *", 1), ["tools.cron-count"]);
    assert_eq!(runs(Quartz, "0 0 12 * * *", 1), ["tools.cron-question"]);
    for text in [
        "60 * * * *",
        "* * L * *",
        "*/0 * * * *",
        "5-1 * * * *",
        "5/10 * * * *",
        "+5 * * * *",
        ", * * * *",
    ] {
        assert_eq!(runs(Unix, text, 1), ["tools.cron-field"], "{text}");
    }
    assert_eq!(runs(Spring, "0 0 0 32W * *", 1), ["tools.cron-field"]);
    assert_eq!(runs(Spring, "0 0 0 ? * 2#6", 1), ["tools.cron-field"]);
}

#[test]
fn fields_say_what_they_take() {
    let now: ZonedDateTime = "2026-01-30T10:07:30[UTC]".parse().expect("a time");
    let answer = explained("0 0/20 * ? * 2,L", Dialect::Quartz, &now).expect("right");
    let fields = answer["fields"].as_array().expect("fields");
    assert_eq!(fields[1]["values"], json!([0, 20, 40]));
    assert_eq!(fields[2]["every"], true);
    assert_eq!(fields[5]["values"], json!([1, 6]));
}

#[test]
fn clocks_that_change_give_no_run_twice() {
    let now: ZonedDateTime = "2026-03-28T23:00:00[Europe/Berlin]"
        .parse()
        .expect("a time");
    let answer = explained("30 1-4 * * *", Dialect::Unix, &now).expect("right");
    let at: Vec<&str> = answer["next"]
        .as_array()
        .expect("runs")
        .iter()
        .filter_map(|r| r["at"].as_str())
        .take(3)
        .collect();
    assert_eq!(
        at,
        [
            "2026-03-29 01:30:00",
            "2026-03-29 03:30:00",
            "2026-03-29 04:30:00"
        ]
    );
}
