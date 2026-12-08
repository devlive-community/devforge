use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{Places, describe, detect};

/// Makes a JDK at `home` whose `release` file has `release`.
fn jdk(home: &Path, release: &str) -> PathBuf {
    let exe = std::env::consts::EXE_SUFFIX;
    fs::create_dir_all(home.join("bin")).expect("bin");
    fs::write(home.join("release"), release).expect("release");
    for name in ["java", "javac"] {
        fs::write(home.join("bin").join(format!("{name}{exe}")), "").expect("program");
    }
    home.to_path_buf()
}

fn temurin(version: &str) -> String {
    format!(
        "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"{version}\"\nJAVA_RUNTIME_VERSION=\"{version}+11-LTS\"\nOS_ARCH=\"x86_64\"\n"
    )
}

fn places(home: &Path) -> Places {
    Places {
        env: BTreeMap::new(),
        home: Some(home.to_path_buf()),
        system: Vec::new(),
    }
}

/// `(how, version)` of each JDK found.
fn summary(places: &Places) -> Vec<(String, String)> {
    detect(places)
        .into_iter()
        .map(|jdk| {
            let super::Source::Detected { how } = jdk.source;
            (how, jdk.version)
        })
        .collect()
}

#[test]
fn a_jdk_describes_itself_from_its_release_file() {
    let temp = tempfile::tempdir().expect("temp");
    let home = jdk(&temp.path().join("jdk"), &temurin("21.0.5"));
    let found = describe(&home, "test").expect("a jdk");
    assert_eq!(found.kind, "jdk");
    assert_eq!(found.vendor.as_deref(), Some("temurin"));
    assert_eq!(found.version, "21.0.5+11");
    assert_eq!(found.arch, "x64");
    assert_eq!(found.home, home);
    // (`describe` keeps the folder it is given; `detect` resolves links first.)
    assert!(found.executables.contains_key("java") && found.executables.contains_key("javac"));
    assert!(!found.executables.contains_key("jshell"));

    let json = serde_json::to_value(&found).expect("json");
    assert_eq!(
        json["source"],
        serde_json::json!({ "type": "detected", "how": "test" })
    );

    // Java 8 without a runtime version.
    let old = jdk(
        &temp.path().join("jdk8"),
        "JAVA_VERSION=\"1.8.0_202\"\nOS_ARCH=\"amd64\"\n",
    );
    let found = describe(&old, "test").expect("a jdk");
    assert_eq!(found.version, "8.0.202");
    assert_eq!(found.vendor, None);
}

#[test]
fn version_managers_and_tool_folders_are_searched() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path();
    jdk(
        &home.join(".sdkman/candidates/java/21.0.5-tem"),
        &temurin("21.0.5"),
    );
    jdk(
        &home.join(".asdf/installs/java/temurin-17.0.13"),
        &temurin("17.0.13"),
    );
    jdk(
        &home.join(".local/share/mise/installs/java/11.0.25"),
        &temurin("11.0.25"),
    );
    jdk(
        &home.join(".jabba/jdk/zulu@1.22/Contents/Home"),
        &temurin("22.0.2"),
    );
    jdk(&home.join(".jdks/temurin-23"), &temurin("23.0.1"));
    // Gradle wraps each JDK in one more folder.
    jdk(
        &home.join(".gradle/jdks/eclipse_adoptium-25-x64/jdk-25+36"),
        &temurin("25"),
    );
    // Not JDKs: no release file, or a JRE without javac.
    fs::create_dir_all(home.join(".jdks/empty")).expect("empty");
    let jre = home.join(".jdks/jre-21");
    fs::create_dir_all(jre.join("bin")).expect("jre");
    fs::write(jre.join("release"), temurin("21.0.1")).expect("release");

    let found = summary(&places(home));
    let expected = [
        ("sdkman", "21.0.5+11"),
        ("asdf", "17.0.13+11"),
        ("mise", "11.0.25+11"),
        ("jabba", "22.0.2+11"),
        ("jdks", "23.0.1+11"),
        ("gradle", "25+11"),
    ];
    assert_eq!(
        found,
        expected
            .iter()
            .map(|(how, version)| ((*how).to_string(), (*version).to_string()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn system_folders_bundles_and_homebrew_layouts_are_found() {
    let temp = tempfile::tempdir().expect("temp");
    let system = temp.path().join("JavaVirtualMachines");
    jdk(&system.join("jdk-21.jdk/Contents/Home"), &temurin("21.0.5"));
    let brew = temp.path().join("opt");
    jdk(
        &brew.join("openjdk@17/libexec/openjdk.jdk/Contents/Home"),
        &temurin("17.0.13"),
    );
    jdk(&brew.join("openjdk@11/libexec"), &temurin("11.0.25"));
    fs::create_dir_all(brew.join("git/bin")).expect("not a jdk");
    let mut places = places(&temp.path().join("user"));
    places.system = vec![("system".into(), system), ("homebrew".into(), brew)];
    let found = summary(&places);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(found[0], ("system".to_string(), "21.0.5+11".to_string()));
    assert!(found.contains(&("homebrew".to_string(), "17.0.13+11".to_string())));
    assert!(found.contains(&("homebrew".to_string(), "11.0.25+11".to_string())));
}

#[test]
fn java_home_and_path_come_first_and_each_jdk_counts_once() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path();
    let sdkman = jdk(
        &home.join(".sdkman/candidates/java/21.0.5-tem"),
        &temurin("21.0.5"),
    );
    let other = jdk(&home.join(".jdks/temurin-17"), &temurin("17.0.13"));
    let mut places = places(home);
    places
        .env
        .insert("JAVA_HOME".into(), sdkman.display().to_string());
    places.env.insert(
        "PATH".into(),
        std::env::join_paths([other.join("bin"), home.join("nowhere")])
            .expect("path")
            .to_string_lossy()
            .into_owned(),
    );
    let found = summary(&places);
    assert_eq!(
        found,
        vec![
            ("JAVA_HOME".to_string(), "21.0.5+11".to_string()),
            ("PATH".to_string(), "17.0.13+11".to_string()),
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_link_to_a_jdk_found_elsewhere_counts_once() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path();
    let real = jdk(
        &home.join(".sdkman/candidates/java/21.0.5-tem"),
        &temurin("21.0.5"),
    );
    std::os::unix::fs::symlink(&real, home.join(".sdkman/candidates/java/current")).expect("link");
    fs::create_dir_all(home.join(".jenv/versions")).expect("jenv");
    std::os::unix::fs::symlink(&real, home.join(".jenv/versions/21")).expect("link");
    assert_eq!(detect(&places(home)).len(), 1);
}

/// Lists the JDKs on this machine: `cargo test -p devforge-jvm-backend -- --ignored --nocapture`.
#[test]
#[ignore = "depends on what is installed on this machine"]
fn this_machine() {
    for jdk in detect(&Places::current()) {
        println!(
            "{:<10} {:<16} {:<16} {:<8} {:?} {}",
            match &jdk.source {
                super::Source::Detected { how } => how.as_str(),
            },
            jdk.vendor.as_deref().unwrap_or("-"),
            jdk.version,
            jdk.arch,
            jdk.features,
            jdk.home.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn an_unpacked_jdk_is_verified_by_running_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("dir");
    let home = jdk(&dir.path().join("jdk-21/Contents/Home"), &temurin("21.0.5"));
    let java = home.join("bin/java");
    fs::write(&java, "#!/bin/sh\necho 'openjdk 21' >&2\n").expect("java");
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).expect("mode");
    let found = super::verify(&dir.path().join("jdk-21")).expect("verified");
    assert_eq!(found.home, home);
    assert_eq!(found.vendor.as_deref(), Some("temurin"));

    fs::write(&java, "#!/bin/sh\necho 'bad cpu type' >&2\nexit 1\n").expect("java");
    let broken = super::verify(&dir.path().join("jdk-21")).expect_err("broken");
    assert_eq!(broken.code(), "jdk.broken");
    assert_eq!(broken.params()["reason"], "bad cpu type".into());

    let empty = tempfile::tempdir().expect("empty");
    let none = super::verify(empty.path()).expect_err("none");
    assert_eq!(none.code(), "jdk.not-found");
}
