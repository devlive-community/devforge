use super::*;

#[test]
fn ranges_are_read_as_packages_write_them() {
    for (text, fit, unfit) in [
        (">=3.8,<3.13", "3.12.4", "3.13.0"),
        (">= 18 < 21", "20.1.0", "21.0.0"),
        ("^18 || ^20", "18.4.0", "19.0.0"),
        ("^7.4|^8.1", "8.3.0", "9.0.0"),
        ("^0.12", "0.12.9", "0.13.0"),
        ("^8.1", "8.4.2", "9.0.0"),
        ("~=3.10", "3.13.0", "4.0.0"),
        ("~> 3.2.1", "3.2.9", "3.3.0"),
        ("~1.2", "1.2.9", "1.3.0"),
        ("==3.11.*", "3.11.2", "3.12.0"),
        ("20.x", "20.9.0", "22.0.0"),
        ("v22.1", "22.1.0", "22.2.0"),
        (">=3.9, !=3.9.7", "3.10.0", "3.8.1"),
    ] {
        let range = Range::parse(text).expect(text);
        assert!(range.meets(fit), "{text} {fit}");
        assert!(!range.meets(unfit), "{text} {unfit}");
    }
    for text in ["lts/*", "node", "", "*", "14 - 18"] {
        assert_eq!(Range::parse(text), None, "{text}");
    }
}

#[test]
fn a_version_file_pins_what_matters() {
    let temp = tempfile::tempdir().expect("temp");
    let write = |name: &str, text: &str| std::fs::write(temp.path().join(name), text);
    write(".python-version", "# ours\n3.11.4\n").expect("write");
    write(".tool-versions", "nodejs 20.1.0\npython 3.9.1\n").expect("write");
    let own = pinned(temp.path(), &[".python-version"], 2).expect("pin");
    assert_eq!(
        (own.range.text().as_str(), own.detail.as_str()),
        ("3.11", "3.11.4")
    );
    let node = tool_versions(temp.path(), &["nodejs", "node"], 1).expect("node");
    assert_eq!(node.range.text(), "20");
    assert_eq!(tool_versions(temp.path(), &["ruby"], 2), None);
    write("mise.toml", "[tools]\nruby = \"3.3.1\"\n").expect("write");
    let ruby = tool_versions(temp.path(), &["ruby"], 2).expect("ruby");
    assert_eq!(
        (ruby.range.text().as_str(), ruby.file.as_str()),
        ("3.3", "mise.toml")
    );
    let project = "[project]\nrequires-python = \">=3.10\" # why\n";
    assert_eq!(assigned(project, "requires-python"), Some(">=3.10"));
}

#[test]
fn nothing_is_asked_for_when_what_is_there_will_do() {
    let wanted = || range("pyproject.toml", ">=3.10,<4");
    let none = answer("python", wanted(), || Some("3.12.1".into()));
    assert_eq!(none["requirements"], json!([]));
    assert_eq!(none["own"], "3.12.1");
    for own in [None, Some("3.9.6".to_string())] {
        let asked = answer("python", wanted(), || own);
        let asked = &asked["requirements"][0];
        assert_eq!(asked["version"], ">=3.10,<4");
        assert_eq!(asked["recommended"], "3.10");
        assert_eq!(asked["source"]["file"], "pyproject.toml");
    }
}
