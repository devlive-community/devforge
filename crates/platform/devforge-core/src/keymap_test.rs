use std::collections::BTreeMap;

use super::{Conflict, KeyOs, KeySequence, Keymap, Keystroke};

fn seq(text: &str) -> KeySequence {
    KeySequence::parse(text, KeyOs::Other).expect("sequence")
}

fn map(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<KeySequence>> {
    entries
        .iter()
        .map(|(action, keys)| ((*action).to_string(), keys.iter().map(|k| seq(k)).collect()))
        .collect()
}

#[test]
fn reads_keystrokes_in_any_spelling_and_writes_them_canonically() {
    let mac = Keystroke::parse("CmdOrCtrl+Shift+f", KeyOs::Mac).expect("mac");
    assert_eq!(mac.to_string(), "Shift+Cmd+F");
    let other = Keystroke::parse("shift+CommandOrControl+F", KeyOs::Other).expect("other");
    assert_eq!(other.to_string(), "Ctrl+Shift+F");
    let named = Keystroke::parse("Option+Control+ArrowUp", KeyOs::Mac).expect("named");
    assert_eq!(named.to_string(), "Ctrl+Alt+Up");
    assert_eq!(
        Keystroke::parse("Ctrl++", KeyOs::Other)
            .expect("plus")
            .to_string(),
        "Ctrl+Plus"
    );
    assert_eq!(
        Keystroke::parse("Cmd+,", KeyOs::Mac)
            .expect("comma")
            .to_string(),
        "Cmd+,"
    );
    assert_eq!(
        Keystroke::parse("Ctrl+minus", KeyOs::Other).expect("minus"),
        Keystroke::parse("Ctrl+-", KeyOs::Other).expect("-")
    );
    assert_eq!(
        Keystroke::parse("f12", KeyOs::Other)
            .expect("f")
            .to_string(),
        "F12"
    );
    assert!(
        !Keystroke::parse("F12", KeyOs::Other)
            .expect("f")
            .has_command_modifier()
    );
}

#[test]
fn rejects_unknown_or_doubled_parts() {
    for text in ["Ctrl+Hyper+A", "Ctrl+Ctrl+A", "Ctrl+", "F25", "Ctrl+AB", ""] {
        let error = Keystroke::parse(text, KeyOs::Other).expect_err(text);
        assert_eq!(error.code(), "keymap.keystroke.invalid", "{text}");
    }
    let error = KeySequence::parse("Ctrl+A Ctrl+B Ctrl+C", KeyOs::Other).expect_err("long");
    assert_eq!(error.code(), "keymap.sequence.invalid");
    let error = KeySequence::parse("  ", KeyOs::Other).expect_err("empty");
    assert_eq!(error.code(), "keymap.sequence.invalid");
}

#[test]
fn chords_are_written_with_a_space() {
    let chord = seq("ctrl+k  ctrl+s");
    assert_eq!(chord.to_string(), "Ctrl+K Ctrl+S");
    assert_eq!(chord.strokes().len(), 2);
    assert!(seq("Ctrl+K").is_prefix_of(&chord));
    assert!(!chord.is_prefix_of(&seq("Ctrl+K")));
}

#[test]
fn user_bindings_replace_the_defaults_of_an_action() {
    let keymap = Keymap::new(
        map(&[("save", &["Ctrl+S"]), ("find", &["Ctrl+Shift+F"])]),
        map(&[("save", &["Ctrl+Alt+S", "F2"]), ("find", &[])]),
    );
    assert_eq!(keymap.effective("save"), [seq("Ctrl+Alt+S"), seq("F2")]);
    assert!(keymap.effective("find").is_empty());
    assert_eq!(keymap.defaults("find"), [seq("Ctrl+Shift+F")]);
    assert!(keymap.is_customized("find"));
    assert!(keymap.effective("unknown").is_empty());
    assert_eq!(
        keymap.bindings(),
        [
            (seq("F2"), "save".to_string()),
            (seq("Ctrl+Alt+S"), "save".to_string())
        ]
    );
}

#[test]
fn finds_equal_and_prefix_conflicts() {
    let keymap = Keymap::new(
        map(&[
            ("a", &["Ctrl+K"]),
            ("b", &["Ctrl+K Ctrl+S"]),
            ("c", &["Ctrl+Shift+F"]),
            ("d", &["Ctrl+Shift+F"]),
            ("e", &["Ctrl+K Ctrl+T"]),
            ("f", &["Ctrl+O", "Ctrl+O"]),
        ]),
        BTreeMap::new(),
    );
    assert_eq!(
        keymap.conflicts(),
        [
            Conflict {
                sequence: "Ctrl+K".into(),
                actions: vec!["a".into(), "b".into(), "e".into()],
            },
            Conflict {
                sequence: "Ctrl+Shift+F".into(),
                actions: vec!["c".into(), "d".into()],
            },
        ]
    );
    assert_eq!(keymap.clashes("x", &seq("Ctrl+K Ctrl+S")), ["a", "b"]);
    assert_eq!(keymap.clashes("b", &seq("Ctrl+K Ctrl+S")), ["a"]);
    assert!(keymap.clashes("x", &seq("Ctrl+J")).is_empty());
}
