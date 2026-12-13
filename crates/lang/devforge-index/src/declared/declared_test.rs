use std::path::Path;

use devforge_base::FileId;

use super::{DeclaredIndexer, Extractor, MAX_OFFSETS, offsets};
use crate::file_index::Entries;
use crate::indexes::{FileIndexer, IndexInput};

fn run(extractors: Vec<Extractor>, path: &str, text: &str) -> Vec<(String, Vec<u32>)> {
    let indexer = DeclaredIndexer::new("test.index", 1, &["*".into()], extractors);
    let entries: Entries = indexer.index(&IndexInput {
        file: FileId::new(0),
        path: Path::new(path),
        content: text.as_bytes(),
    });
    entries
        .into_iter()
        .map(|(key, value)| (String::from_utf8_lossy(&key).into_owned(), offsets(&value)))
        .collect()
}

fn keys(extractor: Extractor, path: &str, text: &str) -> Vec<String> {
    run(vec![extractor], path, text)
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

#[test]
fn files_are_matched_by_the_end_of_their_paths() {
    let globs = [
        "pom.xml".to_string(),
        "*.yml".to_string(),
        "META-INF/spring.factories".to_string(),
        "app?.json".to_string(),
    ];
    let indexer = DeclaredIndexer::new("test.index", 1, &globs, Vec::new());
    let yes = [
        "p/POM.xml",
        "pom.xml",
        "a/b/application.yml",
        "x/META-INF/spring.factories",
        "app1.json",
    ];
    for path in yes {
        assert!(indexer.accepts(Path::new(path)), "{path}");
    }
    let no = [
        "pom.xml.bak",
        "mypom.xml",
        "a.yaml",
        "spring.factories",
        "x/META-INF/other/spring.factories",
        "app12.json",
    ];
    for path in no {
        assert!(!indexer.accepts(Path::new(path)), "{path}");
    }
}

#[test]
fn a_regex_picks_its_first_group_or_the_one_named() {
    let text = "@Component class A {}\n@Component(\"b\") class B {}";
    let found = run(
        vec![Extractor::regex(r"class (\w+)", None).expect("valid")],
        "A.java",
        text,
    );
    assert_eq!(
        found,
        [("A".to_string(), vec![17]), ("B".to_string(), vec![44])]
    );
    let named = Extractor::regex(r#"@(?<a>\w+)\("(?<v>\w+)"\)"#, Some("v")).expect("valid");
    assert_eq!(keys(named, "A.java", text), ["b"]);
    let whole = Extractor::regex(r"@\w+", None).expect("valid");
    assert_eq!(keys(whole, "A.java", text), ["@Component"]);
    let error = Extractor::regex("(", None).expect_err("invalid");
    assert_eq!(error.code(), "index.regex-invalid");
    let error = Extractor::regex("(a)", Some("x")).expect_err("no such group");
    assert_eq!(error.code(), "index.regex-group-unknown");
}

const POM: &str = r#"<?xml version="1.0"?>
<!-- <groupId>commented</groupId> -->
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <parent><groupId>org.parent</groupId><artifactId>p</artifactId></parent>
  <groupId>org.example</groupId>
  <artifactId>demo &amp; more</artifactId>
  <dependencies>
    <dependency><groupId>junit</groupId><artifactId>junit</artifactId></dependency>
    <dependency><groupId><![CDATA[org.cdata]]></groupId></dependency>
  </dependencies>
  <build><plugins><plugin id="x" ns:kind='compiler'/></plugins></build>
"#;

#[test]
fn xpaths_pick_text_and_attributes_of_xml() {
    let xpath = |source: &str| keys(Extractor::xpath(source).expect("valid"), "pom.xml", POM);
    assert_eq!(
        xpath("/project/(groupId|parent/groupId)"),
        ["org.example", "org.parent"]
    );
    assert_eq!(xpath("/project/artifactId"), ["demo & more"]);
    assert_eq!(
        xpath("//dependency/groupId"),
        ["junit", "org.cdata"],
        "CDATA is text"
    );
    assert_eq!(xpath("//plugin/@kind"), ["compiler"]);
    assert_eq!(xpath("/project/build//@id"), ["x"]);
    assert_eq!(xpath("/project/*/groupId/text()"), ["org.parent"]);
    assert_eq!(xpath("//groupId").len(), 4, "not the commented one");
    assert!(xpath("/groupId").is_empty());
    let found = run(
        vec![Extractor::xpath("/project/groupId").expect("valid")],
        "pom.xml",
        POM,
    );
    let at = found[0].1[0] as usize;
    assert_eq!(&POM[at..at + 11], "org.example");
    for bad in ["project", "/project/", "/a/@b/c", "/a/(b", "/a|"] {
        let error = Extractor::xpath(bad).expect_err(bad);
        assert_eq!(error.code(), "index.xpath-invalid", "{bad}");
    }
}

#[test]
fn broken_xml_still_yields_what_it_can() {
    let text = "<a><b>one</b><c>two<d>three</a><b>four";
    let xpath = |source: &str| keys(Extractor::xpath(source).expect("valid"), "x.xml", text);
    assert_eq!(xpath("/a/b"), ["one"]);
    assert_eq!(xpath("//d"), ["three"]);
    assert_eq!(xpath("/b"), ["four"]);
}

const JSON: &str = r#"{
  // comments are fine
  "name": "demo",
  "scripts": { "build": "tsc", "test": "node --test" },
  "files": ["a.js", "b.js",],
  "nested": { "deep": { "name": "inner" } },
  "count": 3, "flag": true, "nothing": null
}"#;

#[test]
fn jsonpaths_pick_values_and_names_of_json() {
    let path = |source: &str| {
        keys(
            Extractor::jsonpath(source).expect("valid"),
            "package.json",
            JSON,
        )
    };
    assert_eq!(path("$.name"), ["demo"]);
    assert_eq!(path("$.scripts.*"), ["node --test", "tsc"]);
    assert_eq!(path("$.scripts.*~"), ["build", "test"]);
    assert_eq!(path("$.files[1]"), ["b.js"]);
    assert_eq!(path("$['files'][*]"), ["a.js", "b.js"]);
    assert_eq!(path("$..name"), ["demo", "inner"]);
    assert_eq!(path("$.count"), ["3"]);
    assert!(path("$.scripts").is_empty(), "a mapping is no value");
    let found = run(
        vec![Extractor::jsonpath("$.name").expect("valid")],
        "package.json",
        JSON,
    );
    let at = found[0].1[0] as usize;
    assert_eq!(&JSON[at..at + 4], "demo");
    for bad in ["name", "$.", "$[x", "$[x]", "$..", "$!"] {
        let error = Extractor::jsonpath(bad).expect_err(bad);
        assert_eq!(error.code(), "index.jsonpath-invalid", "{bad}");
    }
    assert!(keys(Extractor::KeyPaths, "x.json", "{ broken").is_empty());
}

const YAML: &str = "# application.yml
spring:
  datasource:
    url: jdbc:h2:mem:test   # a comment
    username: 'sa'
  profiles:
    active:
      - dev
      - name: local
        port: 8080
server:
  port: \"9090\"
description: |
  first line
  second line
empty:
---
other: &anchor value
";

#[test]
fn key_paths_and_jsonpaths_read_yaml() {
    assert_eq!(
        keys(Extractor::KeyPaths, "application.yml", YAML),
        [
            "description",
            "empty",
            "other",
            "server.port",
            "spring.datasource.url",
            "spring.datasource.username",
            "spring.profiles.active[0]",
            "spring.profiles.active[1].name",
            "spring.profiles.active[1].port",
        ]
    );
    let path = |source: &str| keys(Extractor::jsonpath(source).expect("valid"), "a.yaml", YAML);
    assert_eq!(path("$.spring.datasource.url"), ["jdbc:h2:mem:test"]);
    assert_eq!(path("$.spring.datasource.username"), ["sa"]);
    assert_eq!(path("$.server.port"), ["9090"]);
    assert_eq!(path("$.spring.profiles.active[1].port"), ["8080"]);
    assert_eq!(path("$.description"), ["first line\nsecond line"]);
    assert_eq!(path("$.other"), ["value"], "the anchor is left out");
    let found = run(vec![Extractor::KeyPaths], "a.yml", YAML);
    let url = found
        .iter()
        .find(|(key, _)| key == "spring.datasource.url")
        .expect("url");
    let at = url.1[0] as usize;
    assert_eq!(&YAML[at..at + 3], "url");
}

#[test]
fn key_paths_read_properties() {
    let text =
        "# comment\n! also\nserver.port=8080\nspring.app\\ name : demo\nlong = a \\\n  b\nflag\n";
    let found = run(vec![Extractor::KeyPaths], "application.properties", text);
    let names: Vec<&str> = found.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(names, ["flag", "long", "server.port", "spring.app name"]);
    let port = &found[2];
    assert_eq!(&text[port.1[0] as usize..][..11], "server.port");
}

#[test]
fn offsets_are_kept_sorted_and_bounded() {
    let text = "x ".repeat(MAX_OFFSETS + 10);
    let found = run(
        vec![Extractor::regex("x", None).expect("valid")],
        "a.txt",
        &text,
    );
    assert_eq!(found.len(), 1);
    let at = &found[0].1;
    assert_eq!(at.len(), MAX_OFFSETS);
    assert_eq!(at[..3], [0, 2, 4]);
}

#[test]
fn no_content_makes_a_reader_fail() {
    let pieces = [
        "<",
        ">",
        "</",
        "/>",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<?",
        "?>",
        "=",
        "\"",
        "'",
        "a",
        "b:",
        ": ",
        "- ",
        "-",
        "#",
        " #",
        "|",
        ">",
        "{",
        "}",
        "[",
        "]",
        ",",
        "\\",
        "\n",
        "  ",
        "\t",
        "é",
        "中",
        "&amp;",
        "&#x",
        ";",
        "---",
        "*",
        "&",
        "!",
        "//",
        "/*",
        "*/",
    ];
    // One indexer: a regex cloned for every file would build its caches again each time.
    let indexer = DeclaredIndexer::new(
        "test.index",
        1,
        &["*".into()],
        vec![
            Extractor::xpath("//a/(b|*/@a)|/a//text()").expect("valid"),
            Extractor::jsonpath("$..a[0].*~").expect("valid"),
            Extractor::jsonpath("$..*").expect("valid"),
            Extractor::KeyPaths,
            Extractor::regex(r"(\w+)", None).expect("valid"),
        ],
    );
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    for round in 0..3000 {
        let mut text = String::new();
        let length = (round % 60) + 1;
        for _ in 0..length {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            text.push_str(pieces[(seed % pieces.len() as u64) as usize]);
        }
        for path in ["a.xml", "a.json", "a.yml", "a.properties"] {
            let _ = indexer.index(&IndexInput {
                file: FileId::new(0),
                path: Path::new(path),
                content: text.as_bytes(),
            });
        }
    }
}
