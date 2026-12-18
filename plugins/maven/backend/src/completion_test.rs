use super::*;

struct Fake;

impl Repository for Fake {
    fn search(&self, text: &str) -> Vec<(String, String, String)> {
        let all = [
            ("com.google.guava", "guava", "33.0.0-jre"),
            ("org.slf4j", "slf4j-api", "2.0.9"),
            ("org.slf4j", "slf4j-simple", "2.0.9"),
            ("ch.qos.logback", "logback-classic", "1.4.14"),
        ];
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        all.iter()
            .filter(|(g, a, _)| {
                words
                    .iter()
                    .all(|w| format!("{g}:{a}").contains(w.as_str()))
            })
            .map(|(g, a, v)| (g.to_string(), a.to_string(), v.to_string()))
            .collect()
    }

    fn versions(&self, group: &str, artifact: &str) -> Vec<String> {
        match (group, artifact) {
            ("org.slf4j", "slf4j-api") => vec!["2.0.9".into(), "1.7.36".into()],
            ("org.apache.maven.plugins", "maven-surefire-plugin") => vec!["3.2.5".into()],
            _ => Vec::new(),
        }
    }
}

/// The items at `|` in `text`.
fn at(text: &str) -> Vec<Value> {
    let offset = text.find('|').expect("cursor");
    let text = text.replacen('|', "", 1);
    complete(&text, offset, &Fake)["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn labels(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|i| i["label"].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn groups_follow_what_is_typed_or_the_artifact() {
    let items =
        at("<dependencies><dependency><groupId>org.sl|</groupId></dependency></dependencies>");
    assert_eq!(labels(&items), ["org.slf4j"]);
    // The whole text of the element is replaced.
    assert_eq!(items[0]["start"], 35);
    assert_eq!(items[0]["end"], 41);
    let items = at(
        "<dependency>\n  <groupId>|</groupId>\n  <artifactId>logback-classic</artifactId>\n</dependency>",
    );
    assert_eq!(labels(&items), ["ch.qos.logback"]);
}

#[test]
fn artifacts_of_the_group_and_versions_newest_first() {
    let items =
        at("<dependency><groupId>org.slf4j</groupId><artifactId>|</artifactId></dependency>");
    assert_eq!(labels(&items), ["slf4j-api", "slf4j-simple"]);
    assert_eq!(items[0]["detail"], "org.slf4j · 2.0.9");
    let items = at(
        "<dependency><groupId>org.slf4j</groupId><artifactId>slf4j-api</artifactId><version>|</version></dependency>",
    );
    assert_eq!(labels(&items), ["2.0.9", "1.7.36"]);
    assert_eq!(items[1]["sort"], "00001");
    // A plugin without a group is one of Maven's.
    let items =
        at("<plugin><artifactId>maven-surefire-plugin</artifactId><version>|</version></plugin>");
    assert_eq!(labels(&items), ["3.2.5"]);
}

#[test]
fn an_artifact_of_any_group_fills_an_empty_group() {
    let text = "<dependency><groupId></groupId><artifactId>gua|</artifactId></dependency>";
    let items = at(text);
    assert_eq!(labels(&items), ["guava"]);
    assert_eq!(
        items[0]["edits"],
        json!([{ "start": 21, "end": 21, "insert": "com.google.guava" }])
    );
}

#[test]
fn exclusions_have_their_own_coordinates() {
    let items = at(
        "<dependency><groupId>com.google.guava</groupId><artifactId>guava</artifactId>\
         <exclusions><exclusion><groupId>org.slf4j</groupId><artifactId>|</artifactId></exclusion></exclusions></dependency>",
    );
    assert_eq!(labels(&items), ["slf4j-api", "slf4j-simple"]);
    // The dependency's own coordinates leave its exclusions out.
    let items = at(
        "<dependency><exclusions><exclusion><groupId>org.slf4j</groupId></exclusion></exclusions>\
         <artifactId>slf4j-api</artifactId><version>|</version></dependency>",
    );
    assert!(items.is_empty());
}

#[test]
fn properties_after_a_reference_opens() {
    let text = "<properties>\n<java.version>21</java.version>\n<!-- x -->\n</properties>\n<version>${ja|</version>";
    let items = at(text);
    assert_eq!(labels(&items)[0], "java.version");
    assert_eq!(items[0]["insert"], "java.version}");
    assert!(labels(&items).contains(&"project.version"));
    let closed = at("<version>${|}</version>");
    assert_eq!(closed[0]["insert"], "project.groupId");
    assert!(at("<name>plain |</name>").is_empty());
}
