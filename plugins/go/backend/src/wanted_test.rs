use super::wanted;

#[test]
fn the_strongest_file_says_the_version() {
    let temp = tempfile::tempdir().expect("temp");
    let asked = |name: &str, text: &str| {
        std::fs::write(temp.path().join(name), text).expect("write");
        wanted(temp.path()).map(|wanted| (wanted.file, wanted.detail))
    };
    let says = |file: &str, detail: &str| Some((file.to_string(), detail.to_string()));
    assert_eq!(
        asked("go.mod", "module x\n\ngo 1.22 // why\n"),
        says("go.mod", "go 1.22")
    );
    assert_eq!(
        asked(".go-version", "1.20.3\n"),
        says(".go-version", "1.20.3")
    );
    assert!(super::gets_others("1.21.0") && super::gets_others("2.0"));
    assert!(!super::gets_others("1.20.9"));
}
