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
    let found = names(&doc, &on_disk).problems;
    found
        .iter()
        .map(|p| format!("{} {}", p.key, doc.of(p.span)))
        .collect()
}

const CI: &str = ".github/workflows/ci.yml";

#[test]
fn a_workflow_as_it_should_be_has_no_problems() {
    let text = r#"
on:
  push:
  workflow_dispatch:
    inputs: { level: { type: string } }
env: { A: 1 }
jobs:
  build:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [linux, macos]
        include: [{ os: linux, extra: 1 }]
    outputs:
      tag: ${{ steps.Meta.outputs.tag }}
    steps:
      - uses: actions/checkout@v4
      - id: meta
        # steps.none.outputs.x is only said: ${{ steps.none.outputs.x }}
        run: echo "tag=${{ inputs.level }}${{ matrix.extra }}" >> $GITHUB_OUTPUT
      - if: steps.meta.outcome == 'success' && !cancelled()
        run: echo ${{ github.event.inputs.level }} ${{ env.B }} ${{ secrets.X }}
  dynamic:
    needs: build
    strategy: { matrix: "${{ fromJSON(needs.build.outputs.tag) }}" }
    steps: [{ run: "${{ matrix.any }}" }]
  test:
    needs: [build, dynamic]
    if: ${{ needs.build.outputs.tag != '' && !contains(needs.*.result, 'failure') }}
    steps:
      - run: echo ${{ toJSON(needs) }} ${{ matrix[github.job].x }}
"#;
    assert_eq!(problems(&[(CI, text)]), Vec::<String>::new());
}

#[test]
fn names_nothing_declares_are_problems() {
    let text = r#"
on: push
jobs:
  build:
    needs: [gone]
    outputs: { a: "${{ steps.later.outputs.x }}" }
    steps:
      - run: ${{ steps.later.outputs.x }} ${{ steps.none.outputs.x }}
      - id: later
      - id: later
      - run: ${{ inputs.a }} ${{ matrix.b }} ${{ need.build }}
  test:
    needs: build
    if: needs.build.outputs.b == needs.other.result
    steps: [{ run: "${{ needs.build.outputs.a }}" }]
  other:
    steps: [{ run: "${{ needs.build.result }}" }]
"#;
    assert_eq!(
        problems(&[(CI, text)]),
        [
            "ci.same-step later",
            "ci.no-job gone",
            "ci.later-step later",
            "ci.no-step none",
            "ci.no-input a",
            "ci.no-matrix b",
            "ci.no-context need",
            "ci.no-output b",
            "ci.not-needed other",
            "ci.not-needed build",
        ]
    );
}

#[test]
fn jobs_that_wait_for_each_other_are_problems() {
    let text =
        "jobs:\n  a: { needs: b }\n  b: { needs: [c] }\n  c: { needs: a }\n  d: { needs: a }\n";
    assert_eq!(
        problems(&[(CI, text)]),
        ["ci.circle a", "ci.circle b", "ci.circle c"]
    );
}

const REUSED: &str = "on:\n  workflow_call:\n    inputs:\n      env: { required: true, type: string }\n      more: { type: string }\n    secrets: { token: { required: true } }\n    outputs: { url: { value: \"${{ jobs.go.outputs.url }}\" } }\njobs:\n  go: { outputs: { url: x } }\n";
const ACTION: &str = "name: Setup\ninputs:\n  version: { required: true, default: '1' }\noutputs: { path: { value: \"${{ steps.a.outputs.x }}\" } }\nruns:\n  using: composite\n  steps: [{ id: a, run: \"${{ inputs.version }}\" }]\n";

#[test]
fn calls_are_checked_by_what_is_called() {
    let text = r#"
jobs:
  one:
    uses: ./.github/workflows/reused.yml
    with: { envs: prod }
  two:
    needs: one
    uses: ./.github/workflows/reused.yml
    with: { env: "${{ needs.one.outputs.url }}" }
    secrets: inherit
  three:
    needs: two
    steps:
      - id: set
        uses: ./.github/actions/setup
        with: { version: 2, versions: 3 }
      - uses: ./.github/actions/gone
      - run: ${{ steps.set.outputs.path }} ${{ steps.set.outputs.no }} ${{ needs.two.outputs.no }}
"#;
    let files = [
        (CI, text),
        (".github/workflows/reused.yml", REUSED),
        (".github/actions/setup/action.yml", ACTION),
    ];
    assert_eq!(
        problems(&files),
        [
            "ci.unknown-input envs",
            "ci.missing-input ./.github/workflows/reused.yml",
            "ci.missing-secret ./.github/workflows/reused.yml",
            "ci.unknown-input versions",
            "ci.no-file ./.github/actions/gone",
            "ci.no-output no",
            "ci.no-output no",
        ]
    );
    assert_eq!(problems(&files[1..]), Vec::<String>::new());
    assert_eq!(problems(&files[2..]), Vec::<String>::new());
}
