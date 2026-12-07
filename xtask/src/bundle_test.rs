use super::{DEVELOPMENT, PackageManifest, parse_manifest, resolve_entry};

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
    for name in ["backend", "package.json", "node_modules"] {
        assert!(DEVELOPMENT.contains(&name));
    }
    for name in ["plugin.toml", "ui", "locales", "bin"] {
        assert!(!DEVELOPMENT.contains(&name));
    }
}
