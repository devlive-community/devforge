use super::*;
use crate::parse_stub;

const TEXT: &str = "package a.b;\n\
    @Service public class Main extends Base implements java.util.function.Supplier<String>, Map.Entry<K, V> {\n\
      @Inject private int count;\n\
      public Main() {}\n\
      @Override public String get() { return null; }\n\
      void run(@NonNull String s) {}\n\
      record Point(@Positive int x) {}\n\
      enum Kind { ROUND }\n\
    }\n";

fn at(name: &str, nth: usize) -> u32 {
    TEXT.match_indices(name)
        .nth(nth)
        .map(|(i, _)| i as u32)
        .expect("in the text")
}

#[test]
fn a_stub_gives_the_keys_of_every_index() {
    let keys = stub_keys(&parse_stub(TEXT, "Main"));
    let index = |id: &str| -> Vec<(String, Vec<u32>)> {
        keys[id]
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let pair = |key: &str, at: Vec<u32>| (key.to_string(), at);
    let main = at("Main", 0);
    assert_eq!(
        index(CLASSES),
        [
            pair("Kind", vec![at("Kind", 0)]),
            pair("Main", vec![main]),
            pair("Point", vec![at("Point", 0)])
        ]
    );
    assert_eq!(
        index(QUALIFIED),
        [
            pair("a.b.Main", vec![main]),
            pair("a.b.Main.Kind", vec![at("Kind", 0)]),
            pair("a.b.Main.Point", vec![at("Point", 0)])
        ]
    );
    let members: Vec<String> = keys[MEMBERS].keys().cloned().collect();
    assert_eq!(
        members,
        ["ROUND", "count", "get", "run", "x"],
        "constructors are not members"
    );
    assert_eq!(
        index(ANNOTATIONS),
        [
            pair("Inject", vec![at("count", 0)]),
            pair("NonNull", vec![at("run", 0)]),
            pair("Override", vec![at("get", 0)]),
            pair("Positive", vec![at("x", 1)]),
            pair("Service", vec![main])
        ]
    );
    assert_eq!(
        index(SUPERTYPES),
        [
            pair("Base", vec![main]),
            pair("Entry", vec![main]),
            pair("Supplier", vec![main])
        ]
    );
}

#[test]
fn binary_names_and_missing_offsets_give_bare_keys() {
    let mut ty = TypeStub::new(TypeKind::Class, "Entry");
    ty.extends = vec![TypeRef::Class(ClassRef::named(
        "java.util.AbstractMap$SimpleEntry",
    ))];
    let mut outer = TypeStub::new(TypeKind::Interface, "Map");
    outer.types.push(ty);
    let stub = FileStub {
        binary: true,
        package: Some("java.util".into()),
        types: vec![outer],
        ..FileStub::default()
    };
    let keys = stub_keys(&stub);
    assert_eq!(keys[QUALIFIED]["java.util.Map.Entry"], Vec::<u32>::new());
    assert!(keys[SUPERTYPES].contains_key("SimpleEntry"));
    let empty = stub_keys(&FileStub::default());
    assert_eq!(
        empty.len(),
        INDEXES.len(),
        "every index answers, if only with nothing"
    );
    assert!(empty.values().all(BTreeMap::is_empty));
}
