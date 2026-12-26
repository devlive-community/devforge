use devforge_json_schema::Step;

use super::{What, at};
use crate::parse::parse;

/// The place at the `|` of `text`: its path, what it is and what stands there.
fn place(text: &str) -> String {
    let offset = text.find('|').expect("a mark");
    let text = text.replace('|', "");
    let Some(place) = at(&parse(&text), offset) else {
        return "none".to_string();
    };
    let steps = place.path.iter().map(|step| match step {
        Step::Key(name) => format!(".{name}"),
        Step::Item(index) => format!("[{index}]"),
    });
    let what = match place.what {
        What::Value => "value",
        What::Name {
            header: Some(_), ..
        } => "header",
        What::Name { followed: true, .. } => "name=",
        What::Name { .. } => "name",
    };
    format!(
        "{} {what} {:?}",
        steps.collect::<String>(),
        &text[place.span.start..place.span.end]
    )
}

#[test]
fn names_and_values_know_their_paths() {
    for (text, wanted) in [
        ("|", " name \"\""),
        ("na|", " name \"na\""),
        ("na|me = 1", " name= \"name\""),
        ("[a.b]\n\n|", ".a.b name \"\""),
        ("[a.b]\nc.d| = 1", ".a.b.c name= \"d\""),
        ("[a.b]\nc.|", ".a.b.c name \"\""),
        ("[a.|]", ".a header \"\""),
        ("[a|.b]", " header \"a\""),
        ("[[l]]\n[[l]]\nx = |", ".l[1].x value \"\""),
        ("[[l]]\n[l.s]\nx = tr|", ".l[0].s.x value \"tr\""),
        ("x = [1, | ]", ".x[1] value \"\""),
        ("x = [\"a|\"]", ".x[0] value \"\\\"a\\\"\""),
        ("x = { y = 1, z| }", ".x name \"z\""),
        ("x = { y = |1 }", ".x.y value \"1\""),
        ("# a|", "none"),
        ("x = 1 # a|", "none"),
    ] {
        assert_eq!(place(text), wanted, "{text}");
    }
}
