use super::{Dockerfile, parse};

fn words(text: &str, file: &Dockerfile, at: usize) -> Vec<String> {
    let words = &file.instructions[at].words;
    words.iter().map(|w| w.of(text).to_string()).collect()
}

#[test]
fn instructions_go_on_over_lines_and_comments() {
    let text = "FROM a AS b\nRUN one \\\n  # why\n\n  && \"two three\" \\\n  four\nCMD x\n";
    let file = parse(text);
    let names: Vec<_> = file.instructions.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["FROM", "RUN", "CMD"]);
    assert_eq!(
        words(text, &file, 1),
        ["one", "&&", "\"two three\"", "four"]
    );
    assert_eq!(file.comments.len(), 1);
    assert!(file.instructions[1].span.of(text).ends_with("four"));
}

#[test]
fn stages_know_their_names_and_reach_to_the_next() {
    let text = "ARG V=1\nFROM a as build\nRUN x\nFROM b\nCOPY . .\n";
    let file = parse(text);
    assert_eq!(file.stages.len(), 2);
    assert_eq!(file.stages[0].name.expect("name").of(text), "build");
    assert_eq!(file.stages[0].span.of(text), "FROM a as build\nRUN x");
    assert_eq!(file.stages[1].name, None);
    let stages: Vec<_> = file.instructions.iter().map(|i| i.stage).collect();
    assert_eq!(stages, [None, Some(0), Some(0), Some(1), Some(1)]);
}

#[test]
fn heredocs_are_no_instructions() {
    let text = "FROM a\nRUN <<EOF\nFROM b\nEOF\nCOPY <<-\"X\" /f\nhi\n\tX\nCMD y\n";
    let file = parse(text);
    let names: Vec<_> = file.instructions.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["FROM", "RUN", "COPY", "CMD"]);
    assert_eq!(file.instructions[1].heredocs[0].body.of(text), "FROM b\n");
    assert_eq!(file.instructions[2].heredocs[0].body.of(text), "hi\n");
    let open = parse("FROM a\nRUN <<EOF\nx");
    assert!(!open.instructions[1].heredocs[0].closed);
    assert!(!parse("FROM a\nRUN <<EOF").instructions[1].heredocs[0].closed);
}

#[test]
fn another_escape_leaves_backslashes_alone() {
    let text = "# escape=`\nFROM a\nCOPY x C:\\\nRUN a `\n  b\n";
    let file = parse(text);
    assert_eq!(file.instructions.len(), 3);
    assert_eq!(words(text, &file, 1), ["x", "C:\\"]);
    assert_eq!(words(text, &file, 2), ["a", "b"]);
}

#[test]
fn any_text_is_read() {
    for text in [
        "",
        "\\",
        "\\\n",
        "\"",
        "é\\",
        "RUN é \"用",
        "\r\n#\r\nX",
        "FROM",
        "ONBUILD",
        "RUN <<A <<B",
    ] {
        parse(text);
    }
}
