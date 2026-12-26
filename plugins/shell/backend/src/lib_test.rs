use super::*;

#[test]
fn answers_for_both_kinds_of_files() {
    let args = |path: &str, text: &str, offset: usize| json!({ "path": path, "text": text, "offset": offset });
    let shell = answer(None, "analyze", args("/a.sh", "f() { :; }", 0)).expect("a structure");
    assert_eq!(shell["outline"][0]["name"], "f");
    let env = answer(Some(&[]), "analyze", args("/.env", "A=1", 0)).expect("a structure");
    assert_eq!(env["outline"][0]["name"], "A");
    let places = answer(Some(&[]), "definition", args("/.env", "A=1\nB=$A", 7)).expect("places");
    assert_eq!(places, json!([{ "path": "/.env", "start": 0, "end": 1 }]));
    assert!(answer(None, "rename", args("/a.sh", "", 0)).is_err());
}
