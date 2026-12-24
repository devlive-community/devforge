use super::*;

fn found<'a>(name: &str, text: &'a str) -> Vec<&'a str> {
    misspelled(Path::new(name), text, &crate::dictionary::has)
        .into_iter()
        .map(|word| &text[word])
        .collect()
}

#[test]
fn comments_are_read_and_code_is_not() {
    let text = "/** Recieves a thing. */\nclass Shpo {\n  String s = \"wrnog // wrnog\"; // teh lenght\n  char c = '\"'; /* seperate */\n}\n";
    assert_eq!(found("A.java", text), ["Recieves", "lenght", "seperate"]);
    assert_eq!(
        found("a.rs", "fn f<'a>(x: &'a str) {} // seperate"),
        ["seperate"]
    );
    assert_eq!(
        found("a.yml", "a: b#wrnog\n# seperate\nb: \"# wrnog\"\n"),
        ["seperate"]
    );
    assert_eq!(found("a.properties", "a=it's\n# seperate\n"), ["seperate"]);
    assert_eq!(found("a.sql", "select 'wrnog' -- seperate\n"), ["seperate"]);
    assert_eq!(found("a.xml", "<wrnog/><!-- seperate -->"), ["seperate"]);
}

#[test]
fn what_names_code_is_left_out() {
    let text = "/**\n * Calls {@code wrnog} and `wrnog` of <wrnog>, see https://wrnog.example/wrnog.\n * @param wrnog the seperate one\n * @author Wrnog Wrnogsen\n * @see Wrnog\n * fooWrnog wrnog_x WRNOG wrnog2 wrnog() don't it’s\n */";
    assert_eq!(found("A.java", text), ["seperate", "wrnog"]);
    // A word of a name in the code is no mistake.
    assert_eq!(
        found("A.java", "// the frobnicator\nint maxFrobnicator;"),
        Vec::<&str>::new()
    );
}

#[test]
fn prose_is_read_whole_but_its_code() {
    let text = "# Teh titel\n\nA well-knwon *seperate* word, 使用 wrnog。\n\n```java\nint wrnog;\n```\n\n``wrnog ` wrnog`` and [lnik](https://x.example)\n";
    assert_eq!(
        found("README.md", text),
        ["titel", "knwon", "seperate", "wrnog"]
    );
}

#[test]
fn unfinished_text_is_read_too() {
    for text in [
        "/* seperate",
        "\"seperate",
        "'''",
        "`",
        "// `seperate",
        "/** {@code",
        "// <",
        "@",
        "/** @param",
    ] {
        found("A.java", text);
        found("a.md", text);
        found("a.py", text);
    }
}
