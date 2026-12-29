use super::wanted;

#[test]
fn the_strongest_file_says_the_version() {
    let temp = tempfile::tempdir().expect("temp");
    let asked = |name: &str, text: &str| {
        std::fs::write(temp.path().join(name), text).expect("write");
        wanted(temp.path()).map(|wanted| (wanted.file, wanted.detail))
    };
    let says = |file: &str, detail: &str| Some((file.to_string(), detail.to_string()));
    let setup = "[options]\npython_requires = >=3.8\n";
    assert_eq!(asked("setup.cfg", setup), says("setup.cfg", ">=3.8"));
    let poetry = "[tool.poetry.dependencies]\npython = \"^3.10\"\n";
    assert_eq!(
        asked("pyproject.toml", poetry),
        says("pyproject.toml", "^3.10")
    );
    // The name of an environment is no version.
    assert_eq!(
        asked(".python-version", "ours\n"),
        says("pyproject.toml", "^3.10")
    );
    let pinned = asked(".python-version", "3.12.1\n");
    assert_eq!(pinned, says(".python-version", "3.12.1"));
}
