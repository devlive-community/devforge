use super::*;

fn asked(pattern: &str, text: &str, replacement: Option<&str>) -> Asked {
    Asked {
        pattern: pattern.into(),
        text: text.into(),
        replacement: replacement.map(Into::into),
        ignore_case: false,
        multi_line: false,
        dot_all: false,
    }
}

fn code(asked: &Asked) -> String {
    tried(asked).expect_err("wrong").code().to_string()
}

#[test]
fn matches_are_told_with_their_groups() {
    let answer = tried(&asked(
        r"(?<user>\w+)@(\w+)(x)?",
        "😀 ann@home bo@work",
        None,
    ))
    .expect("matches");
    let first = &answer["matches"][0];
    assert_eq!((&first["from"], &first["to"]), (&json!(3), &json!(11)));
    assert_eq!(first["groups"][0], json!({ "name": "user", "text": "ann" }));
    assert_eq!(first["groups"][2], json!({ "name": null, "text": null }));
    assert_eq!(answer["matches"].as_array().map(Vec::len), Some(2));
    assert_eq!(answer["java"], r#""(?<user>\\w+)@(\\w+)(x)?""#);
    // Looking ahead and referring back.
    let answer = tried(&asked(r"(\w)\1(?=!)", "aa bb!", None)).expect("matches");
    assert_eq!(answer["matches"][0]["text"], "bb");
    let mut lines = asked("^B.", "a\nb\n", None);
    assert_eq!(tried(&lines).expect("none")["matches"], json!([]));
    (lines.ignore_case, lines.multi_line, lines.dot_all) = (true, true, true);
    assert_eq!(tried(&lines).expect("one")["matches"][0]["text"], "b\n");
}

#[test]
fn replacements_are_written_as_in_java() {
    let to = |replacement| {
        let answer = tried(&asked(r"(?<a>\w)-(\w)", "x-y, 1-2!", Some(replacement)));
        answer.map(|answer| answer["replaced"].as_str().expect("a text").to_string())
    };
    assert_eq!(to("$2${a}").expect("replaced"), "yx, 21!");
    // There is no group 20.
    assert_eq!(to(r"$20\$").expect("replaced"), "y0$, 20$!");
    for wrong in ["$3", "${b}", "$", "$x", "${a"] {
        assert_eq!(to(wrong).expect_err(wrong).code(), "tools.group-unknown");
    }
}

#[test]
fn a_wrong_or_endless_expression_is_said_so() {
    assert_eq!(code(&asked("(a", "", None)), "tools.regex-invalid");
    assert_eq!(
        code(&asked(r"(x+x+)+\1y", &"x".repeat(60), None)),
        "tools.regex-too-slow"
    );
    let many = tried(&asked("a", &"a".repeat(MOST + 1), None)).expect("matches");
    assert_eq!(many["limited"], true);
}
