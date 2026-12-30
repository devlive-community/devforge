use super::*;

#[test]
fn versions_are_read_from_the_list() {
    let list = "<versions><version>1.8.22</version><version>2.2.20</version>\
                <version>2.5.0-RC2</version></versions>";
    let found = listed(list);
    let versions: Vec<_> = found.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, ["2.2.20", "2.5.0-RC2"]);
    assert!(
        found[0]
            .url
            .ends_with("/v2.2.20/kotlin-compiler-2.2.20.zip")
    );
}

#[test]
fn a_compiler_says_its_version_in_its_folder() {
    let dir = tempfile::tempdir().expect("dir");
    let bin = dir.path().join("kotlinc/bin");
    std::fs::create_dir_all(&bin).expect("folder");
    let program = bin.join(if cfg!(windows) {
        "kotlinc.bat"
    } else {
        KOTLINC
    });
    std::fs::write(&program, "").expect("program");
    assert_eq!(describe(&program), None);
    std::fs::write(dir.path().join("kotlinc/build.txt"), "2.2.20-release-333\n").expect("build");
    let sdk = describe(&program).expect("sdk");
    assert_eq!(sdk.version, "2.2.20");
    assert!(sdk.home.ends_with("kotlinc") && sdk.programs.len() == 1);
}
