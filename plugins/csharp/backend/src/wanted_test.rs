use super::wanted;

#[test]
fn the_strongest_file_says_the_version() {
    let temp = tempfile::tempdir().expect("temp");
    let asked = |name: &str, text: &str| {
        std::fs::write(temp.path().join(name), text).expect("write");
        wanted(temp.path()).map(|wanted| (wanted.file, wanted.detail))
    };
    let says = |file: &str, detail: &str| Some((file.to_string(), detail.to_string()));
    let of = |roll: &str| format!(r#"{{ "sdk": {{ "version": "8.0.100"{roll} }} }}"#);
    assert_eq!(
        asked("global.json", &of("")),
        says("global.json", "8.0.100")
    );
    let newer = asked("global.json", &of(r#", "rollForward": "latestMajor""#));
    assert_eq!(newer, says("global.json", ">=8.0.100"));
}
