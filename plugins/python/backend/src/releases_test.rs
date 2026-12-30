use super::*;

#[test]
fn the_plain_build_for_the_system_is_taken() {
    let sums = "aa  cpython-3.14.1+20261215-aarch64-apple-darwin-install_only_stripped.tar.gz\n\
                bb  cpython-3.14.1+20261215-aarch64-apple-darwin-freethreaded-install_only_stripped.tar.gz\n\
                cc  cpython-3.15.0a3+20261215-aarch64-apple-darwin-install_only_stripped.tar.gz\n\
                dd  cpython-3.14.1+20261215-x86_64-apple-darwin-install_only_stripped.tar.gz\n";
    let found = listed(sums, "https://github.com/f", "aarch64-apple-darwin");
    let versions: Vec<_> = found.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, ["3.14.1", "3.15.0-a3"]);
    assert_eq!(found[0].sum, Sum::Sha256("aa".into()));
    assert!(
        found[0]
            .url
            .starts_with("https://github.com/f/cpython-3.14.1%2B20261215-")
    );
}
