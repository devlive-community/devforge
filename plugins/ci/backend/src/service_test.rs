use super::*;
use crate::{answer, on_disk};

struct Repository {
    dir: tempfile::TempDir,
}

impl Repository {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("dir");
        for (name, text) in files {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("made");
            std::fs::write(path, text).expect("written");
        }
        Self { dir }
    }

    /// The answer for `name` with `text`, the cursor at `|`.
    fn ask(&self, name: &str, text: &str, method: &str, new_name: &str) -> Value {
        let offset = text.find('|').expect("a cursor");
        let text = text.replacen('|', "", 1);
        let path = self.dir.path().join(name);
        answer(&path, &text, method, offset, new_name, &on_disk).expect("answered")
    }

    fn labels(&self, name: &str, text: &str) -> Vec<String> {
        let found = self.ask(name, text, "completion", "");
        let items = found["items"].as_array().cloned().unwrap_or_default();
        let label = |i: &Value| i["label"].as_str().map(str::to_string);
        items.iter().filter_map(label).collect()
    }
}

const CI: &str = ".github/workflows/ci.yml";
const REUSED: &str = "name: Reused\non:\n  workflow_call:\n    inputs:\n      env: { description: Where to, type: string }\n      more: { type: string }\n    outputs: { url: { value: x } }\njobs:\n  go: { steps: [{ run: \"${{ inputs.env }} ${{ secrets.DEPLOY_KEY }}\" }] }\n";
const ACTION: &str = "name: Setup\ninputs: { version: { default: '1' } }\noutputs: { path: { value: x } }\nruns: { using: composite, steps: [] }\n";

fn github() -> Repository {
    Repository::new(&[
        (".github/workflows/reused.yml", REUSED),
        (".github/actions/setup/action.yml", ACTION),
    ])
}

const HEAD: &str = "on: push\nenv: { TOP: a }\njobs:\n  build:\n    name: Build it\n    outputs: { tag: x }\n    steps:\n      - id: meta\n        run: echo \"version=1\" >> \"$GITHUB_OUTPUT\"\n      - id: set\n        uses: ./.github/actions/setup\n  test:\n    needs: build\n    env: { OWN: b }\n    strategy: { matrix: { os: [a] } }\n    steps:\n      - id: first\n      - run: ";

fn in_test(text: &str) -> Vec<String> {
    github().labels(CI, &format!("{HEAD}{text}"))
}

#[test]
fn expressions_complete_what_the_job_knows() {
    assert_eq!(in_test("${{ needs.| }}"), ["build"]);
    assert_eq!(in_test("${{ needs.|"), ["build"]);
    assert_eq!(in_test("${{ needs.build.| }}"), ["outputs", "result"]);
    assert_eq!(in_test("${{ needs.build.outputs.t| }}"), ["tag"]);
    assert_eq!(in_test("${{ steps.| }}"), ["first"]);
    assert_eq!(in_test("${{ matrix.| }}"), ["os"]);
    assert_eq!(in_test("${{ env.| }}"), ["OWN", "TOP"]);
    assert_eq!(in_test("${{ secrets.| }}"), ["GITHUB_TOKEN", "DEPLOY_KEY"]);
    assert!(in_test("${{ gith|").contains(&"github".to_string()));
    assert!(in_test("${{ 'needs.| }}").is_empty());
    assert!(in_test("a\n        if: needs.|").contains(&"build".to_string()));
}

#[test]
fn outputs_of_steps_come_from_scripts_and_actions() {
    let more = |text: &str| {
        let head = HEAD.split("  test:").next().unwrap_or_default();
        github().labels(CI, &format!("{head}      - run: {text}"))
    };
    assert_eq!(more("${{ steps.meta.outputs.| }}"), ["version"]);
    assert_eq!(more("${{ steps.set.outputs.| }}"), ["path"]);
}

#[test]
fn jobs_files_and_inputs_complete_as_values() {
    let jobs = "jobs:\n  a: { needs: b }\n  b:\n    needs: |\n  c: {}\n  d: {}\n";
    // `a` waits for `b` already.
    assert_eq!(github().labels(CI, jobs), ["c", "d"]);
    let list = "jobs:\n  a: {}\n  b:\n    needs: [a, |]\n  c: {}\n";
    assert_eq!(github().labels(CI, list), ["c"]);
    let uses = "jobs:\n  a:\n    uses: ./|\n";
    assert_eq!(
        github().labels(CI, uses),
        ["./.github/workflows/reused.yml"]
    );
    let uses = "jobs:\n  a:\n    steps:\n      - uses: ./|\n";
    assert_eq!(github().labels(CI, uses), ["./.github/actions/setup"]);
    let with = "jobs:\n  a:\n    uses: ./.github/workflows/reused.yml\n    with:\n      more: 1\n      |\n";
    let found = github().ask(CI, with, "completion", "");
    assert_eq!(found["items"][0]["insert"], "env: ");
    assert_eq!(found["items"][0]["detail"], "Where to");
    assert_eq!(found["items"].as_array().map(Vec::len), Some(1));
}

#[test]
fn names_lead_to_where_they_are_declared() {
    let repository = github();
    let text = format!("{HEAD}${{{{ needs.bui|ld.result }}}}");
    let found = repository.ask(CI, &text, "definition", "");
    let start = HEAD.find("build:").expect("the job");
    assert_eq!(found[0]["start"], start);
    let found = repository.ask(CI, &text, "references", "");
    assert_eq!(found.as_array().map(Vec::len), Some(3));
    let hover = repository.ask(CI, &text, "hover", "");
    let shown = hover["markdown"].as_str().unwrap_or_default();
    assert!(
        shown.starts_with("````yaml\nbuild:\n  name: Build it\n"),
        "{shown}"
    );

    let text = "jobs:\n  a:\n    uses: ./.github/work|flows/reused.yml\n";
    let found = repository.ask(CI, text, "definition", "");
    let path = found[0]["path"].as_str().unwrap_or_default();
    assert!(Path::new(path).ends_with("workflows/reused.yml"), "{path}");
}

#[test]
fn an_input_is_renamed_where_it_is_given_too() {
    let caller = "jobs:\n  a:\n    uses: ./.github/workflows/reused.yml\n    with: { env: x }\n";
    let repository = github();
    std::fs::write(repository.dir.path().join(CI), caller).expect("written");
    let text = REUSED.replace("inputs.env", "inputs.e|nv");
    let file = ".github/workflows/reused.yml";
    let found = repository.ask(file, &text, "rename", "target");
    assert_eq!(found["changes"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        found["changes"][0]["edits"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(found["changes"][1]["edits"][0]["old"], "env");
    assert_eq!(found["conflicts"][0]["key"], "rename.callers");
    let found = repository.ask(file, &text, "rename", "more");
    assert_eq!(found["conflicts"][0]["key"], "rename.exists");
    let found = repository.ask(file, &text, "rename", "a b");
    assert_eq!(found["problem"], "rename.invalid-name");
}

#[test]
fn a_gitlab_pipeline_answers_over_its_files() {
    let main = "include: /ci/common.yml\nbuild:\n  extends: .base\n  stage: compile\ntest:\n  needs: [build]\n  script: x\n";
    let common = "stages: [compile, check]\n.base: { script: a }\n";
    let repository = Repository::new(&[(".gitlab-ci.yml", main), ("ci/common.yml", common)]);
    let labels = |text: &str| repository.labels(".gitlab-ci.yml", text);
    let with = |more: &str| format!("{main}new:\n  {more}");
    assert_eq!(
        labels(&with("stage: |")),
        ["compile", "check", ".pre", ".post"]
    );
    assert_eq!(labels(&with("extends: |")), [".base", "build", "test"]);
    assert_eq!(labels(&with("needs: [|]")), ["build", "test"]);
    assert_eq!(labels(&with("needs:\n    - job: |")), ["build", "test"]);
    assert_eq!(labels("include:\n  - local: |\n"), ["/ci/common.yml"]);

    let text = common.replace(".base", ".b|ase");
    let found = repository.ask("ci/common.yml", &text, "references", "");
    assert_eq!(found.as_array().map(Vec::len), Some(2));
    let found = repository.ask("ci/common.yml", &text, "rename", ".shared base");
    assert_eq!(found["changes"].as_array().map(Vec::len), Some(2));
    let found = repository.ask("ci/common.yml", &text, "rename", "a: b");
    assert_eq!(found["problem"], "rename.invalid-text");
}

#[test]
fn other_files_get_no_answer() {
    let repository = Repository::new(&[(".gitlab-ci.yml", "a: { script: x }\n")]);
    assert!(repository.labels("k8s/app.yml", "stage: |").is_empty());
    assert!(repository.ask("k8s/app.yml", "a: |", "check", "").is_null());
    assert!(repository.ask("k8s/app.yml", "a: |", "hover", "").is_null());
}
