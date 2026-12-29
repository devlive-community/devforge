use super::*;
use crate::on_disk;

/// A repository of `files`, whose first is read; the problems in it as `key text`.
fn problems(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().expect("dir");
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("made");
        std::fs::write(path, text).expect("written");
    }
    let doc = Doc::load(&dir.path().join(files[0].0), &on_disk).expect("read");
    let pipeline = pipeline(&doc, &on_disk).expect("a pipeline");
    let at = pipeline.docs.iter().position(|d| d.path == doc.path);
    let found = pipeline.names(at.expect("in it")).problems;
    found
        .iter()
        .map(|p| format!("{} {}", p.key, doc.of(p.span)))
        .collect()
}

const COMMON: &str = "stages: [compile, check]\n.base: { image: x }\n.rules: { script: [a] }\n";

#[test]
fn a_pipeline_of_several_files_has_no_problems() {
    let main = r#"
include:
  - local: /ci/*.yml
variables: { A: b }
build:
  extends: [.base, .rules]
  stage: compile
"unit test":
  stage: check
  needs: ["build", { job: build, artifacts: true }, { pipeline: $UP, job: any }]
  script:
    - !reference [.rules, script]
last: { stage: .post, script: x, dependencies: [build] }
"#;
    assert_eq!(
        problems(&[(MAIN, main), ("ci/common.yml", COMMON)]),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(&[("ci/common.yml", COMMON), (MAIN, main)]),
        Vec::<String>::new()
    );
}

#[test]
fn names_nothing_declares_are_problems() {
    let main = r#"
include: ci/common.yml
build: { extends: .bas, stage: compil }
test:
  stage: check
  needs: [buil]
  script: [!reference [.rule, script]]
nothing: { stage: check }
"#;
    let found = problems(&[(MAIN, main), ("ci/common.yml", COMMON)]);
    assert_eq!(
        found,
        [
            "ci.no-job .bas",
            "ci.no-stage compil",
            "ci.no-job buil",
            "ci.nothing-to-run nothing",
            "ci.no-job .rule",
        ]
    );
    // With files that are elsewhere it is not known what there is.
    let main = "include: [{ template: Jobs/Build.yml }]\nbuild: { extends: .x, stage: y }\n";
    assert_eq!(problems(&[(MAIN, main)]), Vec::<String>::new());
    let main = "include: /gone.yml\nbuild: { extends: .x, stage: y }\n";
    assert_eq!(problems(&[(MAIN, main)]), ["ci.no-file /gone.yml"]);
}

#[test]
fn stages_nobody_names_are_the_usual_ones() {
    let main = "a: { stage: deploy, script: x }\nb: { stage: release, script: x }\n";
    assert_eq!(problems(&[(MAIN, main)]), ["ci.no-stage release"]);
}

#[test]
fn jobs_that_wait_for_each_other_are_problems() {
    let main = "a: { script: x, needs: [b] }\nb: { script: x, needs: [a] }\n.c: { extends: .c }\n";
    assert_eq!(
        problems(&[(MAIN, main)]),
        ["ci.circle a", "ci.circle b", "ci.circle .c"]
    );
}

#[test]
fn stars_stand_for_names_and_folders() {
    let fits = |pattern: &str, text: &str| matches(pattern.as_bytes(), text.as_bytes());
    assert!(fits("ci/*.yml", "ci/a.yml") && !fits("ci/*.yml", "ci/x/a.yml"));
    assert!(fits("ci/**.yml", "ci/x/a.yml") && fits("ci/**/*.yml", "ci/x/a.yml"));
}
