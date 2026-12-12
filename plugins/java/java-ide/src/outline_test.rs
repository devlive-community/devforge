use devforge_java_parser::parse;

use super::{OutlineNode, outline};

/// The outline of `text` as indented lines `kind name detail`.
fn lines(text: &str) -> Vec<String> {
    fn walk(nodes: &[OutlineNode], depth: usize, out: &mut Vec<String>) {
        for node in nodes {
            let detail = node
                .detail
                .as_deref()
                .map(|d| format!(" {d}"))
                .unwrap_or_default();
            out.push(format!(
                "{}{} {}{detail}",
                "  ".repeat(depth),
                node.kind,
                node.name
            ));
            walk(&node.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(&outline(&parse(text).syntax()), 0, &mut out);
    out
}

#[test]
fn types_and_members_nest_with_their_signatures() {
    let text = "package p;\nimport a.B;\n\
        /** Doc. */ @Deprecated public class A<T extends Comparable<T>> {\n\
          private int x, y[] = {1};\n\
          static { init(); }\n\
          A(String s, int... more) {}\n\
          <R> java.util.List<R> map(Function<? super T, R> f, int[][] grid) throws E { return null; }\n\
          interface I { void run(); }\n\
          enum E { ONE, TWO { void m() {} }; int code; }\n\
          record R(int a, String... rest) { R { } }\n\
          @interface Note { String value() default \"\"; }\n\
        }";
    assert_eq!(
        lines(text),
        [
            "class A <T extends Comparable<T>>",
            "  field x int",
            "  field y int[]",
            "  initializer static {…}",
            "  constructor A (String, int...)",
            "  method map (Function<? super T, R>, int[][]): java.util.List<R>",
            "  interface I",
            "    method run (): void",
            "  enum E",
            "    constant ONE",
            "    constant TWO",
            "      method m (): void",
            "    field code int",
            "  record R",
            "    field a int",
            "    field rest String...",
            "    constructor R",
            "  annotation Note",
            "    method value (): String",
        ]
    );
}

#[test]
fn a_node_runs_from_its_name_to_the_end_of_its_declaration() {
    let text = "@Deprecated class A { void m() { } }";
    let nodes = outline(&parse(text).syntax());
    assert_eq!(
        &text[nodes[0].start as usize..nodes[0].end as usize],
        "A { void m() { } }"
    );
    let m = &nodes[0].children[0];
    assert_eq!(&text[m.start as usize..m.end as usize], "m() { }");
}

#[test]
fn modules_and_broken_files_get_what_can_be_read() {
    assert_eq!(lines("open module a.b { requires c; }"), ["module a.b"]);
    assert_eq!(
        lines("class A { void m() { int x = ; } int y; }"),
        ["class A", "  method m (): void", "  field y int"]
    );
    assert!(lines("").is_empty());
}
