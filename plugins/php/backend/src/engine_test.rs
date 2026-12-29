use super::*;

#[test]
fn a_file_has_an_address_and_back() {
    let file = Path::new("/work/it's a 100% ü/a.php");
    let there = address(file);
    assert_eq!(there, "file:///work/it%27s%20a%20100%25%20%C3%BC/a.php");
    assert_eq!(path(&there).as_deref(), Some(file));
    assert_eq!(
        address(Path::new(r"C:\a b\c.php")),
        "file:///C:/a%20b/c.php"
    );
    assert_eq!(path("file:///C:/a%20b/c.php"), Some("C:/a b/c.php".into()));
    assert_eq!(path("dbgp://1"), None);
}

#[test]
fn packets_are_told_apart() {
    let mut from: &[u8] = b"4\0<a/>\0";
    assert_eq!(packet(&mut from).expect("packet").name, "a");
    assert_eq!(packet(&mut from), None);
    assert_eq!(packet(&mut &b"999999999999\0"[..]), None);
}

#[test]
fn arguments_are_quoted() {
    assert_eq!(quoted(r#"$a["b\c"]"#), r#""$a[\"b\\c\"]""#);
}
