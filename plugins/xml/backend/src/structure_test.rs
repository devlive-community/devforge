use super::{Span, analyze};

const POM: &str = "<project>\n  <!-- the\n       coordinates -->\n  <groupId>org.example</groupId>\n  <dependencies>\n    <dependency id=\"junit\">\n      <scope>test</scope>\n    </dependency>\n  </dependencies>\n</project>\n";

fn at(text: &str, needle: &str) -> usize {
    text.find(needle).expect("in the text")
}

#[test]
fn multi_line_elements_fold_up_to_their_end_tag() {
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
    // The comment folds whole; one-line elements do not fold.
    let comment = at(POM, "<!--");
    assert!(structure.folds.contains(&Span {
        start: comment,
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
    // The value without and with quotes, the attribute, the text, the element.
    let value = at(POM, "\"junit\"");
    assert!(has(value + 1, value + 6));
    assert!(has(value, value + 7));
    assert!(has(at(POM, "id=\"junit"), value + 7));
    let text = at(POM, "test<");
    assert!(has(text, text + 4));
    assert!(has(at(POM, "<scope>"), at(POM, "</scope>") + 8));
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
fn an_empty_problem_range_takes_the_next_character() {
    let structure = analyze("<a></>");
    let problem = &structure.diagnostics[0];
    assert_eq!(problem.key, "xml.unexpected-close");
    assert!(problem.start < problem.end);
}
