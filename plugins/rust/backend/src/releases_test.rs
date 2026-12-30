use super::*;

#[test]
fn the_last_version_and_those_before_are_offered() {
    let stable = "[pkg.rust-docs]\nversion = \"9.9.9\"\n[pkg.rust]\nversion = \"1.101.1 (4fe83d837 2026-12-22)\"\n";
    let found = listed(stable, "aarch64-apple-darwin");
    let versions: Vec<_> = found.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(
        (versions[0], versions[1], versions.len()),
        ("1.101.1", "1.81.0", 21)
    );
    let url = "https://static.rust-lang.org/dist/rust-1.101.1-aarch64-apple-darwin.tar.gz";
    assert_eq!(found[0].url, url);
    assert!(listed("", "x").is_empty());
}

#[test]
fn components_come_into_one_folder() {
    let dir = tempfile::tempdir().expect("dir");
    let write = |path: &str| {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(path, "").expect("file");
    };
    for path in [
        "rustc/bin/rustc",
        "rustc/lib/a.so",
        "rustc/manifest.in",
        "cargo/bin/cargo",
        "rust-std/lib/rustlib/x/std",
        "rust-docs/share/doc/index.html",
    ] {
        write(path);
    }
    fs::write(
        dir.path().join("components"),
        "rustc\ncargo\nrust-std\nrust-docs\n",
    )
    .expect("list");
    assemble(dir.path()).expect("assembled");
    let there = |path: &str| dir.path().join(path).exists();
    assert!(there("bin/rustc") && there("bin/cargo"));
    assert!(there("lib/a.so") && there("lib/rustlib/x/std"));
    assert!(!there("rustc") && !there("rust-docs") && !there("share") && !there("manifest.in"));
    assemble(dir.path()).expect("a folder of another kind is left alone");
}
