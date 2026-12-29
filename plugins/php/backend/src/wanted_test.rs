use super::wanted;

#[test]
fn the_strongest_file_says_the_version() {
    let temp = tempfile::tempdir().expect("temp");
    let asked = |name: &str, text: &str| {
        std::fs::write(temp.path().join(name), text).expect("write");
        wanted(temp.path()).map(|wanted| (wanted.file, wanted.detail))
    };
    let says = |file: &str, detail: &str| Some((file.to_string(), detail.to_string()));
    let package = asked("composer.json", r#"{ "require": { "php": "^8.2" } }"#);
    assert_eq!(package, says("composer.json", "^8.2"));
    assert_eq!(asked(".php-version", "8.3\n"), says(".php-version", "8.3"));
}
