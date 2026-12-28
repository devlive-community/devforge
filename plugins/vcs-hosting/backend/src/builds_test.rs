use serde_json::json;

use super::*;

fn api(service: Service, host: &str) -> Api {
    Api::new(service, host, None, None)
}

#[test]
fn each_service_is_asked_at_its_addresses() {
    let github = api(Service::GitHub, "github.com");
    let url = |call: Result<Call>| call.expect("call").url;
    assert_eq!(
        url(github.builds("o/r", Some(Of::Branch("fix/a b")))),
        "https://api.github.com/repos/o/r/actions/runs?per_page=100&branch=fix%2Fa%20b"
    );
    assert_eq!(
        url(github.log("o/r", "7")),
        "https://api.github.com/repos/o/r/actions/jobs/7/logs"
    );
    let again = github.run_again("o/r", "5").expect("call");
    assert_eq!(again.method, "POST");
    assert!(again.url.ends_with("/actions/runs/5/rerun-failed-jobs"));

    let gitlab = api(Service::GitLab, "gitlab.com");
    assert_eq!(
        url(gitlab.builds("g/s/p", None)),
        "https://gitlab.com/api/v4/projects/g%2Fs%2Fp/pipelines?per_page=100"
    );
    assert!(url(gitlab.jobs("g/p", "9")).ends_with("/pipelines/9/jobs?per_page=100"));
    assert!(url(gitlab.log("g/p", "3")).ends_with("/jobs/3/trace"));
    assert!(url(gitlab.stop_build("g/p", "9")).ends_with("/pipelines/9/cancel"));

    let gitee = api(Service::Gitee, "gitee.com").builds("o/r", None);
    assert_eq!(
        gitee.expect_err("none").code(),
        "vcs-hosting.builds-unsupported"
    );
    let escaped = github.jobs("o/r", "5/../../x").expect_err("not an id");
    assert_eq!(escaped.code(), "vcs-hosting.build-invalid");
}

#[test]
fn builds_and_jobs_are_read_from_both_services() {
    let runs = json!({ "total_count": 1, "workflow_runs": [{
        "id": 30_433_642_i64, "name": "CI", "display_title": "Fix it", "run_number": 562,
        "head_branch": "dev", "head_sha": "acb5", "event": "push", "status": "completed",
        "conclusion": "timed_out", "html_url": "https://x/1",
        "created_at": "2026-12-28T08:00:00Z", "updated_at": "2026-12-28T08:09:00Z",
    }] });
    let found = builds(Service::GitHub, &runs);
    assert_eq!((found[0].id.as_str(), found[0].number), ("30433642", 562));
    assert_eq!(found[0].state, "failed");
    assert_eq!(found[0].title, "Fix it");

    let pipelines =
        json!([{ "id": 47, "iid": 12, "status": "manual", "ref": "main", "sha": "a91" }]);
    let found = builds(Service::GitLab, &pipelines);
    assert_eq!((found[0].number, found[0].state), (12, "waiting"));

    let answer = json!({ "jobs": [{
        "id": 1, "name": "test (macos)", "status": "completed", "conclusion": "failure",
        "steps": [
            { "name": "Set up job", "status": "completed", "conclusion": "success" },
            { "name": "cargo test", "status": "completed", "conclusion": "failure" },
        ],
    }] });
    assert_eq!(jobs(Service::GitHub, &answer)[0].failed_step, "cargo test");

    let answer = json!([
        { "id": 8, "name": "deploy", "stage": "deploy", "status": "created" },
        { "id": 7, "name": "build", "stage": "build", "status": "running" },
    ]);
    let found = jobs(Service::GitLab, &answer);
    let names: Vec<_> = found.iter().map(|j| (j.name.as_str(), j.state)).collect();
    assert_eq!(names, [("build", "running"), ("deploy", "queued")]);
}

fn read(service: Service, log: &str) -> Vec<(String, &'static str)> {
    let (lines, _) = lines(service, log);
    lines.into_iter().map(|l| (l.text, l.kind)).collect()
}

#[test]
fn a_github_log_loses_its_times_colors_and_marks() {
    let log = "\u{feff}2026-12-28T08:00:00.1234567Z ##[group]Run cargo test\n\
        2026-12-28T08:00:00.1234567Z \u{1b}[36;1mcargo test\u{1b}[0m\n\
        2026-12-28T08:00:00.1234567Z ##[endgroup]\n\
        2026-12-28T08:00:01.1234567Z\n\
        2026-12-28T08:00:01.1234567Z ##[error]Process completed with exit code 101.\n";
    assert_eq!(
        read(Service::GitHub, log),
        [
            ("Run cargo test".to_string(), "group"),
            ("cargo test".to_string(), ""),
            (String::new(), ""),
            ("Process completed with exit code 101.".to_string(), "error"),
        ]
    );
}

#[test]
fn a_gitlab_log_shows_its_sections_and_the_last_of_an_overwritten_line() {
    let log = "section_start:1560896352:step_script\r\u{1b}[0K\u{1b}[36;1mExecuting the script\u{1b}[0;m\n\
        10%\r50%\r100%\r\n\
        section_end:1560896353:step_script\r\u{1b}[0K\n\
        section_start:1560896353:get_sources[collapsed=true]\r\u{1b}[0K\n\
        \u{1b}[31;1mERROR: Job failed: exit code 1\n";
    assert_eq!(
        read(Service::GitLab, log),
        [
            ("Executing the script".to_string(), "group"),
            ("100%".to_string(), ""),
            ("get sources".to_string(), "group"),
            ("ERROR: Job failed: exit code 1".to_string(), "error"),
        ]
    );
}

#[test]
fn only_the_end_of_a_long_log_is_kept() {
    let log: String = (0..MAX_LINES + 3).map(|n| format!("{n}\n")).collect();
    let (lines, cut) = lines(Service::GitLab, &log);
    assert!(cut);
    assert_eq!(lines.len(), MAX_LINES);
    assert_eq!(lines[0].text, "3");
}

#[test]
fn the_builds_of_a_commit_are_told_together() {
    let run = |id: u64, name: &str, sha: &str, conclusion: &str| json!({ "id": id, "name": name, "head_sha": sha, "event": "push", "status": "completed", "conclusion": conclusion });
    let answer = json!({ "workflow_runs": [
        run(4, "ci", "a", "success"),
        run(3, "docs", "a", "skipped"),
        run(2, "ci", "a", "failure"),
        run(1, "ci", "b", "failure"),
    ] });
    let told = checks(builds(Service::GitHub, &answer));
    let ids = |sha: &str| {
        told[sha]
            .builds
            .iter()
            .map(|b| b.id.clone())
            .collect::<Vec<_>>()
    };
    // The older run of the same workflow no longer counts.
    assert_eq!(
        (told["a"].state, ids("a")),
        ("success", vec!["4".into(), "3".into()])
    );
    assert_eq!((told["b"].state, ids("b")), ("failed", vec!["1".into()]));
}
