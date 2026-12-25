use super::*;

#[test]
fn a_chosen_program_goes_before_that_on_the_path() {
    let dir = tempfile::tempdir().expect("a folder");
    let file = |folder: &str| {
        let folder = dir.path().join(folder);
        std::fs::create_dir_all(&folder).expect("made");
        let path = folder.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&path, "").expect("written");
        path
    };
    let (one, two, three) = (file("one"), file("two"), file("three"));
    let path = one.parent().expect("a folder").display().to_string();
    let variable = |name: &str| (name == "PATH").then(|| path.clone());
    let folders = [two.parent().expect("a folder").to_path_buf()];
    let chosen = three.display().to_string();
    let find = |name, chosen| find(name, chosen, &folders, &variable);
    assert_eq!(find("tool", &chosen).expect("found"), Some(three));
    assert_eq!(find("tool", " ").expect("found"), Some(one.clone()));
    assert_eq!(find("other", "").expect("none"), None);
    let gone = find("tool", "/gone/tool").expect_err("gone");
    assert_eq!(gone.code(), "native.program-not-found");
    assert_eq!(all("tool", &folders, &variable), [one.clone(), two.clone()]);
    assert_eq!(path_with(&one, &variable), None);
    let with = path_with(&two, &variable).expect("another");
    assert!(with.starts_with(&two.parent().expect("a folder").display().to_string()));
}

#[test]
fn variables_are_names_with_values() {
    let set = |entry: &str| variables(&[entry.to_string(), " ".into()], Some("/bin"));
    assert_eq!(
        Value::Object(set("A=b=c").expect("set")),
        json!({ "PATH": "/bin", "A": "b=c" })
    );
    assert_eq!(
        set("=b").expect_err("no name").code(),
        "native.environment-invalid"
    );
}
