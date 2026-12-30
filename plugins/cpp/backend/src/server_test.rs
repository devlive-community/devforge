use super::*;

#[test]
fn each_system_has_its_release() {
    for (os, arch, file, _, sha256) in FILES {
        let package = package(os, arch).expect("package");
        assert!(package.url.contains(file) && package.url.starts_with("https://github.com/"));
        assert_eq!(sha256.len(), 64);
    }
    assert_eq!(package("freebsd", "x86_64"), None);
}
