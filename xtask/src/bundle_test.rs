use devforge_plugin_manifest::Manifest;

use super::*;
use crate::shell::repo_root;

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
fn builds_for_the_machine_the_application_is_packed_for() {
    let host = "aarch64-apple-darwin";
    let intel = "x86_64-apple-darwin";
    assert_eq!(other_target(None, host), None);
    assert_eq!(other_target(Some(String::new()), host), None);
    assert_eq!(other_target(Some(host.into()), host), None);
    assert_eq!(other_target(Some(intel.into()), host), Some(intel.into()));
    assert_eq!(exe_suffix(intel), "");
    assert_eq!(exe_suffix("x86_64-pc-windows-msvc"), ".exe");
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
fn leaves_the_crates_a_plugin_is_built_from_out_of_packages() {
    let folder = std::env::temp_dir().join(format!("devforge-xtask-bundle-{}", std::process::id()));
    let crate_dir = folder.join("lang-parser");
    std::fs::create_dir_all(&crate_dir).expect("create");
    std::fs::create_dir_all(folder.join("grammars")).expect("create");
    std::fs::write(crate_dir.join("Cargo.toml"), "[package]\n").expect("write");
    assert!(is_development(&crate_dir));
    assert!(is_development(&folder.join("backend")));
    assert!(!is_development(&folder.join("grammars")));
    assert!(!is_development(&folder.join("plugin.toml")));
    std::fs::remove_dir_all(&folder).expect("clean");
}

#[test]
fn reads_how_a_jar_is_built() {
    assert_eq!(
        parse_jar_spec("release = 21\nmain = \"org.example.Main\"\n").expect("spec"),
        JarSpec {
            release: 21,
            main: Some("org.example.Main".into()),
            libraries: Vec::new(),
            provided: Vec::new(),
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

#[test]
fn libraries_are_pinned_maven_central_jars() {
    let sum = "ab".repeat(32);
    let spec = parse_jar_spec(&format!(
        "release = 21\n[[libraries]]\ncoordinates = \"org.example.deep:lib-x:1.2.3\"\nsha256 = \"{sum}\"\n"
    ))
    .expect("spec");
    let library = &spec.libraries[0];
    assert_eq!(
        library,
        &Library {
            coordinates: "org.example.deep:lib-x:1.2.3".into(),
            sha256: sum.clone(),
            ship: true,
            repository: None,
        }
    );
    let api = parse_jar_spec(&format!(
        "release = 21\n[[libraries]]\ncoordinates = \"a:b:1\"\nsha256 = \"{sum}\"\nship = false\n"
    ))
    .expect("compile only");
    assert!(!api.libraries[0].ship);
    let elsewhere = parse_jar_spec(&format!(
        "release = 21\n[[libraries]]\ncoordinates = \"org.gradle:gradle-tooling-api:9.9.3\"\nsha256 = \"{sum}\"\nrepository = \"https://repo.gradle.org/gradle/libs-releases/\"\n"
    ))
    .expect("another repository");
    assert_eq!(
        elsewhere.libraries[0].url().expect("url"),
        "https://repo.gradle.org/gradle/libs-releases/org/gradle/gradle-tooling-api/9.9.3/gradle-tooling-api-9.9.3.jar"
    );
    for bad in ["http://plain.example/m2", "https://a/../b", "file:///m2"] {
        let text = format!(
            "release = 21\n[[libraries]]\ncoordinates = \"a:b:1\"\nsha256 = \"{sum}\"\nrepository = \"{bad}\"\n"
        );
        assert!(parse_jar_spec(&text).is_err(), "{bad}");
    }
    assert_eq!(library.file_name().expect("name"), "lib-x-1.2.3.jar");
    assert_eq!(
        library.url().expect("url"),
        "https://repo.maven.apache.org/maven2/org/example/deep/lib-x/1.2.3/lib-x-1.2.3.jar"
    );
    for coordinates in ["a:b", "a:b:c:d", "a:../b:1", "a:b/c:1", "a::1"] {
        let text = format!(
            "release = 21\n[[libraries]]\ncoordinates = \"{coordinates}\"\nsha256 = \"{sum}\"\n"
        );
        assert!(parse_jar_spec(&text).is_err(), "{coordinates}");
    }
    let text = "release = 21\n[[libraries]]\ncoordinates = \"a:b:1\"\nsha256 = \"abc\"\n";
    assert!(parse_jar_spec(text).is_err(), "a short checksum");
}

#[test]
fn provided_jars_name_a_plugin_and_its_jar() {
    let spec =
        parse_jar_spec("release = 21\nprovided = [\"org.example.host:api\"]\n").expect("spec");
    assert_eq!(spec.provided, ["org.example.host:api"]);
    for bad in ["api", "org.example.host:", ":api", "a:../b"] {
        let text = format!("release = 21\nprovided = [\"{bad}\"]\n");
        assert!(parse_jar_spec(&text).is_err(), "{bad}");
    }
}

#[test]
fn java_code_is_built_after_the_jars_it_needs() {
    let needs = |list: &[(&str, &[&str])]| -> Vec<(String, Vec<String>)> {
        list.iter()
            .map(|(id, wants)| {
                (
                    (*id).to_string(),
                    wants.iter().map(|w| (*w).to_string()).collect(),
                )
            })
            .collect()
    };
    assert_eq!(
        jvm_order(&needs(&[("a", &["b"]), ("c", &[]), ("b", &["x"])])).expect("order"),
        ["c", "b", "a"]
    );
    assert!(jvm_order(&needs(&[("a", &["b"]), ("b", &["a"])])).is_err());
}

#[test]
fn options_name_the_build_and_the_repository() {
    let args = |list: &[&str]| list.iter().map(|a| (*a).to_string()).collect::<Vec<_>>();
    assert_eq!(
        parse_options(&args(&[])),
        Ok(Options {
            release: false,
            from: None,
            base: None
        })
    );
    assert_eq!(
        parse_options(&args(&["--from", "../other", "--release"])),
        Ok(Options {
            release: true,
            from: Some(PathBuf::from("../other")),
            base: None
        })
    );
    assert!(parse_options(&args(&["--from"])).is_err());
    assert!(parse_options(&args(&["--release", "--release"])).is_err());
    assert!(parse_options(&args(&["--fast"])).is_err());
}

#[test]
fn a_provided_jar_may_come_from_this_repositorys_plugins() {
    let folder = std::env::temp_dir().join(format!("devforge-provided-{}", std::process::id()));
    let (output, own) = (folder.join("output"), folder.join("own"));
    let jar = |root: &std::path::Path| root.join("org.example.host/lib/api.jar");
    let write = |path: &std::path::Path| {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, "jar").expect("jar");
    };
    let find = || provided_jar(&output, &own, "org.example.host", "api");
    assert_eq!(find(), None);
    write(&jar(&own));
    assert_eq!(find(), Some(jar(&own)));
    write(&jar(&output));
    assert_eq!(find(), Some(jar(&output)));
    std::fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn every_plugin_of_the_repository_can_be_loaded() {
    let plugins = crate::shell::repo_root().join("plugins");
    let mut checked = 0;
    for folder in std::fs::read_dir(plugins).expect("plugins").flatten() {
        let path = folder.path().join("plugin.toml");
        if let Ok(text) = std::fs::read_to_string(&path) {
            assert_eq!(super::refuse_invalid(&text), Ok(()), "{}", path.display());
            checked += 1;
        }
    }
    assert!(checked > 0);
    let dotted = "schema = 1\n[plugin]\nid = \"org.devlive.devforge.a\"\nname = \"a\"\nversion = \"1.0.0\"\n[[settings.properties]]\nkey = \"a.b\"\ntype = \"string\"\n";
    let refused = super::refuse_invalid(dotted).expect_err("a dotted key");
    assert!(
        refused.contains("manifest.settings.invalid-key"),
        "{refused}"
    );
}

#[test]
fn a_release_that_knows_a_marketplace_ships_the_base_only() {
    let asked = |list: &[&str]| {
        parse_options(&list.iter().map(|a| (*a).to_string()).collect::<Vec<_>>()).expect("options")
    };
    let known = |name: &str| {
        name.starts_with("DEVFORGE_MARKETPLACE_")
            .then(|| "x".to_string())
    };
    let empty = |_: &str| Some(" ".to_string());
    assert!(base_only(&asked(&["--release"]), known));
    assert!(!base_only(&asked(&["--release"]), empty));
    assert!(!base_only(&asked(&[]), known));
    assert!(!base_only(&asked(&["--release", "--all"]), known));
    assert!(base_only(&asked(&["--base"]), empty));
    assert!(parse_options(&["--base".to_string(), "--all".to_string()]).is_err());
}

#[test]
fn the_base_is_among_the_shipped_plugins_and_needs_no_other() {
    let list = read_list(&repo_root().join(LIST)).expect("list");
    assert!(!list.base.is_empty());
    let manifest = |folder: &String| {
        let path = repo_root().join("plugins").join(folder).join("plugin.toml");
        let text = std::fs::read_to_string(path).expect("manifest");
        devforge_plugin_manifest::Manifest::parse(&text).expect("parse")
    };
    let ids: Vec<_> = list.base.iter().map(|f| manifest(f).id().clone()).collect();
    for folder in &list.base {
        for need in manifest(folder).dependencies.keys() {
            assert!(ids.contains(need), "{folder} needs {need}");
        }
    }
}

/// A plugin started together with the owner of such a point works, and one installed later is
/// refused: only the manifests tell.
#[test]
fn a_point_given_data_without_code_accepts_it() {
    let manifests: Vec<Manifest> = std::fs::read_dir(repo_root().join("plugins"))
        .expect("plugins")
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path().join("plugin.toml")).ok())
        .map(|text| Manifest::parse(&text).expect("manifest"))
        .collect();
    let refused: Vec<String> = manifests
        .iter()
        .flat_map(|manifest| {
            manifest
                .extension_points
                .iter()
                .filter(|point| !point.declarative)
                .map(|point| manifest.extension_point_id(point))
        })
        .filter(|point| {
            manifests.iter().any(|manifest| {
                manifest
                    .extensions
                    .get(point)
                    .is_some_and(|given| given.iter().any(|payload| payload.get("impl").is_none()))
            })
        })
        .collect();
    assert!(refused.is_empty(), "not declarative: {refused:?}");
}
