use std::path::{Path, PathBuf};

use super::{
    DEVELOPMENT, JarSpec, PackageManifest, jdk_tool, parse_jar_spec, parse_manifest, resolve_entry,
};

#[test]
fn reads_the_id_and_entry() {
    let manifest = parse_manifest(
        "schema = 1\n[plugin]\nid = \"org.example.a\"\nentry = \"bin/{target}/a{exe}\"\n",
    )
    .expect("manifest");
    assert_eq!(
        manifest,
        PackageManifest {
            id: "org.example.a".into(),
            entry: Some("bin/{target}/a{exe}".into()),
        }
    );
    assert!(parse_manifest("schema = 1\n").is_err());
}

#[test]
fn fills_in_the_target_and_suffix() {
    assert_eq!(
        resolve_entry("bin/{target}/a{exe}", "x86_64-pc-windows-msvc", ".exe"),
        "bin/x86_64-pc-windows-msvc/a.exe"
    );
}

#[test]
fn leaves_building_files_out_of_packages() {
    for name in ["backend", "jvm", "package.json", "node_modules"] {
        assert!(DEVELOPMENT.contains(&name));
    }
    for name in ["plugin.toml", "ui", "locales", "bin"] {
        assert!(!DEVELOPMENT.contains(&name));
    }
}

#[test]
fn reads_how_a_jar_is_built() {
    assert_eq!(
        parse_jar_spec("release = 21\nmain = \"org.example.Main\"\n").expect("spec"),
        JarSpec {
            release: 21,
            main: Some("org.example.Main".into()),
        }
    );
    assert_eq!(parse_jar_spec("release = 17").expect("spec").main, None);
    assert!(
        parse_jar_spec("main = \"x\"").is_err(),
        "the release is needed"
    );
    assert!(parse_jar_spec("release = 21\nother = 1").is_err());
}

#[test]
fn jdk_tools_come_from_java_home_or_the_path() {
    let exe = std::env::consts::EXE_SUFFIX;
    assert_eq!(
        jdk_tool("javac", Some(Path::new("/jdk"))),
        Path::new("/jdk/bin").join(format!("javac{exe}"))
    );
    assert_eq!(jdk_tool("jar", None), PathBuf::from(format!("jar{exe}")));
}
