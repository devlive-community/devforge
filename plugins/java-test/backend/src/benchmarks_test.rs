use std::fs;

use super::*;
use crate::here;

fn result(name: &str, mode: &str, score: f64, error: &Value) -> Value {
    json!({
        "benchmark": name, "mode": mode, "threads": 1, "jdkVersion": "21",
        "primaryMetric": { "score": score, "scoreError": error, "scoreUnit": "ns/op" },
    })
}

#[test]
fn jmh_is_told_what_to_run_and_where_results_go() {
    let options = Options {
        class_name: "a.Sort$Big".into(),
        method_name: "fast".into(),
        quick: true,
        jmh_arguments: vec!["-f".into(), " 2 ".into(), String::new()],
        ..Options::default()
    };
    let args = arguments(&options, Path::new("r.json"), false).join(" ");
    assert_eq!(
        args,
        r"^a\.Sort\.Big\.fast$ -f 1 -wi 3 -w 1s -i 3 -r 1s -f 2 -rf json -rff r.json"
    );
    let all = Options {
        class_name: "a.Sort".into(),
        ..Options::default()
    };
    let args = arguments(&all, Path::new("r.json"), true).join(" ");
    assert_eq!(args, r"^a\.Sort\.[^.]+$ -f 0 -rf json -rff r.json");
}

#[test]
fn a_run_is_compared_with_the_last_that_measured_the_same() {
    let dir = tempfile::tempdir().expect("dir");
    let folder = folder(Some(dir.path()), Path::new("/p")).expect("folder");
    assert_eq!(view(&folder, None).expect("empty")["runs"], json!([]));
    let next = next_file(&folder).expect("file");
    // One that goes on.
    fs::write(&next, "").expect("write");
    let nan = json!("NaN");
    for (run, results) in [
        (
            1,
            json!([
                result("a.B.x", "avgt", 100.0, &json!(1.0)),
                result("a.B.y", "thrpt", 10.0, &json!(1.0))
            ]),
        ),
        (2, json!([result("a.B.x", "avgt", 80.0, &json!(2.0))])),
        (
            3,
            json!([
                result("a.B.x", "avgt", 81.0, &json!(2.0)),
                result("a.B.y", "thrpt", 5.0, &json!(1.0)),
                result("a.B.z", "avgt", 1.0, &nan),
            ]),
        ),
    ] {
        fs::write(file(&folder, run), results.to_string()).expect("write");
    }
    let shown = view(&folder, None).expect("view");
    assert_eq!(shown["run"], "3");
    assert_eq!(shown["runs"].as_array().map(Vec::len), Some(3));
    let rows = &shown["rows"];
    assert_eq!(rows[0]["before"]["score"], 80.0);
    assert_eq!(rows[0]["before"]["verdict"], "within");
    assert_eq!(rows[1]["before"]["verdict"], "worse");
    assert_eq!(rows[1]["before"]["percent"], -50.0);
    assert_eq!(
        (&rows[2]["before"], &rows[2]["error"]),
        (&Value::Null, &Value::Null)
    );
    let second = view(&folder, Some("2")).expect("view");
    assert_eq!(second["rows"][0]["before"]["verdict"], "better");
    assert_eq!(
        change("avgt", (1.0, None), (2.0, None)),
        Some((-50.0, "unknown"))
    );
}

#[test]
fn only_so_many_runs_are_kept() {
    let dir = tempfile::tempdir().expect("dir");
    for run in 0..60 {
        fs::write(file(dir.path(), run), "[]").expect("write");
    }
    fs::write(dir.path().join("notes.txt"), "").expect("write");
    next_file(dir.path()).expect("file");
    assert_eq!(runs(dir.path()).len(), KEPT - 1);
    assert_eq!(runs(dir.path()).last(), Some(&11));
    assert!(dir.path().join("notes.txt").is_file());
}

#[test]
fn jmh_and_what_it_generated_must_be_there() {
    let dir = tempfile::tempdir().expect("dir");
    let code = |path: &[PathBuf]| check(path).expect_err("missing").code().to_string();
    let jar = PathBuf::from("/m2/jmh-core-1.37.jar");
    assert_eq!(code(&[dir.path().into()]), "java-test.no-jmh");
    let path = [dir.path().to_path_buf(), jar];
    assert_eq!(code(&path), "java-test.benchmarks-not-generated");
    fs::create_dir_all(dir.path().join("META-INF")).expect("dir");
    fs::write(dir.path().join(LIST), "").expect("write");
    check(&path).expect("all there");
}

#[test]
fn benchmarks_are_marked_and_found_in_nested_classes() {
    let text = "package a;\nclass Sort {\n  @Benchmark\n  public void x() {}\n  static class Big {\n    @Benchmark public int y() { return 1; }\n  }\n}\n";
    let path = Path::new("Sort.java");
    let places = here::benchmark_places(path, text);
    assert_eq!(
        places,
        [
            json!({ "line": 1, "name": "Sort" }),
            json!({ "line": 3, "name": "Sort.x" }),
            json!({ "line": 4, "name": "Sort.Big" }),
            json!({ "line": 5, "name": "Sort.Big.y" }),
        ]
    );
    assert_eq!(
        here::produce_benchmark(path, text, 5).expect("made")["options"],
        json!({ "className": "a.Sort$Big", "methodName": "y" })
    );
    assert_eq!(here::places(path, text), Vec::<Value>::new());

    let dir = tempfile::tempdir().expect("dir");
    fs::create_dir_all(dir.path().join("a")).expect("dir");
    fs::write(dir.path().join("a/Sort.java"), text).expect("write");
    let root = format!("file://{}", dir.path().display());
    let model = json!({ "modules": { "m": { "kind": "java", "contentRoots": [
        { "sourceRoots": [{ "kind": "main", "path": root }] }] } } });
    let found = locate(&model, "a.Sort.Big.y").expect("found");
    assert_eq!(found, (dir.path().join("a/Sort.java"), Some(6)));
    assert_eq!(locate(&model, "a.None.y"), None);
    let of = model::benchmark_module(&model, "", "a.Sort$Big").expect("module");
    assert_eq!(of, ("m".to_string(), false));
}
