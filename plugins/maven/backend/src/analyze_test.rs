use serde_json::json;

use super::*;

fn node(ga: &str, version: &str, extra: serde_json::Value, children: serde_json::Value) -> Value {
    let (group, artifact) = ga.split_once(':').unwrap_or(("", ga));
    let mut node = json!({
        "groupId": group, "artifactId": artifact, "version": version, "classifier": "",
        "scope": "compile", "children": children,
    });
    if let (Some(node), Some(extra)) = (node.as_object_mut(), extra.as_object()) {
        node.extend(extra.clone());
    }
    node
}

#[test]
fn conflicts_come_first_with_every_place_they_are_reached_from() {
    let tree = vec![
        node(
            "a:web",
            "1.0",
            json!({}),
            json!([
                node("x:json", "2.0", json!({}), json!([])),
                node("x:log", "1.0", json!({ "managedFrom": "0.9" }), json!([])),
            ]),
        ),
        node(
            "b:db",
            "3.0",
            json!({}),
            json!([
                node("x:json", "1.5", json!({ "omitted": "2.0" }), json!([])),
                node("x:log", "1.0", json!({ "omitted": "1.0" }), json!([])),
            ]),
        ),
    ];
    let analysis = analyze(&tree);
    let artifacts = analysis["artifacts"].as_array().expect("artifacts");
    let names: Vec<&str> = artifacts
        .iter()
        .map(|a| a["name"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(names, ["x:json", "a:web", "b:db", "x:log"]);
    let json = &artifacts[0];
    assert_eq!(json["kept"], "2.0");
    assert_eq!(json["conflict"], true);
    assert_eq!(json["versions"], json!(["2.0", "1.5"]));
    assert_eq!(json["occurrences"][1]["path"], json!(["b:db:3.0"]));
    assert_eq!(json["occurrences"][1]["omitted"], "2.0");
    // A duplicate of the kept version is no conflict; managed versions are told.
    let log = &artifacts[3];
    assert_eq!(log["conflict"], false);
    assert_eq!(log["occurrences"][0]["managedFrom"], "0.9");
    assert_eq!(log["occurrences"].as_array().map(Vec::len), Some(2));
    assert_eq!(artifacts[1]["occurrences"][0]["path"], json!([]));
}

#[test]
fn an_artifact_first_seen_omitted_keeps_the_winner_s_version() {
    let tree = vec![
        node(
            "a:a",
            "1",
            json!({}),
            json!([node("x:y", "1", json!({ "omitted": "2" }), json!([]))]),
        ),
        node("x:y", "2", json!({}), json!([])),
    ];
    let artifacts = analyze(&tree)["artifacts"].clone();
    assert_eq!(artifacts[0]["name"], "x:y");
    assert_eq!(artifacts[0]["kept"], "2");
}
