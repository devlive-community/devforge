use std::process::Command;

use super::*;
use crate::programs;

const MINITEST: &str = "require 'minitest/autorun'

module Shop
  class OrderTest < Minitest::Test
    def test_total
      puts 'said'
      assert_equal 4, 2 + 2
    end

    def test_differs
      assert_equal 5, 4
    end

    def test_later
      skip 'not yet'
    end
  end
end
";

const SPEC: &str = "RSpec.describe Shop::Order, type: :model do
  describe '#total' do
    it 'adds', slow: true do
      expect(1).to eq 1
    end
    it(\"x #{1}\") { }
    context 'when free' do
      it('is 0') { expect(0).to eq 0 }
    end
  end
end
";

fn asked(path: &str, text: &str) -> Vec<(usize, String)> {
    let all = found(Path::new(path), text).into_iter();
    all.map(|test| (test.line, test.asked)).collect()
}

#[test]
fn tests_are_found_in_files() {
    let of = |all: &[(usize, &str)]| -> Vec<(usize, String)> {
        all.iter()
            .map(|(line, name)| (*line, (*name).to_string()))
            .collect()
    };
    assert_eq!(
        asked("order_test.rb", MINITEST),
        of(&[
            (3, "Shop::OrderTest"),
            (4, "Shop::OrderTest#test_total"),
            (9, "Shop::OrderTest#test_differs"),
            (13, "Shop::OrderTest#test_later"),
        ])
    );
    let rails = "class UserTest < ActiveSupport::TestCase\n  test \"has a  name\" do\n  end\nend\n";
    assert_eq!(
        asked("user_test.rb", rails),
        of(&[(0, "UserTest"), (1, "UserTest#test_has_a_name")])
    );
    assert_eq!(
        asked("order_spec.rb", SPEC),
        of(&[
            (0, "Shop::Order"),
            (1, "Shop::Order#total"),
            (2, "Shop::Order#total adds"),
            (6, "Shop::Order#total when free"),
            (7, "Shop::Order#total when free is 0"),
        ])
    );
}

/// The events of a run of `text` with the installed Ruby; none without one or its gem.
fn events(text: &str, gem: &str, options: TestOptions, only: &[&str]) -> Option<Vec<Value>> {
    let (_, ruby) = programs::all().into_iter().next()?;
    let has = Command::new(&ruby)
        .args(["-r", gem, "-e", "exit!"])
        .output()
        .ok()?;
    if !has.status.success() {
        return None;
    }
    let dir = tempfile::tempdir().expect("project");
    let project = dir.path();
    std::fs::create_dir(project.join("test")).expect("folder");
    std::fs::write(project.join("test/order_test.rb"), text).expect("file");
    let only: Vec<String> = only.iter().map(ToString::to_string).collect();
    let run = tests(project, &options, &only, &ruby, &project.join("data it")).expect("a run");
    let args = run["args"].as_array().expect("arguments").iter();
    let said = Command::new(&ruby)
        .args(args.map(|arg| arg.as_str().expect("text")))
        .envs(
            run["env"]
                .as_object()
                .expect("variables")
                .iter()
                .map(|(name, value)| (name.clone(), value.as_str().expect("text").to_string())),
        )
        .current_dir(run["cwd"].as_str().expect("folder"))
        .output()
        .expect("a run");
    let text = String::from_utf8_lossy(&said.stdout).into_owned();
    let lines = text
        .lines()
        .filter_map(|line| line.strip_prefix("##devforge-test "));
    let mut events: Vec<Value> = lines
        .map(|l| serde_json::from_str(l).expect("JSON"))
        .collect();
    assert!(
        !events.is_empty(),
        "{text}{}",
        String::from_utf8_lossy(&said.stderr)
    );
    // Tests run in any order.
    events.sort_by_key(|event| (event["id"].to_string(), event["event"] == "finished"));
    Some(events)
}

fn ended(events: &[Value]) -> Vec<(String, String)> {
    let ended = events.iter().filter(|event| event["event"] == "finished");
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    ended
        .map(|e| (text(&e["id"]), text(&e["status"])))
        .collect()
}

fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
        .collect()
}

fn of_file(test: &str) -> TestOptions {
    TestOptions {
        file: "test/order_test.rb".into(),
        test: test.into(),
        ..TestOptions::default()
    }
}

#[test]
fn minitest_tells_of_each_test() {
    let Some(all) = events(MINITEST, "minitest", TestOptions::default(), &[]) else {
        return;
    };
    assert_eq!(
        ended(&all),
        pairs(&[
            ("Shop::OrderTest", "failed"),
            ("Shop::OrderTest#test_differs", "failed"),
            ("Shop::OrderTest#test_later", "skipped"),
            ("Shop::OrderTest#test_total", "passed"),
        ])
    );
    let failed = &all[3];
    assert_eq!(failed["message"], "Expected: 5", "{failed}");
    assert!(
        failed["trace"]
            .as_str()
            .is_some_and(|t| t.contains("order_test.rb:11")),
        "{failed}"
    );
    let place = locate(&all[2]["location"]);
    // The project is gone by now.
    assert!(place.is_err());
    assert_eq!(all[2]["location"]["class"], "Shop::OrderTest");

    let one = events(
        MINITEST,
        "minitest",
        of_file("Shop::OrderTest#test_total"),
        &[],
    );
    assert_eq!(ended(&one.expect("a run")).len(), 2);
    let again = events(
        MINITEST,
        "minitest",
        of_file(""),
        &["Shop::OrderTest#test_differs"],
    );
    assert_eq!(ended(&again.expect("a run")).len(), 2);
}

#[test]
fn test_unit_tells_of_each_test() {
    let text = MINITEST
        .replace("minitest/autorun", "test/unit")
        .replace("Minitest::Test", "Test::Unit::TestCase")
        .replace("skip", "omit");
    let Some(all) = events(&text, "test/unit", of_file(""), &[]) else {
        return;
    };
    assert_eq!(
        ended(&all),
        pairs(&[
            ("Shop::OrderTest", "failed"),
            ("Shop::OrderTest#test_differs", "failed"),
            ("Shop::OrderTest#test_later", "skipped"),
            ("Shop::OrderTest#test_total", "passed"),
        ])
    );
    let one = events(
        &text,
        "test/unit",
        of_file("Shop::OrderTest#test_total"),
        &[],
    );
    assert_eq!(ended(&one.expect("a run")).len(), 2);
    let class = events(&text, "test/unit", of_file("Shop::OrderTest"), &[]);
    assert_eq!(ended(&class.expect("a run")).len(), 4);
}

#[test]
fn rspec_and_bundler_are_asked_the_way_they_take() {
    let dir = tempfile::tempdir().expect("project");
    let project = dir.path();
    std::fs::create_dir(project.join("spec")).expect("folder");
    std::fs::write(project.join("spec/order_spec.rb"), SPEC).expect("file");
    std::fs::write(project.join("Gemfile"), "").expect("file");
    let options = TestOptions {
        file: "spec/order_spec.rb".into(),
        test: "Shop::Order#total adds".into(),
        ..TestOptions::default()
    };
    let ruby = Path::new("/x/bin/ruby");
    let args = |only: &[String]| {
        let run = tests(project, &options, only, ruby, &project.join("data")).expect("a run");
        let args = run["args"].as_array().expect("arguments").clone();
        args.into_iter()
            .filter_map(|a| a.as_str().map(ToString::to_string))
            .collect::<Vec<_>>()
    };
    let path = project.join("spec/order_spec.rb").display().to_string();
    assert_eq!(args(&[])[..4], ["-S", "bundle", "exec", "rspec"]);
    assert_eq!(
        args(&[])[8..],
        ["--example", "Shop::Order#total adds", path.as_str()]
    );
    assert_eq!(
        args(&["./spec/order_spec.rb[1:1]".into()])[8..],
        ["./spec/order_spec.rb[1:1]"]
    );

    let at = json!({ "file": path, "names": ["Shop::Order", "#total", "adds"] });
    assert_eq!(locate(&at).expect("a place")["line"], 3);
}

fn folder(project: &Path, path: &str, files: &[&str]) -> TestFolder {
    TestFolder {
        project: project.to_path_buf(),
        path: project.join(path),
        files: files.iter().map(|file| project.join(file)).collect(),
    }
}

#[test]
fn a_folder_of_tests_is_run() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    std::fs::create_dir_all(project.join("test/unit")).expect("folder");
    std::fs::write(project.join("test/unit/order_test.rb"), MINITEST).expect("written");
    std::fs::write(project.join("test/unit/order_spec.rb"), SPEC).expect("written");
    let made = |file: &str| produce_folder(&folder(project, "test/unit", &[file]));
    assert_eq!(
        made("test/unit/order_test.rb"),
        Some(json!({ "name": "test/unit", "options": { "file": "test/unit" } }))
    );
    assert_eq!(
        made("test/unit/order_spec.rb").expect("tests")["options"]["framework"],
        "rspec"
    );
    let options = TestOptions {
        file: "test".into(),
        ..TestOptions::default()
    };
    let Some(all) = events(MINITEST, "minitest", options, &[]) else {
        return;
    };
    assert_eq!(ended(&all).len(), 4);
}
