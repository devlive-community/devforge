use std::fs;

use super::*;
use crate::programs;

const TESTS: &str = r#"package shop

import (
	"fmt"
	"testing"
)

func TestAdds(t *testing.T) {
	fmt.Print("no line end")
	sum := 40
	t.Run("two more", func(t *testing.T) {
		sum += 2
		t.Run("a/b", func(t *testing.T) {
			t.Errorf("got %d", sum)
		})
	})
	t.Run("ok", func(t *testing.T) {})
}

func TestLeft(t *testing.T) { t.Skip("later") }

func TestSame(t *testing.T) {}

func BenchmarkSum(b *testing.B) {
	for i := 0; i < b.N; i++ {
	}
}
"#;

/// Every test with how it went, and the nodes by id, as the IDE keeps them.
fn read(text: &str) -> (Vec<String>, BTreeMap<String, Value>) {
    let mut nodes: BTreeMap<String, Value> = BTreeMap::new();
    for line in text.lines() {
        let Some((_, event)) = line.split_once("##devforge-test ") else {
            continue;
        };
        let event: Value = serde_json::from_str(event).expect("event");
        let id = event["id"].as_str().expect("id").to_string();
        let node = nodes.entry(id).or_insert_with(|| json!({}));
        for (key, value) in event.as_object().expect("object") {
            node[key] = value.clone();
        }
    }
    let mut tests: Vec<String> = nodes
        .iter()
        .filter(|(_, node)| node["kind"] == "test")
        .map(|(id, node)| {
            assert_eq!(node["event"], "finished", "{id}");
            let name = id.replace(NUL, ": ");
            format!("{name} {}", node["status"].as_str().expect("status"))
        })
        .collect();
    tests.sort();
    (tests, nodes)
}

fn go() -> Option<PathBuf> {
    let go = programs::go("", &programs::variable).ok();
    if go.is_none() {
        eprintln!("skipped: no Go");
    }
    go
}

fn told(go: &Path, project: &Path, packages: &[&str], args: &[&str]) -> String {
    let output = Command::new(go)
        .args(["test", "-json"])
        .args(args)
        .args(packages)
        .current_dir(project)
        .output()
        .expect("go test");
    let folders = list(go, project, project, packages);
    let mut out = Vec::new();
    let mut teller = Teller::new(&mut out, folders.into_iter().collect());
    follow(output.stdout.as_slice(), &mut teller, "");
    String::from_utf8(out).expect("text")
}

#[test]
fn go_test_is_told_as_a_tree() {
    let Some(go) = go() else { return };
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    fs::create_dir_all(project.join("shop")).expect("folder");
    fs::create_dir_all(project.join("broken")).expect("folder");
    fs::write(project.join("go.mod"), "module m\n").expect("write");
    fs::write(project.join("shop/shop_test.go"), TESTS).expect("write");
    let broken = "package broken\n\nimport \"testing\"\n\nfunc TestB(t *testing.T) { gone() }\n";
    fs::write(project.join("broken/b_test.go"), broken).expect("write");

    let text = told(&go, project, &["./..."], &[]);
    let (tests, nodes) = read(&text);
    assert_eq!(
        tests,
        [
            "m/broken:  failed",
            "m/shop: TestAdds/ok passed",
            "m/shop: TestAdds/two_more/a/b failed",
            "m/shop: TestLeft skipped",
            "m/shop: TestSame passed",
        ],
        "{text}"
    );
    assert!(text.contains("no line end"));
    assert!(
        !text.contains("=== RUN") && !text.contains("--- FAIL"),
        "{text}"
    );
    let deep = &nodes["m/shop\0TestAdds/two_more/a/b"];
    assert_eq!(deep["name"], "a/b");
    assert_eq!(deep["parent"], "m/shop\0TestAdds/two_more");
    assert_eq!(deep["message"], "got 42");
    assert_eq!(
        deep["location"],
        location(&project.join("shop"), "TestAdds")
    );
    assert_eq!(nodes["m/shop\0TestAdds"]["kind"], "suite");
    assert_eq!(nodes["m/shop\0TestAdds"]["status"], "failed");
    let build = nodes["m/broken\0"]["message"].as_str().expect("message");
    assert_eq!(build, "undefined: gone");

    // Benchmarks run only when no test failed.
    let args = ["-run=^$", "-bench=^BenchmarkSum$", "-benchtime=10x"];
    let text = told(&go, project, &["./shop"], &args);
    let (tests, _) = read(&text);
    assert_eq!(tests, ["m/shop: BenchmarkSum passed"], "{text}");
}

#[test]
fn a_program_that_ends_in_a_test_fails_it() {
    let mut out = Vec::new();
    let mut teller = Teller::new(&mut out, HashMap::new());
    for line in [
        r#"{"Action":"run","Test":"TestA"}"#,
        r#"{"Action":"output","Test":"TestA","Output":"panic: no\n"}"#,
        r#"not JSON"#,
        r#"{"Action":"fail"}"#,
    ] {
        teller.line(line, "m");
    }
    let text = String::from_utf8(out).expect("text");
    let (tests, nodes) = read(&text);
    assert_eq!(tests, ["m: TestA failed"]);
    assert_eq!(nodes["m\0TestA"]["message"], "panic: no");
    assert_eq!(nodes["m"]["status"], "failed");
    assert!(text.contains("not JSON\n"));
}
