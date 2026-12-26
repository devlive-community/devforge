use std::path::Path;

use super::*;
use crate::service::World;

const SCHEMA: &str =
    "type Query { user(id: ID!, role: Role): User node: Node search: Hit old: Int @deprecated }
type User implements Node { id: ID! name: String friends(filter: Filter): [User!] }
type Post implements Node { id: ID! title: String }
interface Node { id: ID! }
union Hit = User | Post
enum Role { ADMIN GUEST }
input Filter { name: String! roles: [Role!] }
";

fn problems(text: &str) -> Vec<String> {
    let source = |path: &str, text: &str| Arc::new(Source::new(Path::new(path), text));
    let world = World::new(vec![
        source("/p/q.graphql", text),
        source("/p/s.graphql", SCHEMA),
    ]);
    let found = world.walk(world.current()).problems;
    let one = |p: &Problem| {
        let key = p.key.trim_start_matches("graphql.");
        format!("{key} {}", &text[p.start..p.end])
    };
    found.iter().map(one).collect()
}

#[test]
fn a_right_query_has_no_problems() {
    let text = "query Get($id: ID!, $f: Filter, $r: Role) {
  user(id: $id, role: $r) { ...Parts friends(filter: { name: \"a\", roles: [ADMIN] }) { id } __typename }
  search { ... on Post { title } }
}
fragment Parts on User { name friends(filter: $f) { id } }
mutationless: { }";
    // The last line is no GraphQL.
    let found = problems(text);
    assert!(
        found.iter().all(|p| p.starts_with("unexpected")),
        "{found:?}"
    );
}

#[test]
fn what_the_schema_does_not_have_is_a_problem() {
    let cases = [
        ("{ user(id: 1) { nam } }", "unknown-field nam"),
        ("{ user { id } }", "missing-argument user"),
        ("{ user(id: 1, x: 2) { id } }", "unknown-argument x"),
        ("{ user(id: 1, role: BOSS) { id } }", "unknown-value BOSS"),
        ("{ user(id: 1) }", "no-selection user"),
        ("{ user(id: 1) { name { x } } }", "no-parts name"),
        ("{ user(id: $id) { id } }", "unknown-variable id"),
        ("query A($id: ID) { node { id } }", "unused-variable id"),
        ("{ node { ...Gone } }", "unknown-fragment Gone"),
        ("{ node @nope { id } }", "unknown-directive nope"),
        ("fragment F on Nobody { id }", "unknown-type Nobody"),
        ("mutation { a }", "no-root mutation"),
        ("{ old }", "deprecated old"),
        ("type X implements Node { a: Int }", "missing-field Node"),
        ("type X { a: Int a: Int }", "same-name a"),
        (
            "query A { old: node { id } }\nquery A { node { id } }",
            "same-name A",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(problems(text), [expected], "{text}");
    }
}

#[test]
fn without_a_schema_only_the_document_itself_is_checked() {
    let source = Arc::new(Source::new(
        Path::new("/p/q.graphql"),
        "{ a(b: C) @x { ...F } }",
    ));
    let world = World::new(vec![source]);
    let keys: Vec<&str> = world
        .walk(world.current())
        .problems
        .iter()
        .map(|p| p.key)
        .collect();
    assert_eq!(keys, ["graphql.unknown-fragment"]);
}
