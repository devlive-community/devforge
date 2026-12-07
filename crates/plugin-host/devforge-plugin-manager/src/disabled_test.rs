use std::fs;

use devforge_base::PluginId;

use super::DisabledList;

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

#[test]
fn a_missing_file_is_an_empty_list() {
    let dir = tempfile::tempdir().expect("tempdir");
    let list = DisabledList::load(dir.path().join("disabled-plugins.txt")).expect("load");
    assert!(list.disabled().is_empty() && list.quarantined().is_empty());
}

#[test]
fn round_trips_and_skips_bad_lines() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("plugins/disabled-plugins.txt");
    let mut list = DisabledList::load(path.clone()).expect("load");
    assert!(list.set_disabled(&id("lombok"), true));
    assert!(!list.set_disabled(&id("lombok"), true));
    assert!(list.set_quarantined(&id("maven"), true));
    list.save().expect("save");
    assert_eq!(
        fs::read_to_string(&path).expect("read"),
        "# DevForge plugins that stay off\norg.devlive.devforge.lombok\nquarantined org.devlive.devforge.maven\n"
    );

    let mut text = fs::read_to_string(&path).expect("read");
    text.push_str("\n  # note\nnot an id!\nquarantined ???\n");
    fs::write(&path, text).expect("write");
    let loaded = DisabledList::load(path).expect("load");
    assert_eq!(loaded, list);
}

#[test]
fn disabling_wins_over_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("disabled-plugins.txt");
    fs::write(
        &path,
        "quarantined org.devlive.devforge.maven\norg.devlive.devforge.maven\n",
    )
    .expect("write");
    let mut list = DisabledList::load(path).expect("load");
    assert!(list.is_disabled(&id("maven")) && !list.is_quarantined(&id("maven")));
    assert!(!list.set_quarantined(&id("maven"), true));

    assert!(list.set_quarantined(&id("gradle"), true));
    assert!(list.set_disabled(&id("gradle"), true));
    assert!(!list.is_quarantined(&id("gradle")));
    assert!(list.set_disabled(&id("gradle"), false));
    assert!(!list.is_disabled(&id("gradle")));
}
