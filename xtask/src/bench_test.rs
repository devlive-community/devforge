use super::*;

fn budget(id: &str, mean_us: f64, p95_us: Option<f64>) -> Budget {
    Budget {
        id: id.to_string(),
        mean_us,
        p95_us,
        note: String::new(),
    }
}

fn measured(mean_ns: f64, p95_ns: f64) -> Measured {
    Measured { mean_ns, p95_ns }
}

#[test]
fn budgets_parse_and_ids_are_unique() {
    let budgets = parse_budgets(
        "[[budget]]\nid = \"text/a\"\nmean_us = 50\n\n[[budget]]\nid = \"web/b\"\nmean_us = 1\np95_us = 2\nnote = \"n\"\n",
    )
    .expect("budgets");
    assert_eq!(
        budgets,
        [
            budget("text/a", 50.0, None),
            Budget {
                note: "n".into(),
                ..budget("web/b", 1.0, Some(2.0))
            }
        ]
    );
    let twice =
        parse_budgets("[[budget]]\nid = \"a\"\nmean_us = 1\n[[budget]]\nid = \"a\"\nmean_us = 2\n");
    assert!(twice.expect_err("duplicate").contains("twice"));
}

#[test]
fn the_shipped_budgets_parse() {
    let text = std::fs::read_to_string(crate::shell::repo_root().join("perf-budgets.toml"))
        .expect("perf-budgets.toml");
    assert!(!parse_budgets(&text).expect("budgets").is_empty());
}

#[test]
fn criterion_results_give_the_mean_and_the_95th_percentile_per_iteration() {
    let estimates = r#"{"mean":{"point_estimate":12.5,"standard_error":0.1}}"#;
    // Twenty samples of 1..=20 ns per iteration, at different iteration counts.
    let iters: Vec<f64> = (1..=20).map(f64::from).collect();
    let times: Vec<f64> = (1..=20).map(|i| f64::from(i * i)).collect();
    let sample = serde_json::json!({ "iters": iters, "times": times }).to_string();
    let result = criterion_result(estimates, &sample).expect("result");
    assert_eq!(result, measured(12.5, 20.0));
    assert!(criterion_result("{}", &sample).is_err());
}

#[test]
fn web_results_are_read_by_id() {
    let results =
        web_results(r#"{"benchmarks":[{"id":"editor-web/a","meanNs":10,"p95Ns":12,"samples":3}]}"#)
            .expect("results");
    assert_eq!(results.get("editor-web/a"), Some(&measured(10.0, 12.0)));
}

#[test]
fn rows_compare_with_budgets_and_the_baseline() {
    let budgets = [
        budget("ok", 1.0, None),
        budget("slow-mean", 1.0, None),
        budget("slow-p95", 1.0, Some(2.0)),
        budget("slower", 1.0, None),
        budget("regressed", 1.0, None),
        budget("missing", 1.0, None),
    ];
    let results: Results = [
        ("ok", measured(500.0, 900.0)),
        ("slow-mean", measured(1_500.0, 1_600.0)),
        ("slow-p95", measured(500.0, 2_500.0)),
        ("slower", measured(530.0, 600.0)),
        ("regressed", measured(600.0, 700.0)),
    ]
    .into_iter()
    .map(|(id, m)| (id.to_string(), m))
    .collect();
    let baseline: Results = ["ok", "slower", "regressed"]
        .into_iter()
        .map(|id| (id.to_string(), measured(500.0, 600.0)))
        .collect();
    let rows = evaluate(&budgets, &results, Some(&baseline));
    let statuses: Vec<Status> = rows.iter().map(|row| row.status).collect();
    assert_eq!(
        statuses,
        [
            Status::Ok,
            Status::OverBudget,
            Status::OverBudget,
            Status::Slower,
            Status::Regressed,
            Status::Missing
        ]
    );
    assert_eq!(rows[0].change, Some(0.0));
    assert_eq!(rows[1].change, None);

    let markdown = report(&rows, "macos-aarch64");
    assert!(markdown.contains("## Editor benchmarks (macos-aarch64)"));
    assert!(
        markdown
            .contains("| `regressed` | 600.0 ns | 700.0 ns | 1.00 µs | +20.0 % | **regressed** |")
    );
    assert!(markdown.contains("| `missing` | — | — | 1.00 µs | — | **missing** |"));
    assert!(markdown.contains("1.00 µs (p95 2.00 µs)"));
}

#[test]
fn times_are_shown_in_a_readable_unit() {
    assert_eq!(format_ns(12.34), "12.3 ns");
    assert_eq!(format_ns(1_500.0), "1.50 µs");
    assert_eq!(format_ns(2_500_000.0), "2.50 ms");
}
