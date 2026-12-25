use super::*;

struct Open(Vec<(PathBuf, String)>);

impl Texts for Open {
    fn edited(&self) -> Vec<(PathBuf, String)> {
        self.0.clone()
    }
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a folder");
    for (name, text) in files {
        let path = folder.path().join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        std::fs::write(path, text).expect("a file");
    }
    folder
}

#[test]
fn searches_and_replaces_in_a_project() {
    let folder = project(&[
        ("src/A.java", "class A {\n  boolean é = a.equals(b);\n}\n"),
        ("src/B.java", "class B { }"),
        ("target/C.java", "class C { boolean x = a.equals(b); }"),
    ]);
    let root = folder.path();
    // What is in the editor counts.
    let open = root.join("src/B.java");
    let texts = Open(vec![(
        open.clone(),
        "class B { boolean x = c.equals(d); }".into(),
    )]);
    let ask = |method, params| answer(root, &texts, method, params);
    let params = json!({ "pattern": "$a$.equals($b$)", "template": "same($a$, $b$)" });
    let found = ask("search", params.clone()).expect("places");
    assert_eq!(found["count"], 2);
    assert_eq!(found["read"], 2);
    let first = &found["files"][0];
    assert_eq!(first["relative"], "src/A.java");
    assert_eq!(first["places"][0]["text"], "boolean é = a.equals(b);");
    assert_eq!(
        first["places"][0]["at"],
        json!({ "line": 1, "from": 14, "to": 25 })
    );
    assert_eq!(first["places"][0]["after"], "same(a, b)");

    let mut params = params;
    let place = |file: usize| {
        let file = &found["files"][file];
        let one = &file["places"][0];
        json!({ "path": file["path"], "start": one["start"], "end": one["end"] })
    };
    params["places"] = json!([place(1), { "path": open, "start": 0, "end": 1 }]);
    let change = ask("replace", params.clone()).expect("a change");
    assert_eq!((&change["done"], &change["left"]), (&json!(1), &json!(1)));
    let edit = &change["changeSet"]["changes"][0]["edits"][0];
    assert_eq!(
        (&edit["old"], &edit["text"]),
        (&json!("c.equals(d)"), &json!("same(c, d)"))
    );
    // What would be no Java is left.
    params["template"] = json!("same($a$");
    params["places"] = json!([place(0)]);
    assert_eq!(ask("replace", params).expect("a change")["left"], 1);
}

#[test]
fn tells_duplicates_with_their_code() {
    let code = "{\n    int a = 1;\n    b(a, 2);\n    c(a, 3);\n  }";
    let folder = project(&[
        ("A.java", &format!("class A {{\n  void m() {code}\n}}\n")),
        ("B.java", &format!("class B {{\n  int n() {code}\n}}\n")),
    ]);
    let ask = |method, params| answer(folder.path(), &Open(Vec::new()), method, params);
    let found = ask("duplicates", json!({ "least": 10 })).expect("groups");
    let place = &found["groups"][0]["places"][1];
    assert_eq!(place["relative"], "B.java");
    let code = ask("code", place.clone()).expect("the code");
    assert_eq!(code["code"], "int a = 1;\nb(a, 2);\nc(a, 3);");
    let gone = json!({ "path": place["path"], "start": 5, "end": 5000 });
    assert_eq!(
        ask("code", gone).expect_err("changed").code(),
        "patterns.changed"
    );
    assert_eq!(place["lines"], 3);
}
