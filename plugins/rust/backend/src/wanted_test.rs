use super::wanted;

#[test]
fn the_strongest_file_says_the_version() {
    let temp = tempfile::tempdir().expect("temp");
    let asked = |name: &str, text: &str| {
        std::fs::write(temp.path().join(name), text).expect("write");
        wanted(temp.path()).map(|wanted| (wanted.file, wanted.detail))
    };
    let says = |file: &str, detail: &str| Some((file.to_string(), detail.to_string()));
    let package = "[package]\nname = \"x\"\nrust-version = \"1.80\"\n";
    assert_eq!(asked("Cargo.toml", package), says("Cargo.toml", "1.80"));
    assert_eq!(asked("rust-toolchain.toml", "[toolchain]\n"), None);
}
