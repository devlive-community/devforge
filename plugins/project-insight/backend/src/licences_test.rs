use std::fs;

use serde_json::json;

use super::*;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        fs::write(path, text).expect("written");
    }
}

fn told(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .map(|item| format!("{} {} {}", item.name, item.version, item.licences.join("+")))
        .collect()
}

#[test]
fn a_jar_has_the_licence_of_its_pom_or_of_a_parent() {
    let folder = tempfile::tempdir().expect("a folder");
    let root = devforge_base::path::canonical(folder.path()).expect("a path");
    write(
        &root,
        &[
            (
                "m 2/org/a/one/1.0/one-1.0.pom",
                "<project><parent><groupId>org.a</groupId><artifactId>top</artifactId><version>7</version></parent><!-- <licenses><license><name>No</name></license></licenses> --></project>",
            ),
            ("m 2/org/a/one/1.0/one-1.0.jar", ""),
            (
                "m 2/org/a/top/7/top-7.pom",
                "<project><licenses>\n<license><name>The Apache Software License, Version 2.0</name></license><license><name>GPL2 w/ CPE &amp; more</name></license></licenses></project>",
            ),
            ("g/org.b/two/2/ab12/two-2.jar", ""),
            (
                "g/org.b/two/2/cd34/two-2.pom",
                "<project><licenses><license><name>MIT License</name></license></licenses></project>",
            ),
        ],
    );
    let url = |name: &str| format!("file://{}", root.join(name).display()).replace(' ', "%20");
    let model = json!({ "project": { "libraries": [
        { "name": "maven:org.a:one:1.0", "coordinates": "org.a:one:1.0", "classes": [url("m 2/org/a/one/1.0/one-1.0.jar")] },
        { "name": "x", "coordinates": "org.b:two:2", "classes": [url("g/org.b/two/2/ab12/two-2.jar")] },
        { "name": "y", "coordinates": "org.c:three:3" },
        { "name": "local.jar" },
    ] } });
    let items = jvm(&model);
    assert_eq!(
        told(&items),
        [
            "org.a:one 1.0 Apache-2.0+GPL2 w/ CPE & more",
            "org.b:two 2 MIT",
            "org.c:three 3 "
        ]
    );
    assert!(
        items[0]
            .file
            .as_ref()
            .is_some_and(|file| file.ends_with("top-7.pom"))
    );
    assert_eq!(items[2].file, None);
}

#[test]
fn installed_packages_and_crates_say_theirs() {
    let folder = tempfile::tempdir().expect("a folder");
    let root = folder.path();
    write(
        root,
        &[
            ("web/package.json", "{}"),
            (
                "web/node_modules/a/package.json",
                r#"{"name":"a","version":"1.0.0","license":"ISC"}"#,
            ),
            (
                "web/node_modules/a/node_modules/b/package.json",
                r#"{"name":"b","version":"2.0.0","licenses":[{"type":"MIT"},{"type":"BSD"}]}"#,
            ),
            (
                "web/node_modules/@s/c/package.json",
                r#"{"name":"@s/c","version":"3.0.0","license":{"type":"MIT"}}"#,
            ),
            (
                "web/node_modules/.pnpm/d@4/node_modules/d/package.json",
                r#"{"name":"d","version":"4.0.0"}"#,
            ),
            ("web/node_modules/.bin/x", ""),
            (
                "Cargo.lock",
                "[[package]]\nname = \"own\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"e\"\nversion = \"5.0.0\"\nsource = \"registry+x\"\n\n[[package]]\nname = \"gone\"\nversion = \"6.0.0\"\nsource = \"registry+x\"\n",
            ),
            (
                "home/registry/src/index/e-5.0.0/Cargo.toml",
                "[package]\nname = \"e\"\nlicense = \"MIT/Apache-2.0\"\n",
            ),
        ],
    );
    let items = all(root, &Value::Null, Some(&root.join("home")), &|| Ok(())).expect("items");
    assert_eq!(
        told(&items),
        [
            "@s/c 3.0.0 MIT",
            "a 1.0.0 ISC",
            "b 2.0.0 MIT+BSD",
            "d 4.0.0 ",
            "e 5.0.0 Apache-2.0 OR MIT",
            "gone 6.0.0 "
        ]
    );
    let table = csv(&items);
    assert!(
        table.starts_with("Kind,Name,Version,License\nnpm,'@s/c,3.0.0,MIT\n"),
        "{table}"
    );
    assert!(
        all(root, &Value::Null, None, &|| Err(
            devforge_base::Error::cancelled()
        ))
        .is_err()
    );
}

#[test]
fn the_order_of_choices_does_not_matter() {
    assert_eq!(choice("MIT/Apache-2.0"), "Apache-2.0 OR MIT");
    assert_eq!(choice("Zlib  OR MIT"), "MIT OR Zlib");
    assert_eq!(
        choice("(MIT OR ISC) AND BSD-3-Clause"),
        "(MIT OR ISC) AND BSD-3-Clause"
    );
    let named = |licence: &str| of_package(&json!({ "license": licence }));
    assert_eq!(named("(WTFPL OR MIT)"), ["MIT OR WTFPL"]);
    assert_eq!(named("SEE LICENSE IN a/b"), ["SEE LICENSE IN a/b"]);
    assert_eq!(
        named("(MIT OR ISC) AND (A OR B)"),
        ["(MIT OR ISC) AND (A OR B)"]
    );
}

#[test]
fn licences_get_their_usual_short_names() {
    for (name, url, known) in [
        ("Apache License, Version 2.0", "", "Apache-2.0"),
        (
            "Apache 2",
            "https://www.apache.org/licenses/LICENSE-2.0.txt",
            "Apache-2.0",
        ),
        ("Eclipse Public License v2.0", "", "EPL-2.0"),
        ("Eclipse Public License - v 1.0", "", "EPL-1.0"),
        ("The MIT License", "", "MIT"),
        ("New BSD License", "", "BSD-3-Clause"),
        (
            "GNU  Lesser General Public License",
            "",
            "GNU Lesser General Public License",
        ),
        ("Permitted", "", "Permitted"),
        ("", "https://a/b", "https://a/b"),
    ] {
        assert_eq!(short(name, url), known, "{name}");
    }
}
