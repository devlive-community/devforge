use super::*;

fn styled(text: &str, style: &str) -> Vec<String> {
    analyze(text, false)
        .highlights
        .iter()
        .filter(|h| h.style == style)
        .flat_map(|h| h.spans.chunks(2))
        .map(|s| text[s[0]..s[1]].to_string())
        .collect()
}

#[test]
fn colors_a_script() {
    let text = "#!/bin/sh\ngreet() {\n  local who=\"$1\"\n  echo -n \"hi $who!\" # x\n}\nif greet me; then git status; fi\n";
    assert_eq!(styled(text, "comment"), ["#!/bin/sh", "# x"]);
    assert_eq!(styled(text, "keyword"), ["{", "}", "if", "then", "fi"]);
    // `git` is neither the shell's nor the script's.
    assert_eq!(
        styled(text, "function"),
        ["greet", "local", "echo", "greet"]
    );
    assert_eq!(styled(text, "constant"), ["who", "$1", "$who"]);
    assert_eq!(styled(text, "string"), ["\"", "\"", "\"hi ", "!\""]);
    assert_eq!(styled(text, "property"), ["-n"]);
}

#[test]
fn outlines_and_folds() {
    let text = "# a\n# b\nouter() {\n  inner() {\n    :\n  }\n}\nlast() { :; }\n";
    let structure = analyze(text, false);
    let names: Vec<_> = structure.outline.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["outer", "last"]);
    assert_eq!(structure.outline[0].children[0].name, "inner");
    assert!(structure.folds.contains(&Span::new(0, 7)));
    assert!(structure.folds.iter().all(|f| f.of(text).contains('\n')));
}

#[test]
fn zsh_gets_no_problems() {
    let text = "if [ a ] { echo";
    assert!(!analyze(text, false).diagnostics.is_empty());
    assert!(analyze(text, true).diagnostics.is_empty());
}

#[test]
fn tests_of_bats_are_no_problems() {
    let text = "setup() {\n  x=1\n}\n\n@test \"adds {two}\" {\n  run echo 2\n  [ \"$output\" = 2 ]\n}\n\n@test 'other' {\n  true\n}\n";
    assert!(analyze(text, false).diagnostics.is_empty());
}
