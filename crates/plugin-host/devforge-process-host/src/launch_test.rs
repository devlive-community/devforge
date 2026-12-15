use std::path::Path;

use devforge_base::PluginId;
use devforge_plugin_manifest::Manifest;

use super::{LaunchSpec, TARGET_TRIPLE, resolve_entry};

fn manifest(runtime: &str, entry: &str) -> Manifest {
    Manifest::parse(&format!(
        r#"
schema = 1

[plugin]
id = "org.devlive.devforge.echo"
name = "echo.name"
version = "1.0.0"
runtime = "{runtime}"
entry = "{entry}"
"#
    ))
    .expect("manifest")
}

#[test]
fn resolves_entries_inside_the_install_dir() {
    let dir = Path::new("/plugins/echo");
    let exe = std::env::consts::EXE_SUFFIX;
    assert_eq!(
        resolve_entry(dir, "bin/{target}/echo{exe}").expect("entry"),
        dir.join(format!("bin/{TARGET_TRIPLE}/echo{exe}"))
    );
    for bad in ["", "../echo", "bin/../../echo", "/usr/bin/echo", "./echo"] {
        assert_eq!(
            resolve_entry(dir, bad).expect_err(bad).code(),
            "process.entry.invalid",
            "{bad}"
        );
    }
    assert_ne!(TARGET_TRIPLE, "unknown");
}

#[test]
fn builds_a_launch_from_the_manifest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = "bin/{target}/echo{exe}";
    let manifest = manifest("process", entry);
    assert_eq!(
        LaunchSpec::from_manifest(&manifest, dir.path())
            .expect_err("missing")
            .code(),
        "process.entry.missing"
    );

    let program = resolve_entry(dir.path(), entry).expect("entry");
    std::fs::create_dir_all(program.parent().expect("parent")).expect("mkdir");
    std::fs::write(&program, b"").expect("write");
    let spec = LaunchSpec::from_manifest(&manifest, dir.path()).expect("spec");
    assert_eq!(spec.program, program);
    assert_eq!(spec.cwd, dir.path());
    assert_eq!(spec.timeout, LaunchSpec::DEFAULT_TIMEOUT);

    assert_eq!(
        LaunchSpec::from_manifest(&manifest_wasm(), dir.path())
            .expect_err("wasm")
            .code(),
        "process.runtime.mismatch"
    );
}

fn manifest_wasm() -> Manifest {
    manifest("wasm", "plugin.wasm")
}

#[test]
fn the_environment_is_cleaned() {
    let mut spec = LaunchSpec::new(
        PluginId::parse("org.devlive.devforge.echo").expect("id"),
        "/bin/echo".into(),
        "/plugins/echo".into(),
    );
    spec.data_dir = Some("/data/echo".into());
    spec.cache_dir = Some("/cache/echo".into());
    spec.env.push(("ECHO_MODE".into(), "loud".into()));
    let env = spec.environment();
    let get = |name: &str| {
        env.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.to_string_lossy().into_owned())
    };
    assert_eq!(
        get("DEVFORGE_PLUGIN_ID").as_deref(),
        Some("org.devlive.devforge.echo")
    );
    assert_eq!(get("DEVFORGE_PLUGIN_DIR").as_deref(), Some("/plugins/echo"));
    assert_eq!(get("DEVFORGE_PLUGIN_DATA").as_deref(), Some("/data/echo"));
    assert_eq!(get("DEVFORGE_PLUGIN_CACHE").as_deref(), Some("/cache/echo"));
    assert_eq!(get("ECHO_MODE").as_deref(), Some("loud"));
    assert!(env.iter().all(
        |(key, _)| super::PASSED_THROUGH.contains(&&*key.to_string_lossy())
            || key.to_string_lossy().starts_with("DEVFORGE_")
            || key == "ECHO_MODE"
    ));
}
