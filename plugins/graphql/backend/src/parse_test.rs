use super::*;

fn mistakes(text: &str) -> Vec<(&'static str, String)> {
    parse(text)
        .mistakes
        .into_iter()
        .map(|m| (m.key, m.name))
        .collect()
}

const ALL: &str = r#"
"""
A person.
  Indented.
"""
type User implements Node & Entity @key(fields: "id") {
  id: ID!
  "Their posts"
  posts(first: Int = 10, order: [Order!] = [{by: DATE}]): [Post!]! @deprecated(reason: "x")
}
extend type User { age: Int }
interface Node { id: ID! }
input Order { by: By = DATE }
enum By { DATE NAME @deprecated }
union Hit = | User | Post
scalar Date @specifiedBy(url: "https://example.org")
directive @key(fields: String!) repeatable on OBJECT | INTERFACE
schema { query: Root mutation: Change }
query Get($id: ID!, $n: Int = 3) @live {
  me: user(id: $id) { ...Parts @include(if: true) ... on User { age } ... { id } }
}
fragment Parts on User { id }
{ user }
"#;

#[test]
fn a_whole_document_is_read_without_mistakes() {
    let file = parse(ALL);
    assert_eq!(file.mistakes, []);
    assert_eq!(file.definitions.len(), 12);
    let Definition::Type(user) = &file.definitions[0] else {
        panic!("a type");
    };
    assert_eq!(user.about, "A person.\n  Indented.");
    assert_eq!(user.others.len(), 2);
    let posts = &user.fields[1];
    assert_eq!(posts.about, "Their posts");
    assert_eq!(posts.ty.span.of(ALL), "[Post!]!");
    assert_eq!(posts.ty.name.of(ALL), "Post");
    assert!(posts.ty.required);
    assert_eq!(posts.args.len(), 2);
}

#[test]
fn mistakes_are_said_once_and_the_rest_is_read() {
    assert_eq!(
        mistakes("type A { a: }\ntype B { b: Int }"),
        [("graphql.no-name", "name".into())]
    );
    assert_eq!(
        mistakes("query { a(id: ) }"),
        [("graphql.missing", "value".into())]
    );
    assert_eq!(
        mistakes("nonsense"),
        [("graphql.unexpected", "nonsense".into())]
    );
    assert_eq!(mistakes("query A"), [("graphql.missing", "{".into())]);
    let open = parse("query { user { id\ntype B { b: Int }\n");
    assert_eq!(open.definitions.len(), 2);
    assert!(open.mistakes.iter().all(|m| m.key == "graphql.open"));
}

#[test]
fn cut_off_and_strange_text_does_no_harm() {
    for end in (0..ALL.len()).filter(|end| ALL.is_char_boundary(*end)) {
        parse(&ALL[..end]);
        parse(&ALL[end..]);
    }
    parse("\"\\");
    parse("\"\"\"\\\"\"\"");
    parse("\"\\é");
    parse("{ é(ü: \"ß\") } ... @ $ ! [[[");
    parse(&"{a".repeat(5000));
    parse(&format!("{{ a(b: {}", "[".repeat(5000)));
}
