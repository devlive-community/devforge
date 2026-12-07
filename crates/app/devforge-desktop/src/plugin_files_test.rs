use std::fs;

use devforge_base::PluginId;

use super::{PluginFiles, decode_path};

fn plugin() -> PluginId {
    PluginId::parse("org.devlive.devforge.maven").expect("id")
}

#[test]
fn serves_only_files_under_ui_of_known_plugins() {
    let dir = tempfile::tempdir().expect("temp");
    fs::create_dir_all(dir.path().join("ui/module")).expect("dir");
    fs::write(
        dir.path().join("ui/module/index.js"),
        "export default () => null;",
    )
    .expect("js");
    fs::write(dir.path().join("plugin.toml"), "schema = 1").expect("manifest");
    let files = PluginFiles::new();
    files.add(plugin(), dir.path().to_path_buf());

    let served = files
        .resolve("/org.devlive.devforge.maven/ui/module/index.js?v=1.0.0")
        .expect("module");
    assert_eq!(served.mime, "text/javascript");
    assert!(served.file.ends_with("ui/module/index.js"));
    assert_eq!(served.policy, None);

    fs::write(dir.path().join("ui/page.html"), "<p>hi</p>").expect("html");
    let page = files
        .resolve("org.devlive.devforge.maven/ui/page.html")
        .expect("page");
    assert!(page.mime.starts_with("text/html"));
    let policy = page.policy.expect("a page gets a policy");
    assert!(policy.contains("default-src 'none'"));
    assert!(!policy.contains("connect-src"), "no network");

    let code = |request: &str| {
        files
            .resolve(request)
            .expect_err(request)
            .code()
            .to_string()
    };
    assert_eq!(
        code("org.devlive.devforge.maven/plugin.toml"),
        "plugin.file.forbidden"
    );
    assert_eq!(
        code("org.devlive.devforge.maven/ui/../plugin.toml"),
        "plugin.package.path-invalid"
    );
    assert_eq!(
        code("org.devlive.devforge.maven/ui/missing.js"),
        "plugin.file.not-found"
    );
    assert_eq!(
        code("org.devlive.devforge.gradle/ui/module/index.js"),
        "plugin.file.not-found"
    );
    assert_eq!(code("nothing"), "plugin.file.not-found");

    files.remove_plugin(&plugin());
    assert_eq!(
        code("org.devlive.devforge.maven/ui/module/index.js"),
        "plugin.file.not-found"
    );
}

#[test]
fn decodes_percent_escapes() {
    assert_eq!(decode_path("/a%20b/%E4%B8%AD.js"), "/a b/中.js");
    assert_eq!(decode_path("/50%/x"), "/50%/x");
}
