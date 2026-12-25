use super::*;

/// What the IDE hears when `text` is written for `built`, a line for each event.
fn heard(built: &[Built], first: Option<Suite>, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut teller = Teller::new(&mut out, Path::new("/work"), built);
    if let Some(first) = first {
        teller.begin(first);
    }
    follow(text.as_bytes(), &mut teller);
    teller.end(false);
    events(&String::from_utf8(out).expect("text"))
}

fn events(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix(devforge_native::tests::MARKER))
        .map(|line| {
            let event: Value = serde_json::from_str(line).expect("json");
            let id = event["id"].as_str().expect("an id").replace(NUL, "|");
            let status = event["status"].as_str().unwrap_or("+");
            let message = event["message"].as_str().unwrap_or_default();
            format!("{status} {id} {message}").trim_end().to_string()
        })
        .collect()
}

fn library() -> Built {
    Built {
        program: "/work/target/debug/deps/my_shop-1a".into(),
        folder: "/work".into(),
        package: "my-shop".into(),
        target: Target::Lib,
        root: "/work/src/lib.rs".into(),
    }
}

#[test]
fn what_the_harness_writes_becomes_a_tree() {
    let text = "   Compiling my-shop v0.1.0
     Running unittests src/lib.rs (target/debug/deps/my_shop-1a)

running 5 tests
test tests::later ... ignored, slow
test tests::adds ... ok
test tests::differs ... FAILED
test tests::gone ... FAILED
test tests::panics - should panic ... ok

failures:

---- tests::differs stdout ----
said

thread 'tests::differs' (74) panicked at src/lib.rs:12:38:
assertion `left == right` failed: sum
  left: 2
 right: 3
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- tests::gone stdout ----
Error: \"no\"


failures:
    tests::differs

test result: FAILED. 2 passed; 2 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests my_shop

running 1 test
test src/lib.rs - add (line 2) ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.60s
";
    assert_eq!(
        heard(&[library()], None, text),
        [
            "+ my-shop|--lib|",
            "+ my-shop|--lib|tests::later",
            "skipped my-shop|--lib|tests::later slow",
            "+ my-shop|--lib|tests::adds",
            "passed my-shop|--lib|tests::adds",
            "+ my-shop|--lib|tests::differs",
            "+ my-shop|--lib|tests::gone",
            "+ my-shop|--lib|tests::panics",
            "passed my-shop|--lib|tests::panics",
            "failed my-shop|--lib|tests::differs assertion `left == right` failed: sum",
            "failed my-shop|--lib|tests::gone Error: \"no\"",
            "failed my-shop|--lib|",
            "+ my-shop|--doc|",
            "+ my-shop|--doc|src/lib.rs - add (line 2)",
            "passed my-shop|--doc|src/lib.rs - add (line 2)",
            "passed my-shop|--doc|",
        ]
    );
}

#[test]
fn a_test_that_writes_or_ends_the_program_is_told_too() {
    let suite = || Some(Suite::of(&library(), Path::new("/work")));
    assert_eq!(
        heard(&[], suite(), "test a ... said\nok\ntest b ... "),
        [
            "+ my-shop|--lib|",
            "+ my-shop|--lib|a",
            "passed my-shop|--lib|a",
            "+ my-shop|--lib|b",
            "failed my-shop|--lib|b",
            "failed my-shop|--lib|",
        ]
    );
    // Nothing is shown of a program without tests.
    assert!(heard(&[], suite(), "running 0 tests\n").is_empty());
}

#[test]
fn cargo_builds_and_runs_tests() {
    let cargo =
        devforge_native::programs::find("cargo", "", &[], &devforge_native::programs::variable);
    let cargo = cargo.expect("no choice").expect("Cargo runs this test");
    let dir = tempfile::tempdir().expect("a folder");
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, text).expect("written");
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
    );
    write("src/lib.rs", "#[test]\nfn one() {}\n");
    write(
        "tests/api.rs",
        "#[test]\nfn two() { assert!(false, \"why\") }\n",
    );
    write("src/main.rs", "fn main() {}\n");
    let mut job = Job {
        project: dir.path().to_path_buf(),
        cargo,
        folder: dir.path().to_path_buf(),
        flags: vec!["--offline".into()],
        tests: true,
        ..Job::default()
    };
    let programs = build(&job).expect("ran").expect("built");
    let targets: Vec<String> = programs.iter().map(|one| one.target.flags()).collect();
    assert_eq!(targets.len(), 3, "{targets:?}");
    let wanted = ["two".to_string(), "--exact".into()];
    let has: Vec<&Built> = programs
        .iter()
        .filter(|one| has_tests(one, &wanted))
        .collect();
    assert_eq!(has.len(), 1);
    assert_eq!(has[0].target, Target::Test("api".into()));
    assert_ne!(work(&job).expect("ran"), 0);
    job.tests = false;
    let programs = build(&job).expect("ran").expect("built");
    assert_eq!(programs[0].target, Target::Bin("demo".into()));
}
