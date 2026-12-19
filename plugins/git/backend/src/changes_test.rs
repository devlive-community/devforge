use serde_json::json;

use super::{base, stage};
use crate::git::Git;

#[test]
fn a_file_s_base_is_its_staged_text_and_staging_replaces_it() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| {
        let mut all = vec![
            "-c",
            "user.name=Ann",
            "-c",
            "user.email=a@example.com",
            "-c",
            "commit.gpgsign=false",
        ];
        all.extend_from_slice(args);
        git.run(root, &all, None).expect("git")
    };
    run(&["init", "-q", "-b", "main"]);
    let file = root.join("A.txt");
    std::fs::write(&file, "one\ntwo\n").expect("a");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "First"]);
    std::fs::write(&file, "one\nTWO\nthree\n").expect("a");
    assert_eq!(
        base(&git, &file).expect("base"),
        json!({"text": "one\ntwo\n"})
    );

    // Staging part of the change: the base is what was staged; the file is as it was.
    stage(&git, &file, "one\nTWO\n").expect("stage");
    assert_eq!(
        base(&git, &file).expect("base"),
        json!({"text": "one\nTWO\n"})
    );
    assert_eq!(
        std::fs::read_to_string(&file).expect("read"),
        "one\nTWO\nthree\n"
    );
    let staged = git
        .text(root, &["diff", "--cached", "--name-only"], None)
        .expect("diff");
    assert_eq!(staged.trim(), "A.txt");

    // Files git does not track, or not text, have none.
    let loose = root.join("B.txt");
    std::fs::write(&loose, "b\n").expect("b");
    assert_eq!(base(&git, &loose).expect("base"), json!({"text": null}));
    assert!(stage(&git, &loose, "x").is_err());
    let binary = root.join("C.bin");
    std::fs::write(&binary, [0u8, 1, 2]).expect("c");
    run(&["add", "C.bin"]);
    assert_eq!(base(&git, &binary).expect("base"), json!({"text": null}));
}
