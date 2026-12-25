use super::*;

#[test]
fn a_package_is_named_after_its_computers() {
    let name = |triple| package_name("1.2.3", triple);
    assert_eq!(
        name("x86_64-unknown-linux-gnu").as_deref(),
        Some("devforge-server-1.2.3-linux-x86_64.tar.gz")
    );
    assert_eq!(
        name("aarch64-apple-darwin").as_deref(),
        Some("devforge-server-1.2.3-macos-aarch64.tar.gz")
    );
    assert_eq!(name("x86_64-pc-windows-msvc"), None);
}

#[test]
fn it_needs_a_folder() {
    assert!(run_command(&[]).is_err());
    assert!(run_command(&["--debug".into()]).is_err());
}
