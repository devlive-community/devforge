use super::*;

fn target(name: &str, options: Value) -> Target {
    Target {
        name: name.into(),
        kind: "com.example.sample/box".into(),
        options,
    }
}

#[test]
fn targets_are_kept_with_the_project() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    assert_eq!(list(root).expect("none"), []);
    let one = target(
        "Box",
        json!({ "host": "a", "ports": ["80"], "more": { "x": 1 } }),
    );
    save(root, &one, None).expect("saved");
    save(root, &target("another", json!({})), None).expect("saved");
    assert_eq!(find(root, "Box").expect("found"), one);
    let names = |root: &Path| -> Vec<String> {
        let all = list(root).expect("listed");
        all.into_iter().map(|target| target.name).collect()
    };
    assert_eq!(names(root), ["another", "Box"]);

    let code = |result: Result<()>| result.expect_err("refused").code().to_string();
    assert_eq!(code(save(root, &one, None)), "run.target.exists");
    assert_eq!(code(save(root, &one, Some("another"))), "run.target.exists");
    assert_eq!(
        code(save(root, &target(" ", json!({})), None)),
        "run.target.no-name"
    );
    assert_eq!(code(delete(root, "gone")), "run.target.unknown");
    save(root, &target("Case", json!({})), Some("Box")).expect("renamed");
    delete(root, "another").expect("deleted");
    assert_eq!(names(root), ["Case"]);

    std::fs::write(root.join(FILE), "[[target]]\nname = 1").expect("written");
    assert_eq!(list(root).expect_err("malformed").code(), "run.target.file");
}

#[test]
fn a_type_is_for_the_systems_it_names() {
    let manifest = Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n\
         [compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("a manifest");
    let payload = |platforms: Value| {
        json!({ "id": "box", "title": "t", "impl": "box", "platforms": platforms,
                "schema": { "type": "object" } })
    };
    let read = |payload: &Value| target_type(&manifest, payload);
    let found = read(&payload(json!([]))).expect("valid").expect("here");
    assert_eq!(found.id, "com.example.sample/box");
    let here = json!([std::env::consts::OS]);
    assert!(read(&payload(here)).expect("valid").is_some());
    assert!(read(&payload(json!(["plan9"]))).expect("valid").is_none());
    assert!(
        read(&json!({ "id": "a/b", "title": "t", "impl": "x", "schema": { "type": "object" } }))
            .is_err()
    );
    assert!(read(&json!({ "id": "a", "title": "t", "impl": "x", "schema": {} })).is_err());
}
