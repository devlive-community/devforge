use devforge_java_syntax::kinds;
use devforge_parser_kit::{Language, Reparsed, reparse};
use devforge_syntax::TextSize;
use devforge_text::{TextEdit, TextRange};

use super::{Java, parse};

#[test]
fn comments_above_a_declaration_belong_to_it() {
    let tree = parse("// lone\n\n// one\n// two\nimport a;").syntax();
    let import = tree.first_child().expect("import");
    assert_eq!(import.kind(), kinds::IMPORT_DECL);
    assert_eq!(import.text(), "// one\n// two\nimport a;");
}

#[test]
fn names_relex_unless_they_act_as_keywords() {
    let edit = |text: &str, from: u32, to: u32, insert: &str| {
        let old = parse(text);
        let edit = TextEdit::replace(
            TextRange::new(TextSize::new(from), TextSize::new(to)),
            insert,
        );
        let (new, how) = reparse(&Java, &old, &edit);
        let mut expected = text.to_string();
        expected.replace_range(from as usize..to as usize, insert);
        assert_eq!(new.green, parse(&expected).green);
        how
    };
    assert_eq!(edit("import abc;", 8, 9, "x"), Reparsed::Token);
    assert_eq!(edit("import mod;", 10, 10, "ule"), Reparsed::Full);
    assert_eq!(edit("// a\nimport a;", 4, 5, "\n\n"), Reparsed::Full);
    assert!(Java.relex_token(kinds::STRING_LITERAL, "\"a\"", "\"ab\""));
}

/// A small, repeatable source of numbers.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

#[test]
fn any_soup_of_java_parses_without_losing_a_byte() {
    let pieces = [
        "class ",
        "interface ",
        "enum ",
        "record ",
        "@interface ",
        "@A ",
        "public ",
        "static ",
        "sealed ",
        "non-sealed ",
        "permits ",
        "extends ",
        "implements ",
        "int ",
        "void ",
        "x ",
        "Y",
        "<",
        ">",
        "?",
        "&",
        ",",
        ";",
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        ".",
        "...",
        "=",
        "1",
        "\"s\"",
        "module ",
        "requires ",
        "import ",
        "package ",
        "throws ",
        "this",
        "default ",
        "// c\n",
        "\n\n",
        " ",
        "->",
        "::",
        ":",
        "+",
        "!",
        "++",
        "instanceof ",
        "case ",
        "switch ",
        "new ",
        "when ",
        "_ ",
        "yield ",
        "return ",
        "if ",
        "for ",
        "try ",
        "catch ",
        "var ",
        "final ",
        "super",
        "&&",
    ];
    let mut rng = Lcg(3);
    for _ in 0..4000 {
        let text: String = (0..rng.below(60))
            .map(|_| pieces[rng.below(pieces.len())])
            .collect();
        assert_eq!(parse(&text).syntax().text(), text);
    }
}

/// Sources to edit: every reparseable node, with comments, blank lines and strings about.
const SOURCES: [&str; 3] = [
    "package a.b;\n\nimport java.util.List;\n\n/** Docs. */\npublic class A<T> extends B {\n    \
     private int x = 1;\n\n    // Comment.\n    public A(int x) {\n        this.x = x;\n    }\n\n    \
     int m(List<T> list) {\n        for (T t : list) {\n            if (t == null) {\n                \
     continue;\n            }\n        }\n        return switch (x) {\n            case 1 -> 2;\n            \
     default -> {\n                yield 3;\n            }\n        };\n    }\n\n    static {\n        \
     Runnable r = () -> { System.out.println(\"hi\"); };\n    }\n}\n",
    "enum E implements I {\n    X(1) {\n        void m() { }\n    },\n    Y;\n\n    \
     private final int v;\n\n    E() { this(0); }\n\n    E(int v) { this.v = v; }\n}\n\n\
     record R(int a, String b) {\n    R {\n        if (a < 0) throw new IllegalArgumentException();\n    \
     }\n}\n",
    "class C {\n    void m(Object o) {\n        switch (o) {\n            case String s when s.isEmpty():\n                \
     break;\n            default:\n                try (var in = open()) {\n                    \
     in.read();\n                } catch (IOException | RuntimeException e) {\n                    \
     /* ignore */\n                } finally {\n                    close();\n                }\n        \
     }\n        new Object() {\n            int hash() { return 1; }\n        };\n    }\n}\n",
];

#[test]
fn reparsing_after_any_edit_matches_a_full_parse() {
    let inserts = [
        "",
        "x",
        "y1",
        " ",
        "\n",
        "\n\n",
        "{",
        "}",
        "(",
        ")",
        ";",
        "if (a) ",
        "int y = 2;",
        "\"",
        "/*",
        "*/",
        "// c\n",
        "case 1 -> 2;",
        "a.b()",
        "record",
        "var",
        "<",
        ">",
        "->",
        ",",
    ];
    let mut rng = Lcg(11);
    let mut counts = [0usize; 3];
    for _ in 0..1500 {
        let mut text = SOURCES[rng.below(SOURCES.len())].to_string();
        let mut old = parse(&text);
        // A few edits in a row, each on the result of the last.
        for _ in 0..4 {
            let from = rng.below(text.len() + 1);
            let to = (from + rng.below(4)).min(text.len());
            let insert = inserts[rng.below(inserts.len())];
            let edit = TextEdit::replace(
                TextRange::new(TextSize::new(from as u32), TextSize::new(to as u32)),
                insert,
            );
            let (new, how) = reparse(&Java, &old, &edit);
            text.replace_range(from..to, insert);
            let expected = parse(&text);
            assert_eq!(
                new.green, expected.green,
                "tree after {edit:?} on {text:?} ({how:?})"
            );
            assert_eq!(
                new.errors, expected.errors,
                "errors after {edit:?} on {text:?} ({how:?})"
            );
            counts[match how {
                Reparsed::Token => 0,
                Reparsed::Node(_) => 1,
                Reparsed::Full => 2,
            }] += 1;
            old = new;
        }
    }
    // Every way is taken, and many edits stay inside a node, though brackets, quotes and
    // comment openers among the inserts leave the text unpaired often.
    assert!(counts.iter().all(|&count| count > 150), "{counts:?}");
    assert!(counts[1] * 3 > counts.iter().sum::<usize>(), "{counts:?}");
}

#[test]
fn deep_and_long_inputs_neither_overflow_nor_lose_a_byte() {
    let n = 5000;
    let cases = [
        format!("int x = {}1{};", "(".repeat(n), ")".repeat(n)),
        format!("int x = {}1;", "(".repeat(n)),
        format!("void m() {{ {} }}", "a<".repeat(n)),
        format!("int x = {}1;", "-".repeat(n)),
        format!("void m() {}{}", "{".repeat(n), "}".repeat(n)),
        format!("void m() {}", "{ if (a) ".repeat(n)),
        format!("A{}B{} x;", "<A".repeat(n), ">".repeat(n)),
        format!("{}{}", "class A { ".repeat(n), "}".repeat(n)),
        format!("int x = {}{};", "{".repeat(n), "}".repeat(n)),
        format!("F f = {}1;", "x -> ".repeat(n)),
        format!("int x = {}1;", "a ? b : ".repeat(n)),
        format!("void m() {{ a{}; }}", ".b()".repeat(n)),
        format!("{}int x;", "@A(".repeat(n)),
        format!("int x = {}1;", "(int) ".repeat(n)),
        format!("void m() {{ x = {}1; }}", "a < ".repeat(n)),
        format!("Object o = {}1;", "o instanceof A(".repeat(n)),
    ];
    for text in &cases {
        let parse = parse(text);
        assert_eq!(parse.syntax().text(), *text);
    }
    // Nesting past the limit is reported; an `else if` chain is no nesting at all.
    let deep = format!("int x = {}1{};", "(".repeat(n), ")".repeat(n));
    assert!(
        parse(&deep)
            .errors
            .iter()
            .any(|error| error.code == "java.parse.too-deep")
    );
    let chain = format!(
        "void m() {{ if (a) {{ }}{} }}",
        " else if (b) { }".repeat(n)
    );
    assert!(parse(&chain).errors.is_empty());
}
