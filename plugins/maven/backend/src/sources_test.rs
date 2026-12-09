use std::fs;
use std::path::PathBuf;

use serde_json::json;

use super::{Known, attach, found, load, missing, remember};

#[test]
fn libraries_without_sources_are_asked_for_by_coordinates() {
    let model = json!({ "libraries": {
        "guava": { "coordinates": "com.google.guava:guava:33.0.0-jre", "classes": ["file:///g.jar"] },
        "with": { "coordinates": "a:b:1", "classes": ["file:///b.jar"], "sources": ["file:///b-s.jar"] },
        "classified": { "coordinates": "a:c:1:tests", "classes": ["file:///c.jar"] },
        "absent": { "coordinates": "a:d:1" },
    }});
    assert_eq!(
        missing(&model),
        [json!({ "group": "com.google.guava", "artifact": "guava", "version": "33.0.0-jre" })]
    );
    assert!(missing(&json!({})).is_empty());
}

#[test]
fn kept_sources_are_attached_while_their_files_are_there() {
    let dir = tempfile::tempdir().expect("dir");
    let jar = dir.path().join("guava-sources.jar");
    fs::write(&jar, "").expect("jar");
    let known = Known::from([
        ("com.google.guava:guava:33.0.0-jre".to_string(), jar.clone()),
        ("a:gone:1".to_string(), dir.path().join("gone.jar")),
        ("a:b:1".to_string(), jar.clone()),
    ]);
    let mut model = json!({ "libraries": {
        "guava": { "coordinates": "com.google.guava:guava:33.0.0-jre" },
        "gone": { "coordinates": "a:gone:1" },
        "with": { "coordinates": "a:b:1", "sources": ["file:///own.jar"] },
    }});
    attach(&mut model, &known);
    assert_eq!(
        model["libraries"]["guava"]["sources"],
        json!([crate::import::file_url(&jar)])
    );
    assert!(model["libraries"]["gone"]["sources"].is_null());
    assert_eq!(
        model["libraries"]["with"]["sources"],
        json!(["file:///own.jar"])
    );
}

#[test]
fn what_the_service_found_is_kept_with_what_was_found_before() {
    let answer = json!({ "sources": [
        { "group": "a", "artifact": "b", "version": "1", "path": "/s/b-1-sources.jar" },
        { "group": "a", "artifact": "c", "version": "1", "path": null },
    ]});
    let first = found(&answer);
    assert_eq!(
        first,
        Known::from([("a:b:1".to_string(), PathBuf::from("/s/b-1-sources.jar"))])
    );
    let dir = tempfile::tempdir().expect("dir");
    let data = dir.path().join("data");
    assert!(load(&data).is_empty());
    remember(&data, first).expect("keep");
    remember(
        &data,
        Known::from([("a:d:2".to_string(), PathBuf::from("/s/d.jar"))]),
    )
    .expect("more");
    assert_eq!(load(&data).len(), 2);
}
