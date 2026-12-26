use super::*;

const SCHEMA: &str = "\"A person.\"
type User implements Node {
  id: ID!
  name: String
  friends(first: Int, filter: Filter): [User!]
}
type Post implements Node { id: ID! title: String }
interface Node { id: ID! }
union Hit = User | Post
enum Role { ADMIN GUEST }
input Filter { name: String role: Role }
type Query { user(id: ID!, role: Role): User node: Node search: Hit }
";
const PARTS: &str = "fragment Parts on User { name }\nfragment OfPost on Post { title }\n";

/// The world with `text` first, and where its `|` was.
fn world(text: &str) -> (World, usize) {
    let offset = text.find('|').expect("a cursor");
    let text = text.replacen('|', "", 1);
    let source = |path: &str, text: &str| Arc::new(Source::new(Path::new(path), text));
    let sources = vec![
        source("/p/q.graphql", &text),
        source("/p/schema.graphql", SCHEMA),
        source("/p/parts.graphql", PARTS),
    ];
    (World::new(sources), offset)
}

fn labels(text: &str) -> Vec<String> {
    let (world, offset) = world(text);
    let items = complete(&world, offset);
    items
        .iter()
        .map(|i| i["label"].as_str().expect("label").to_string())
        .collect()
}

#[test]
fn what_fits_is_offered() {
    let cases: &[(&str, &[&str])] = &[
        (
            "{ user(id: 1) { | } }",
            &["id", "name", "friends", "__typename"],
        ),
        (
            "{ user(id: 1) { id na|",
            &["id", "name", "friends", "__typename"],
        ),
        ("{ u|", &["user", "node", "search", "__typename"]),
        ("{ user(|) { id } }", &["id", "role"]),
        ("{ user(id: 1, |) { id } }", &["role"]),
        ("{ user(id: 1, ro|) { id } }", &["role"]),
        ("{ user(id: 1, role: |) { id } }", &["ADMIN", "GUEST"]),
        ("{ user(id: 1, role: AD|) { id } }", &["ADMIN", "GUEST"]),
        (
            "query A($a: Int, $r: Role) { user(role: |) { id } }",
            &["ADMIN", "GUEST", "$r", "$a"],
        ),
        (
            "query A($a: Int, $r: Role) { user(role: $|) { id } }",
            &["$r", "$a"],
        ),
        (
            "{ user(id: 1) { friends(filter: { | }) { id } } }",
            &["name", "role"],
        ),
        (
            "{ user(id: 1) { friends(filter: { role: | }) { id } } }",
            &["ADMIN", "GUEST"],
        ),
        ("{ user(id: 1) { ...| } }", &["Parts", "on"]),
        ("{ search { ... on | } }", &["Hit", "Node", "Post", "User"]),
        ("fragment X on |", &["Hit", "Node", "Post", "Query", "User"]),
        (
            "fragment X on User { | }",
            &["id", "name", "friends", "__typename"],
        ),
        (
            "{ node @| { id } }",
            &["deprecated", "include", "oneOf", "skip", "specifiedBy"],
        ),
        ("type A implements |", &["Node"]),
        ("{ node { id } } # |", &[]),
        ("{ user(id: \"|\") { id } }", &[]),
        ("enum E { | }", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(&labels(text), expected, "{text}");
    }
}

#[test]
fn types_are_offered_where_they_can_be() {
    let given = labels("query A($a: |) { node { id } }");
    assert!(given.contains(&"Filter".into()) && !given.contains(&"User".into()));
    let given = labels("type T { a(b: |): Int }");
    assert!(given.contains(&"Filter".into()) && !given.contains(&"User".into()));
    let answered = labels("type T { a(b: Int): [|] }");
    assert!(answered.contains(&"User".into()) && !answered.contains(&"Filter".into()));
    assert!(labels("|").contains(&"query".into()));
    assert!(labels("{ node { id } }\n\nq|").contains(&"query".into()));
    assert!(labels("type T {\n  a|\n}").is_empty());
}

#[test]
fn names_lead_to_what_they_stand_for() {
    let cases = [
        ("{ us|er(id: 1) { id } }", "/p/schema.graphql", "user"),
        ("{ user(id: 1) { na|me } }", "/p/schema.graphql", "name"),
        ("{ user(i|d: 1) { name } }", "/p/schema.graphql", "id"),
        (
            "{ user(role: AD|MIN) { name } }",
            "/p/schema.graphql",
            "ADMIN",
        ),
        ("{ user(id: 1) { ...Pa|rts } }", "/p/parts.graphql", "Parts"),
        (
            "query A($id: ID!) { user(id: $i|d) { name } }",
            "/p/q.graphql",
            "id",
        ),
    ];
    for (text, path, name) in cases {
        let (world, offset) = world(text);
        let at = definition(&world, offset).expect(text);
        assert_eq!(
            (at.source.path.as_path(), at.text()),
            (Path::new(path), name),
            "{text}"
        );
    }
    let (world, offset) = world("query A($id: I|D!) { user(id: $id) { name } }");
    assert!(definition(&world, offset).is_none());
    assert!(
        hover(&world, offset)
            .expect("known")
            .0
            .contains("scalar ID")
    );
}

#[test]
fn hover_shows_the_declaration_and_what_is_said_of_it() {
    let (known, offset) = world("fragment X on Us|er { id }");
    let (markdown, _) = hover(&known, offset).expect("known");
    assert!(markdown.starts_with("```graphql\ntype User implements Node {\n  id: ID!"));
    assert!(markdown.ends_with("A person."));
    let (known, offset) = world("query A($i|d: ID!) { user(id: $id) { id } }");
    assert_eq!(
        hover(&known, offset).expect("known").0,
        "```graphql\n$id: ID!\n```"
    );
}

fn renamed(text: &str, name: &str) -> (Json, Vec<(String, usize)>) {
    let (world, offset) = world(text);
    let made = rename(&world, offset, name);
    let changes = made["changes"].as_array().cloned().unwrap_or_default();
    let count = |change: &Json| {
        let path = change["path"].as_str().unwrap_or_default().to_string();
        (path, change["edits"].as_array().map_or(0, Vec::len))
    };
    (made.clone(), changes.iter().map(count).collect())
}

#[test]
fn a_field_is_renamed_with_its_interface_and_in_queries() {
    let (made, changes) = renamed("{ user(id: 1) { i|d } node { id } }", "key");
    assert_eq!(
        changes,
        [("/p/q.graphql".into(), 2), ("/p/schema.graphql".into(), 3)]
    );
    assert_eq!(made["conflicts"][0]["key"], "rename.schema");
    let (made, _) = renamed("{ user(id: 1) { i|d } }", "title");
    assert_eq!(made["conflicts"][0]["key"], "rename.exists");
    let (made, _) = renamed("{ user(id: 1) { i|d } }", "a b");
    assert_eq!(made["problem"], "rename.invalid-name");
}

#[test]
fn fragments_and_variables_are_renamed_where_they_are() {
    let (_, changes) = renamed("{ user(id: 1) { ...Pa|rts } }", "Bits");
    assert_eq!(
        changes,
        [("/p/q.graphql".into(), 1), ("/p/parts.graphql".into(), 1)]
    );
    let (made, changes) = renamed("query A($i|d: ID!) { user(id: $id) { id } }", "key");
    assert_eq!(changes, [("/p/q.graphql".into(), 2)]);
    assert_eq!(made["conflicts"], json!([]));
    let lent =
        "query A($f|: Filter) { node { ...F } }\nfragment F on User { friends(filter: $f) { id } }";
    let (made, _) = renamed(lent, "g");
    assert_eq!(made["conflicts"][0]["key"], "rename.variable-shared");
}

#[test]
fn what_is_not_declared_in_the_project_keeps_its_name() {
    let (world, offset) = world("query A($id: I|D!) { user(id: $id) { name } }");
    assert_eq!(
        prepare_rename(&world, offset)["problem"],
        "rename.not-in-project"
    );
}
