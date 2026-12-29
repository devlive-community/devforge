use std::process::Command;

use super::*;

const SPEC: &str = "local Order = require 'order'
describe(\"Order (new)\", function()
  it('adds up', function() assert.equal(4, 2 + 2) end)
  describe('when free', function()
    it('is 0', function() assert.equal(0, 1) end)
  end)
  pending('later', function() end)
  it('says ' .. 1, function() end)
end)
";

#[test]
fn tests_are_found_in_specs() {
    let of = |path: &str| -> Vec<(usize, String)> {
        let all = found(Path::new(path), SPEC).into_iter();
        all.map(|test| (test.line, test.asked)).collect()
    };
    let expected = [
        (1, "Order (new)"),
        (2, "Order (new) adds up"),
        (3, "Order (new) when free"),
        (4, "Order (new) when free is 0"),
    ];
    let expected = expected.map(|(line, name)| (line, name.to_string()));
    assert_eq!(of("spec/order_spec.lua"), expected);
    assert!(of("order.lua").is_empty());
}

#[test]
fn busted_is_asked_the_way_it_takes() {
    let dir = tempfile::tempdir().expect("project");
    let project = dir.path();
    std::fs::create_dir(project.join("spec")).expect("folder");
    std::fs::write(project.join("spec/order_spec.lua"), SPEC).expect("file");
    let program = project.join(if cfg!(windows) {
        "busted.exe"
    } else {
        "busted"
    });
    std::fs::write(&program, "").expect("file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let all = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&program, all).expect("a program");
    }
    let options = TestOptions {
        file: "spec/order_spec.lua".into(),
        test: "Order (new) when free".into(),
        program: program.display().to_string(),
        ..TestOptions::default()
    };
    let args = |only: &[String]| {
        let run = tests(project, &options, only, &project.join("data")).expect("a run");
        assert_eq!(run["cwd"], json!(project));
        run["args"][1].as_str().unwrap_or_default().to_string()
    };
    assert_eq!(args(&[]), "--filter=^Order %(new%) when free");
    assert_eq!(args(&["a-b".into()]), "--filter=^a%-b$");

    let path = project.join("spec/order_spec.lua");
    let at = json!({ "file": path, "names": ["Order (new)", "when free", "is 0"] });
    assert_eq!(locate(&at).expect("a place")["line"], 5);
}

/// Stands in for busted: tells the handler of a group with three tests.
const BUSTED: &str = r#"
local heard = {}
package.preload["busted"] = function()
  return { subscribe = function(what, f) heard[table.concat(what, " ")] = f end }
end
package.preload["busted.outputHandlers.base"] = function() return function() return {} end end
dofile(arg[1])({})
local trace = { source = "@/w/a_spec.lua" }
local group = { name = 'a "b"', descriptor = "describe", trace = trace }
heard["describe start"](group)
for _, one in ipairs { { "x", "success" }, { "y", "failure" }, { "z", "pending" } } do
  local test = { name = one[1], descriptor = "it", trace = trace, duration = 0.002 }
  heard["test start"](test, group)
  if one[2] == "failure" then heard["failure"](test, group, "no\nmore", { traceback = "at 3" }) end
  heard["test end"](test, group, one[2])
end
heard["describe end"](group)
"#;

#[test]
fn the_handler_tells_of_each_test() {
    let dir = tempfile::tempdir().expect("folder");
    let (handler, busted) = (dir.path().join("tests.lua"), dir.path().join("busted.lua"));
    std::fs::write(&handler, HANDLER).expect("file");
    std::fs::write(&busted, BUSTED).expect("file");
    for (_, lua) in programs::all() {
        let said = Command::new(&lua)
            .arg(&busted)
            .arg(&handler)
            .output()
            .expect("a run");
        let text = String::from_utf8_lossy(&said.stdout).into_owned();
        let lines = text
            .lines()
            .filter_map(|line| line.strip_prefix("##devforge-test "));
        let events: Vec<Value> = lines
            .map(|l| serde_json::from_str(l).expect("JSON"))
            .collect();
        assert_eq!(
            events.len(),
            8,
            "{text}{}",
            String::from_utf8_lossy(&said.stderr)
        );
        assert_eq!(events[1]["parent"], "a \"b\"");
        assert_eq!(
            events[1]["location"],
            json!({ "file": "/w/a_spec.lua", "names": ["a \"b\"", "x"] })
        );
        assert_eq!(events[4]["message"], "no");
        assert_eq!(events[4]["trace"], "no\nmore\nat 3");
        let ended: Vec<&str> = [2, 4, 6, 7]
            .map(|at| events[at]["status"].as_str().unwrap_or_default())
            .into();
        assert_eq!(ended, ["passed", "failed", "skipped", "failed"]);
    }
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
    std::fs::create_dir_all(project.join("spec/unit")).expect("folder");
    std::fs::write(project.join("spec/unit/order_spec.lua"), SPEC).expect("written");
    let made = produce_folder(&folder(project, "spec/unit", &["spec/unit/order_spec.lua"]));
    assert_eq!(
        made,
        Some(json!({ "name": "spec/unit", "options": { "file": "spec/unit" } }))
    );
}
