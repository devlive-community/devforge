use super::*;

#[test]
fn a_compiler_is_called_after_who_made_it() {
    let target = "\nTarget: arm64-apple-darwin27.3.0\nThread model: posix";
    for (first, wanted) in [
        ("Apple clang version 21.0.0 (clang-2100.0.1)", "apple"),
        ("Homebrew clang version 17.0.6", "llvm"),
        ("Ubuntu clang version 18.1.3 (1ubuntu1)", "llvm"),
        ("gcc-15 (Homebrew GCC 15.1.0) 15.1.0", "gcc"),
    ] {
        assert_eq!(vendor(&format!("{first}{target}")), wanted, "{first}");
    }
}

#[test]
fn the_compiler_for_cpp_is_the_one_beside() {
    let dir = tempfile::tempdir().expect("dir");
    let ending = std::env::consts::EXE_SUFFIX;
    let put = |name: &str| {
        let path = dir.path().join(format!("{name}{ending}"));
        std::fs::write(&path, "").expect("write");
        path
    };
    let (gcc, gxx) = (put("gcc-15"), put("g++-15"));
    let clang = put("clang");
    assert_eq!(plus(&gcc), Some(gxx));
    assert_eq!(plus(&clang), None);
}
