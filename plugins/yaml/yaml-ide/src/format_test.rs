use super::{Declined, format};

fn check(before: &str, after: &str) {
    assert_eq!(format(before, 2).as_deref(), Ok(after));
    assert_eq!(format(after, 2).as_deref(), Ok(after), "formatted again");
}

#[test]
fn collections_are_indented_one_level() {
    check(
        "server:\n    port:   8080\n    hosts:\n        - a\n        -   name :  b\n            on: true\n        -\n            x: 1\nlist:\n- 1\n- - 2\n  - 3\n",
        "server:\n  port: 8080\n  hosts:\n    - a\n    - name: b\n      on: true\n    -\n      x: 1\nlist:\n- 1\n- - 2\n  - 3\n",
    );
    assert_eq!(
        format("a:\n  b:\n    - c: 1\n      d:\n        e: 2\n", 4).as_deref(),
        Ok("a:\n    b:\n        - c: 1\n          d:\n              e: 2\n")
    );
}

#[test]
fn block_scalars_move_whole() {
    check(
        "a:\n    run: |\n        if x; then\n          y\n\n        fi\n    fold: >-\n     text\n    dig: |2\n          two more\n",
        "a:\n  run: |\n    if x; then\n      y\n\n    fi\n  fold: >-\n    text\n  dig: |2\n        two more\n",
    );
    check(
        "steps:\n    - run: |\n        make\n      env:\n        A: 1\n",
        "steps:\n  - run: |\n      make\n    env:\n      A: 1\n",
    );
    check("- |\n   a\n    b\n- c\n", "- |\n  a\n   b\n- c\n");
}

#[test]
fn empty_lines_that_are_text_are_kept() {
    check(
        "a: |+\n  x\n\n\n\n\nb: 1\n\n\n\n\nc: 2\n\n\n",
        "a: |+\n  x\n\n\n\n\nb: 1\n\n\nc: 2\n",
    );
    check("a: |+\n  x\n\n\n\n\n", "a: |+\n  x\n\n\n\n\n");
    check("a: |\n  x", "a: |\n  x");
    check("a: b\n    c\n\n\n\n\n    d\n", "a: b\n  c\n\n\n\n\n  d\n");
    // Spaces beyond the indentation are text.
    check(
        "a:\n    b: |\n        x\n          \n    c: 1\n",
        "a:\n  b: |\n    x\n      \n  c: 1\n",
    );
}

#[test]
fn quoted_and_plain_scalars_over_lines() {
    check(
        "a:\n    b: \"one\n      two\n\n      three\"\n    c: four\n         five # not\n",
        "a:\n  b: \"one\n    two\n\n    three\"\n  c: four\n    five # not\n",
    );
    check("a: x\n  - y  z\n  & w\n", "a: x\n  - y  z\n  & w\n");
}

#[test]
fn flow_collections() {
    check(
        "a: [1,2 , 3]\nb: {x: 1,\"y\":2, z: }\nc: { k : v }\nd: [\n      1,\n      {\n    e: 2 },\n   ]\nimage: {{ .Values.image }}\n",
        "a: [1, 2, 3]\nb: {x: 1, \"y\": 2, z: }\nc: { k: v }\nd: [\n  1,\n  {\n    e: 2 },\n]\nimage: {{ .Values.image }}\n",
    );
    check(
        "- a:\n    [\n    1\n    ]\n",
        "- a:\n    [\n      1\n    ]\n",
    );
}

#[test]
fn comments_go_with_what_they_were_level_with() {
    check(
        "# top\n\na:\n    # of b\n    b: 1   # aligned\n    # c: 2\n# of d\nd:\n    - 1\n    # - 2\n\n    # - 3\n",
        "# top\n\na:\n  # of b\n  b: 1   # aligned\n  # c: 2\n# of d\nd:\n  - 1\n  # - 2\n\n  # - 3\n",
    );
    check(
        "a:\n    b: |\n        x\n    # not text\n",
        "a:\n  b: |\n    x\n  # not text\n",
    );
}

#[test]
fn anchors_aliases_tags_and_documents() {
    check(
        "%YAML 1.2\n---\nx:   &a\n    k: 1\ny:\n    <<:   *a\n    *a : 2\nz: !!seq\n- 1\n? q\n: r\n...\n---   # two\ns\n",
        "%YAML 1.2\n---\nx: &a\n  k: 1\ny:\n  <<: *a\n  *a : 2\nz: !!seq\n- 1\n? q\n: r\n...\n---   # two\ns\n",
    );
}

#[test]
fn line_endings_and_marks_are_kept() {
    assert_eq!(
        format(
            "\u{feff}a:\r\n    b: |\r\n        x\r\n        y\r\n    c: 'q\r\n         r'\r\n",
            2
        )
        .as_deref(),
        Ok("\u{feff}a:\r\n  b: |\r\n    x\r\n    y\r\n  c: 'q\r\n    r'\r\n")
    );
    assert_eq!(format("\n\n", 2).as_deref(), Ok("\n\n"));
    check("\n\n# only\n", "# only\n");
}

#[test]
fn what_cannot_be_read_is_left_alone() {
    assert_eq!(format("a: [1\n", 2), Err(Declined::SyntaxErrors));
    assert_eq!(format("a: 1\n   b: 2\n", 2), Err(Declined::SyntaxErrors));
    // A line of a block scalar indented less than its first is no YAML.
    assert_eq!(format("a: |\n    x\n  y\n", 2), Err(Declined::SyntaxErrors));
}
