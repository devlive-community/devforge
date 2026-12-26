use std::collections::BTreeMap;

use devforge_core::{KeyOs, KeySequence};

use super::{over, read};

fn keys(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<KeySequence>> {
    entries
        .iter()
        .map(|(action, keys)| {
            let keys = keys
                .iter()
                .map(|key| KeySequence::parse(key, KeyOs::Other).expect("key"));
            ((*action).to_string(), keys.collect())
        })
        .collect()
}

#[test]
fn a_scheme_takes_its_keys_from_the_other_actions() {
    let defaults = keys(&[
        ("open", &["Ctrl+O", "F3"]),
        ("find", &["Ctrl+P"]),
        ("comment", &["Ctrl+K"]),
        ("save", &["Ctrl+S"]),
        ("close", &["Ctrl+W"]),
    ]);
    let scheme = keys(&[
        ("find", &["Ctrl+O"]),
        ("fold", &["Ctrl+S"]),
        ("save", &["Ctrl+K S"]),
        ("close", &[]),
    ]);
    let expected = keys(&[
        ("open", &["F3"]),
        ("find", &["Ctrl+O"]),
        // The start of a chord cannot be a key of its own.
        ("comment", &[]),
        ("save", &["Ctrl+K S"]),
        ("close", &[]),
    ]);
    assert_eq!(over(defaults, &scheme), expected);
}

#[test]
fn a_scheme_file_may_differ_by_system() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("scheme.json");
    let write = |text: &str| std::fs::write(&file, text).expect("write");
    write(
        r#"{"keybindings": {"a": ["CmdOrCtrl+P"], "b": {"mac": ["Cmd+Alt+F"], "other": ["Ctrl+H"]}}}"#,
    );
    let text = |os| {
        let keys = read(&file, os).expect("scheme");
        [&keys["a"], &keys["b"]].map(|keys| keys[0].to_string())
    };
    assert_eq!(text(KeyOs::Mac), ["Cmd+P", "Alt+Cmd+F"]);
    assert_eq!(text(KeyOs::Other), ["Ctrl+P", "Ctrl+H"]);

    // A key that is none is refused on every system.
    write(r#"{"keybindings": {"a": {"mac": ["Hyper+P"], "other": []}}}"#);
    let error = read(&file, KeyOs::Other).expect_err("no key");
    assert_eq!(error.code(), "keymap.scheme.invalid");
    write(r#"{"keys": {}}"#);
    assert!(read(&file, KeyOs::Other).is_err());
}
