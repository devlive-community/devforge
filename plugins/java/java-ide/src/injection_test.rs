use super::*;

fn injector(pattern: &str) -> Injector {
    Injector {
        language: "jpql".into(),
        place: "annotation".into(),
        pattern: Some(pattern.into()),
    }
}

fn texts(text: &str, injectors: &[Injector]) -> Vec<String> {
    let root = devforge_java_parser::parse(text).syntax();
    injections(&root, injectors)
        .into_iter()
        .map(|i| {
            i.pieces
                .iter()
                .map(|p| &text[p.start as usize..p.end as usize])
                .collect()
        })
        .collect()
}

const QUERY: &str = "org.springframework.data.jpa.repository.Query";

#[test]
fn annotation_strings_are_injected_where_named() {
    let text = r#"package app;
import org.springframework.data.jpa.repository.Query;
import jakarta.persistence.*;
@NamedQuery(name = "User.all", query = "select u from User u")
interface Users {
    @Query("select u from User u where u.name = :name")
    User byName(String name);
    @Query(value = "select u " + "from User u", nativeQuery = false)
    List<User> all();
    @Other("select 1")
    void other();
}
"#;
    assert_eq!(
        texts(text, &[injector(QUERY)]),
        [
            "select u from User u where u.name = :name",
            "select u from User u"
        ]
    );
    assert_eq!(
        texts(text, &[injector("jakarta.persistence.NamedQuery#query")]),
        ["select u from User u"]
    );
    assert!(texts(text, &[injector("javax.persistence.NamedQuery#query")]).is_empty());
}

#[test]
fn text_blocks_and_qualified_names() {
    let text = "class A {\n    @org.springframework.data.jpa.repository.Query(\"\"\"\n        select a\n        from A a\"\"\")\n    void f();\n}\n";
    assert_eq!(
        texts(text, &[injector(QUERY)]),
        ["        select a\n        from A a"]
    );
    // Not imported: another annotation of the same simple name.
    let other = "import x.Query;\nclass A { @Query(\"q\") void f(); }\n";
    assert!(texts(other, &[injector(QUERY)]).is_empty());
}

#[test]
fn flags_leave_annotations_out() {
    let text = "import a.Query;\nclass A {\n  @Query(value = \"select * from t\", nativeQuery = true) void f();\n  @Query(value = \"select a from A a\", nativeQuery = false) void g();\n}\n";
    assert_eq!(
        texts(text, &[injector("a.Query#value!nativeQuery")]),
        ["select a from A a"]
    );
}

#[test]
fn a_flag_can_be_asked_for_and_arrays_are_spaced() {
    let text = "import a.Query;\nclass A {\n  @Query(value = \"select * from t\", nativeQuery = true) void f();\n  @Query(\"select a from A a\") void g();\n  @Query({\"select *\", \"from u\"}) void h();\n}\n";
    assert_eq!(
        texts(text, &[injector("a.Query#value?nativeQuery")]),
        ["select * from t"]
    );
    let root = devforge_java_parser::parse(text).syntax();
    let found = injections(&root, &[injector("a.Query!nativeQuery")]);
    let separators: Vec<&str> = found.iter().map(|i| i.separator).collect();
    assert_eq!(separators, ["", " "]);
}

#[test]
fn strings_that_read_like_the_pattern_are_injected() {
    let text = r#"class A {
    static final String ALL = "SELECT id, name\n" + "FROM users " + (WHERE + "ORDER BY id");
    String text = """
        select *
          from orders""";
    void f() {
        jdbc.query("select * from " + table("select 1 from x") + " where id = ?", x);
        em.createQuery("select u from User u");
        label("Select a file from the list");
        label("selected from here");
    }
    @Named("select n from N n")
    void g() {}
}
"#;
    let strings = Injector {
        language: "sql".into(),
        place: "string".into(),
        pattern: Some("select * from *!createQuery,createNamedQuery".into()),
    };
    assert_eq!(
        texts(text, &[strings]),
        [
            "SELECT id, name\\nFROM users ORDER BY id",
            "        select *\n          from orders",
            "select * from  where id = ?",
        ]
    );
}
