use std::time::Duration;

use serde_json::json;

use super::{CallArgs, DEFAULT_TIMEOUT, classpath, exports, parse, purpose_of};

#[test]
fn reads_a_call() {
    let args: CallArgs = parse(json!({
        "purpose": "import",
        "classpath": ["lib/a.jar"],
        "method": "maven/import",
        "params": { "root": "/p" },
        "timeoutMs": 5000,
        "key": "k1",
    }))
    .expect("args");
    assert_eq!(args.timeout(), Duration::from_secs(5));
    assert_eq!(args.key.as_deref(), Some("k1"));
    let short: CallArgs =
        parse(json!({ "purpose": "p", "classpath": [], "method": "m" })).expect("args");
    assert_eq!(short.timeout(), DEFAULT_TIMEOUT);
    assert_eq!(short.params, json!(null));
    assert_eq!(
        parse::<CallArgs>(json!({ "purpose": "p" }))
            .expect_err("no method")
            .code(),
        "plugin.params.invalid"
    );
}

#[test]
fn the_class_path_stays_in_the_callers_folder() {
    let temp = tempfile::tempdir().expect("temp");
    std::fs::create_dir_all(temp.path().join("lib")).expect("lib");
    std::fs::write(temp.path().join("lib/a.jar"), "").expect("jar");
    std::fs::write(temp.path().join("outside.jar"), "").expect("jar");
    let dir = temp.path().join("plugin");
    std::fs::create_dir_all(dir.join("lib")).expect("lib");
    std::fs::write(dir.join("lib/a.jar"), "").expect("jar");
    assert_eq!(
        classpath(&dir, &["lib/a.jar".into()]).expect("inside"),
        vec![dir.join("lib/a.jar")]
    );
    let outside = temp.path().join("outside.jar").display().to_string();
    for entry in [
        "../outside.jar".to_string(),
        outside,
        "lib/missing.jar".into(),
        "lib".into(),
        String::new(),
    ] {
        let error = classpath(&dir, std::slice::from_ref(&entry)).expect_err("refused");
        assert_eq!(error.code(), "bridge.classpath-invalid", "{entry}");
    }
}

#[test]
fn callers_never_share_a_sidecar() {
    assert_ne!(purpose_of("a.b", "import"), purpose_of("a.c", "import"));
}

#[test]
fn exports_are_packages_of_modules_and_no_other_option() {
    assert_eq!(
        exports(&["jdk.compiler/com.sun.tools.javac.api".into()]).expect("export"),
        ["--add-exports=jdk.compiler/com.sun.tools.javac.api=ALL-UNNAMED"]
    );
    for bad in [
        "",
        "jdk.compiler",
        "a/b=c",
        "a/b c",
        "/a",
        "a/",
        "a..b/c",
        "a/b/c",
    ] {
        let error = exports(&[bad.to_string()]).expect_err("refused");
        assert_eq!(error.code(), "bridge.export-invalid", "{bad}");
    }
}
