use super::{Span, analyze};

const POM: &str = "<?xml version=\"1.0\"?>\n<project>\n  <!-- the\n       coordinates -->\n  <groupId>org.example</groupId>\n  <dependencies>\n    <dependency id=\"junit\">\n      <scope>test</scope>\n    </dependency>\n  </dependencies>\n</project>\n";

fn at(text: &str, needle: &str) -> usize {
    text.find(needle).expect("in the text")
}

#[test]
fn multi_line_elements_and_comments_fold() {
    let structure = analyze(POM);
    let span = |from: &str, to: &str| Span {
        start: at(POM, from),
        end: at(POM, to),
    };
    assert!(structure.folds.contains(&span("<project>", "</project>")));
    assert!(
        structure
            .folds
            .contains(&span("<dependencies>", "</dependencies>"))
    );
    assert!(structure.folds.contains(&Span {
        start: at(POM, "<!--"),
        end: at(POM, "-->") + 3
    }));
    assert!(
        !structure
            .folds
            .iter()
            .any(|f| f.start == at(POM, "<groupId>"))
    );
}

#[test]
fn the_outline_shows_elements_with_their_text_or_naming_attribute() {
    let structure = analyze(POM);
    let project = &structure.outline[0];
    assert_eq!(project.name, "project");
    assert_eq!(project.detail, None);
    let names: Vec<_> = project.children.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["groupId", "dependencies"]);
    assert_eq!(project.children[0].detail.as_deref(), Some("org.example"));
    let dependency = &project.children[1].children[0];
    assert_eq!(dependency.detail.as_deref(), Some("id=\"junit\""));
    assert_eq!(dependency.children[0].detail.as_deref(), Some("test"));
}

#[test]
fn tag_names_pair_up_and_selection_ranges_nest() {
    let structure = analyze(POM);
    let pair = structure
        .pairs
        .iter()
        .find(|p| p.open.start == at(POM, "scope>"))
        .expect("scope pairs");
    assert_eq!(pair.close.start, at(POM, "scope>\n"));
    let has = |start: usize, end: usize| structure.ranges.contains(&Span { start, end });
    let value = at(POM, "\"junit\"");
    assert!(has(value + 1, value + 6));
    assert!(has(value, value + 7));
    assert!(has(at(POM, "id=\"junit"), value + 7));
    let text = at(POM, "test<");
    assert!(has(text, text + 4));
    assert!(has(at(POM, "<scope>"), at(POM, "</scope>") + 8));
    assert!(
        structure.diagnostics.is_empty(),
        "{:?}",
        structure.diagnostics
    );
}

#[test]
fn tokens_are_colored_by_what_they_are() {
    let text = "<?xml version=\"1.0\"?><a k=\"v\">&amp;<!--c--></a>";
    let structure = analyze(text);
    let style = |name: &str| {
        structure
            .highlights
            .iter()
            .find(|h| h.style == name)
            .map(|h| h.spans.clone())
            .unwrap_or_default()
    };
    assert_eq!(style("annotation"), [0, 21]);
    assert_eq!(style("property"), [24, 25]);
    assert_eq!(style("string"), [26, 29]);
    assert_eq!(style("constant"), [30, 35]);
    assert_eq!(style("comment"), [35, 43]);
    // The tags: `<`, `a`, `>`, `</`, `a`, `>`.
    assert_eq!(
        style("keyword"),
        [21, 22, 22, 23, 29, 30, 43, 45, 45, 46, 46, 47]
    );
}

#[test]
fn problems_carry_their_message_key_and_name() {
    let structure = analyze("<a>\n  <b>\n</a>");
    assert_eq!(structure.diagnostics.len(), 1);
    let problem = &structure.diagnostics[0];
    assert_eq!(problem.key, "xml.unclosed");
    assert_eq!(problem.severity, "error");
    assert_eq!(problem.params["name"], "b");
    assert_eq!((problem.start, problem.end), (7, 8));
}

#[test]
fn the_tree_shows_what_does_not_belong() {
    let keys = |text: &str| -> Vec<(&'static str, Option<String>, (usize, usize))> {
        analyze(text)
            .diagnostics
            .into_iter()
            .map(|d| {
                let name = d
                    .params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                (d.key, name, (d.start, d.end))
            })
            .collect()
    };
    assert_eq!(
        keys("x<a k=\"1\" k=\"2\"/><b/>"),
        [
            ("xml.text-outside-root", None, (0, 1)),
            ("xml.duplicate-attribute", Some("k".to_string()), (10, 11)),
            ("xml.multiple-roots", None, (18, 19)),
        ]
    );
    assert_eq!(
        keys("<a></b></a>"),
        [("xml.unexpected-close", Some("b".to_string()), (3, 7))]
    );
    assert_eq!(
        keys("<a x></a>"),
        [("xml.attribute-value-missing", Some("x".to_string()), (3, 4))]
    );
    assert_eq!(
        keys("<a\n<b/></a>"),
        [("xml.tag-unterminated", Some("a".to_string()), (1, 2))]
    );
    assert_eq!(
        keys("<a><!-- open"),
        [
            ("xml.comment-unterminated", None, (3, 7)),
            ("xml.unclosed", Some("a".to_string()), (1, 2)),
        ]
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
    );
}
