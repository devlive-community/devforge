use super::*;

fn seen(files: &[(&str, &str)]) -> Vec<String> {
    let files: Vec<(PathBuf, String)> = files
        .iter()
        .map(|(path, text)| (PathBuf::from(path), (*text).to_string()))
        .collect();
    versions(&files)
        .into_iter()
        .map(|d| {
            let text = &files
                .iter()
                .find(|(path, _)| *path == d.path)
                .expect("its file")
                .1;
            assert_eq!(
                text[d.place.clone()],
                d.version,
                "the place is the version's"
            );
            format!(
                "{}:{}:{} in {}",
                d.group,
                d.artifact,
                d.version,
                d.path.display()
            )
        })
        .collect()
}

#[test]
fn scripts_name_versions() {
    let script = r#"
val jackson = "2.17.0"
// implementation("no:comment:1.0")
dependencies {
    implementation("org.a:a:1.0")
    implementation("com.j:core:$jackson")
    implementation("com.j:other:${otherVersion}")
    implementation("org.b:managed")
    runtimeOnly('org.c:c:2.0:linux@jar')
    implementation("org.d:d:$unknown")
    url = "https://example.org:8080:1"
}
"#;
    assert_eq!(
        seen(&[
            ("/p/app/build.gradle.kts", script),
            ("/p/gradle.properties", "# x\notherVersion = 3.1\n")
        ]),
        [
            "org.a:a:1.0 in /p/app/build.gradle.kts",
            "com.j:core:2.17.0 in /p/app/build.gradle.kts",
            "com.j:other:3.1 in /p/gradle.properties",
            "org.c:c:2.0 in /p/app/build.gradle.kts",
        ]
    );
}

#[test]
fn catalogs_name_versions() {
    let catalog = r#"[versions]
kotlin = "2.0.0" # the language
[libraries]
std = { module = "org.k:std", version.ref = "kotlin" }
b = { group = "org.b", name = "b", version = "1.1" }
c = "org.c:c:3.0"
d = { module = "org.d:d" }
[plugins]
k = { id = "org.k", version.ref = "kotlin" }
"#;
    assert_eq!(
        seen(&[("/p/gradle/libs.versions.toml", catalog)]),
        [
            "org.k:std:2.0.0 in /p/gradle/libs.versions.toml",
            "org.b:b:1.1 in /p/gradle/libs.versions.toml",
            "org.c:c:3.0 in /p/gradle/libs.versions.toml",
        ]
    );
}

#[test]
fn build_files_are_found_outside_what_is_built() {
    let dir = tempfile::tempdir().expect("project");
    for file in [
        "build.gradle",
        "app/build.gradle.kts",
        "app/build/x.gradle",
        "gradle/libs.versions.toml",
        ".git/a.gradle",
    ] {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        std::fs::write(path, "").expect("file");
    }
    let found: Vec<PathBuf> = files(dir.path())
        .into_iter()
        .map(|f| f.strip_prefix(dir.path()).expect("inside").to_path_buf())
        .collect();
    assert_eq!(
        found,
        [
            "app/build.gradle.kts",
            "build.gradle",
            "gradle/libs.versions.toml"
        ]
        .map(PathBuf::from)
    );
}
