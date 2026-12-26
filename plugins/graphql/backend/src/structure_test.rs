use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::schema::Source;
use crate::service::World;

#[test]
fn a_document_is_colored_folded_and_outlined() {
    let text = "# Users\nquery Get($id: ID!) {\n  me: user(id: $id) { ...Parts }\n}\nenum Role {\n  ADMIN\n}\n";
    let world = World::new(vec![Arc::new(Source::new(Path::new("/q.graphql"), text))]);
    let current = world.current();
    let made = analyze(text, &current.file, world.walk(current));
    let of = |style: &str| -> Vec<&str> {
        let found = made.highlights.iter().find(|h| h.style == style);
        let spans = found.map(|h| h.spans.as_slice()).unwrap_or_default();
        spans.chunks(2).map(|s| &text[s[0]..s[1]]).collect()
    };
    assert_eq!(of("keyword"), ["query", "enum"]);
    assert_eq!(of("comment"), ["# Users"]);
    assert_eq!(of("type"), ["ID", "Role"]);
    assert_eq!(of("property"), ["me", "user"]);
    assert_eq!(of("parameter"), ["id"]);
    assert_eq!(of("function"), ["Get", "Parts"]);
    assert_eq!(of("constant"), ["$", "id", "$", "id", "ADMIN"]);
    assert_eq!(made.folds.len(), 2);
    let names: Vec<_> = made
        .outline
        .iter()
        .map(|n| (n.name.as_str(), n.kind))
        .collect();
    assert_eq!(names, [("Get", "method"), ("Role", "enum")]);
}
