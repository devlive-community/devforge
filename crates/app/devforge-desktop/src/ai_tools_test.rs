use std::path::Path;

use devforge_ai::Ignore;
use devforge_base::CancellationToken;
use serde_json::json;

use super::*;

fn project() -> tempfile::TempDir {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    std::fs::create_dir_all(root.join("src/deep")).expect("dirs");
    std::fs::write(root.join("src/a.rs"), "one\ntwo\nthree\n").expect("a");
    std::fs::write(root.join("src/deep/b.rs"), "b\n").expect("b");
    std::fs::write(root.join(".env"), "KEY=1\n").expect("env");
    std::fs::write(root.join("blob.bin"), [0u8, 1, 2]).expect("bin");
    temp
}

fn with<T>(root: &Path, f: impl FnOnce(&ToolCx<'_>) -> T) -> T {
    let ignore = Ignore::new([".env"]);
    let token = CancellationToken::new();
    let open = |path: &Path| path.ends_with("open.rs").then(|| "unsaved\n".to_string());
    f(&ToolCx {
        root,
        ignore: &ignore,
        token: &token,
        open_text: &open,
    })
}

#[test]
fn paths_stay_inside_the_workspace_and_out_of_ignored_files() {
    let temp = project();
    with(temp.path(), |cx| {
        assert_eq!(resolve(cx, "src/../src/a.rs").expect("in").1, "src/a.rs");
        assert_eq!(resolve(cx, "").expect("root").1, ".");
        let absolute = temp.path().join("src/a.rs");
        assert_eq!(
            resolve(cx, &absolute.to_string_lossy()).expect("abs").1,
            "src/a.rs"
        );
        assert_eq!(
            resolve(cx, "../x").expect_err("up").code(),
            "ai.tool-path-outside"
        );
        assert_eq!(
            resolve(cx, "/etc/passwd").expect_err("abs").code(),
            "ai.tool-path-outside"
        );
        assert_eq!(
            resolve(cx, ".env").expect_err("ignored").code(),
            "ai.policy-blocked"
        );
        assert_eq!(
            resolve(cx, ".git/config").expect_err("git").code(),
            "ai.policy-blocked"
        );
    });
}

#[test]
fn files_are_read_with_line_numbers_in_parts() {
    let temp = project();
    with(temp.path(), |cx| {
        let whole = ReadFile
            .run(cx, &json!({ "path": "src/a.rs" }))
            .expect("read");
        assert_eq!(whole.text, "    1| one\n    2| two\n    3| three\n");
        assert_eq!(whole.files, ["src/a.rs"]);
        let part = ReadFile
            .run(
                cx,
                &json!({ "path": "src/a.rs", "startLine": 2, "endLine": 2 }),
            )
            .expect("part");
        assert_eq!(part.text, "    2| two\n(lines 2-2 of 3)\n");
        assert_eq!(part.files, ["src/a.rs:2-2"]);
        let open = ReadFile
            .run(cx, &json!({ "path": "open.rs" }))
            .expect("open");
        assert_eq!(open.text, "    1| unsaved\n");
        let code = |path: &str| {
            ReadFile
                .run(cx, &json!({ "path": path }))
                .expect_err(path)
                .code()
                .to_string()
        };
        assert_eq!(code("missing.rs"), "ai.tool-not-found");
        assert_eq!(code("blob.bin"), "ai.tool-binary");
        assert_eq!(code(".env"), "ai.policy-blocked");
    });
}

#[test]
fn folders_are_listed_without_ignored_entries() {
    let temp = project();
    with(temp.path(), |cx| {
        let top = ListDir.run(cx, &json!({})).expect("root");
        assert_eq!(top.text, "src/\nblob.bin");
        let deep = ListDir
            .run(cx, &json!({ "path": "src", "depth": 2 }))
            .expect("deep");
        assert_eq!(deep.text, "src/deep/\nsrc/deep/b.rs\nsrc/a.rs");
        assert_eq!(
            ListDir
                .run(cx, &json!({ "path": "nope" }))
                .expect_err("missing")
                .code(),
            "ai.tool-not-found"
        );
    });
}
