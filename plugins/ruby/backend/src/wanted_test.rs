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
        asked(".ruby-version", "ruby-3.2.1\n"),
        says(".ruby-version", "3.2.1")
    );
    let gems = "source \"https://rubygems.org\"\nruby '~> 3.3'\n";
    assert_eq!(asked("Gemfile", gems), says("Gemfile", "~> 3.3"));
}
