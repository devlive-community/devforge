use super::wanted;

#[test]
fn the_strongest_file_says_the_version() {
    let temp = tempfile::tempdir().expect("temp");
    let asked = |name: &str, text: &str| {
        std::fs::write(temp.path().join(name), text).expect("write");
        wanted(temp.path()).map(|wanted| (wanted.file, wanted.detail))
    };
    let says = |file: &str, detail: &str| Some((file.to_string(), detail.to_string()));
    let engines = asked("package.json", r#"{ "engines": { "node": ">=20" } }"#);
    assert_eq!(engines, says("package.json", ">=20"));
    // The newest there is, whichever that is.
    assert_eq!(asked(".nvmrc", "lts/*\n"), says("package.json", ">=20"));
    assert_eq!(
        asked(".node-version", "v22.1.0\n"),
        says(".node-version", "v22.1.0")
    );
}
