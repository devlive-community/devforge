use std::path::Path;

use super::{class, jdk};

#[test]
fn a_class_is_led_back_to_its_archive() {
    let found =
        class("jdt://contents/spring-core-6.jar/org.springframework.util/Assert.class?=a/b");
    let found = found.expect("a class");
    assert_eq!(found["archive"], "spring-core-6.jar");
    assert_eq!(found["entry"], "org/springframework/util/Assert.class");
    assert!(class("jdt://jarentry/x").is_none());
}

#[test]
fn a_jdk_is_shown_by_its_sources() {
    let library = jdk(Path::new("/jdks/21"), "JDK 21");
    assert_eq!(library["sources"][0], "jar:///jdks/21/lib/src.zip!/");
}
