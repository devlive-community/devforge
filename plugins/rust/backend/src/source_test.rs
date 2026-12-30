use super::*;

#[test]
fn tests_are_named_with_the_modules_around_them() {
    let text = r##"
mod shop;
/* fn main() {} /* nested */ #[test] */
const A: &str = r#"fn main() { "#;
const B: char = '{'; const C: char = '\''; const D: &str = "\"{";
fn first<'a>(x: &'a str) -> &'a str { x }

#[allow(dead_code)]
mod checks {
    use super::*;
    #[test]
    #[should_panic(expected = "]")]
    fn adds() { fn main() {} }

    mod inner {
        #[tokio::test(flavor = "multi_thread")]
        pub async fn waits() {}
    }
    #[test_case(1)]
    fn cases() {}
    fn helper() {}
}

fn main() {}
"##;
    let source = read(text);
    assert_eq!(source.main, Some(23));
    assert_eq!(
        source.tests,
        [
            (12, "checks::adds".to_string()),
            (16, "checks::inner::waits".to_string()),
            (19, "checks::cases::".to_string())
        ]
    );
    assert_eq!(
        source.suites,
        [(8, "checks".to_string()), (14, "checks::inner".to_string())]
    );
    let names: Vec<_> = source.modules.iter().map(|m| m.names.join("::")).collect();
    assert_eq!(names, ["shop"]);
}

#[test]
fn tests_of_common_libraries_are_known() {
    let text = r#"
#[rstest]
#[case(1)]
#[case::two(2)]
fn cases(#[case] count: u32) {}
#[rstest]
fn values(#[values(1, 2)] count: u32) {}
#[rstest]
fn once(fixture: u32) {}
proptest! {
    #[test]
    fn holds(count in 0..9u32) { prop_assert!(count < 9); }
}
mod outer {
    #[cfg(test)]
    #[path = "outer_test.rs"]
    mod tests;
}
mod plain;
"#;
    let source = read(text);
    assert_eq!(
        source.tests,
        [
            (4, "cases::".to_string()),
            (6, "values::".to_string()),
            (8, "once".to_string()),
            (11, "holds".to_string())
        ]
    );
    assert_eq!(source.suites, []);
    let module = |line, names: &[&str], path: Option<&str>| Module {
        line,
        names: names.iter().map(ToString::to_string).collect(),
        path: path.map(str::to_string),
    };
    assert_eq!(
        source.modules,
        [
            module(16, &["outer", "tests"], Some("outer_test.rs")),
            module(18, &["plain"], None)
        ]
    );
}

#[test]
fn half_written_text_is_read_too() {
    for text in [
        "#[test",
        "fn main() { \"",
        "/* ",
        "r#\"",
        "'",
        "'\\",
        "mod",
        "}}} fn main() {}",
        "é'é",
    ] {
        read(text);
    }
    assert_eq!(read("}\nfn main() {}").main, Some(1));
}
