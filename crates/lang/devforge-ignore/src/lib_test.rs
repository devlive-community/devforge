use super::*;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a folder");
    for file in [
        ".git/config",
        ".env",
        "app.log",
        "#notes",
        "a[1].txt",
        "web/dist/app.js",
        "web/debug.log",
        "api/dist/api.jar",
    ] {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        fs::write(path, "").expect("written");
    }
    dir
}

/// What is offered at `|`, as it is inserted.
fn offered(text: &str) -> Vec<String> {
    offered_by(text, Reach::Everywhere)
}

fn offered_by(text: &str, reach: Reach) -> Vec<String> {
    let dir = project();
    let offset = text.find('|').expect("a cursor");
    let path = dir.path().join(".gitignore");
    let args = json!({ "path": path, "text": text.replace('|', ""), "offset": offset });
    let answer = answer(args, reach).expect("an answer");
    let items = answer["items"].as_array().expect("items");
    items
        .iter()
        .map(|item| {
            assert_eq!(item["end"], offset);
            item["insert"].as_str().expect("text").to_string()
        })
        .collect()
}

#[test]
fn files_and_folders_are_offered_folders_first() {
    let all = ["api/", "web/", "\\#notes", ".env", "a\\[1].txt", "app.log"];
    assert_eq!(offered("|"), all);
    assert_eq!(offered("*.x\r\nw|\r\n"), all);
    // After another sign, `#` has no meaning.
    assert_eq!(offered("/|")[2], "#notes");
    assert_eq!(offered("!web/|"), ["dist/", "debug.log"]);
    assert_eq!(offered("web/dist/a|"), ["app.js"]);
}

#[test]
fn signs_lead_to_several_folders() {
    assert_eq!(offered("*/|"), ["dist/", "debug.log"]);
    assert_eq!(offered("*/dist/|"), ["api.jar", "app.js"]);
    assert!(offered("**/|").contains(&"api.jar".to_string()));
    assert_eq!(offered("*.|"), ["*.jar", "*.js", "*.log", "*.txt"]);
    assert_eq!(offered("web/*.|"), ["*.log"]);
    assert_eq!(offered("/*.|"), ["*.log", "*.txt"]);
    let beside = |text| offered_by(text, Reach::Beside);
    assert_eq!(beside("*.|"), ["*.log", "*.txt"]);
    assert_eq!(beside("**/*.|"), ["*.jar", "*.js", "*.log", "*.txt"]);
}

#[test]
fn nothing_is_offered_where_no_name_can_be() {
    for text in ["# a|", "../|", "gone/|"] {
        assert_eq!(offered(text), [""; 0], "{text}");
    }
    // It is there already.
    assert_eq!(offered("web/debug.log\nweb/|"), ["dist/"]);
}
