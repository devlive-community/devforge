use super::*;
use crate::xml;

fn property(text: &str) -> Element {
    xml::read(text).expect("property")
}

#[test]
fn values_are_shown_as_php_has_them() {
    for (text, expected) in [
        (
            r#"<property type="string" size="2" encoding="base64">YWI=</property>"#,
            "\"ab\"",
        ),
        (
            r#"<property type="string" size="9" encoding="base64">YWI=</property>"#,
            "\"ab…\"",
        ),
        (r#"<property type="bool">0</property>"#, "false"),
        (r#"<property type="int">12</property>"#, "12"),
        (r#"<property type="null"/>"#, "null"),
        (
            r#"<property type="array" children="1" numchildren="3"/>"#,
            "array(3)",
        ),
        (
            r#"<property type="object" classname="Shop\Order" numchildren="1"/>"#,
            "Shop\\Order",
        ),
        (r#"<property type="uninitialized"/>"#, "uninitialized"),
    ] {
        assert_eq!(shown(&property(text)), expected, "{text}");
    }
}

#[test]
fn a_run_goes_through_the_plugins_program() {
    let launch = json!({ "command": "/bin/php", "args": ["a.php"], "cwd": "/work" });
    let answer = answer(launch, Path::new("/own"), "/x.so").expect("answer");
    let launch = &answer["launch"];
    assert_eq!(launch["command"], "/own");
    assert_eq!(launch["cwd"], "/work");
    let args = launch["args"].as_array().expect("args");
    assert_eq!(args[0], COMMAND);
    assert_eq!(args[1], answer["arguments"]["port"].to_string());
    assert_eq!(
        args[2..],
        [json!("/x.so"), json!("/bin/php"), json!("a.php")]
    );
}

#[test]
fn xdebug_is_loaded_only_where_php_has_it_not() {
    assert!(settings("", 9).starts_with("xdebug.mode=debug\n"));
    assert!(settings("/a b/x.so", 9).starts_with("zend_extension=\"/a b/x.so\"\n"));
}

#[test]
fn an_installed_xdebug_is_found() {
    let dir = tempfile::tempdir().expect("dir");
    assert_eq!(installed(dir.path()), None);
    std::fs::write(dir.path().join("opcache.so"), "").expect("file");
    assert_eq!(installed(dir.path()), None);
    let file = dir.path().join("xdebug.so");
    std::fs::write(&file, "").expect("file");
    assert_eq!(installed(dir.path()), Some(file));
}
