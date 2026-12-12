use devforge_java_syntax::kinds;

use crate::parse;

/// The tree of `text` with kinds by name; checks that it keeps every byte.
fn tree(text: &str) -> String {
    let parse = parse(text);
    let root = parse.syntax();
    assert_eq!(root.text(), text);
    root.debug_tree_with(|kind| {
        kinds::name(kind)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{kind:?}"))
    })
}

/// The problems in `text`: code, offset and the expected kind.
fn errors(text: &str) -> Vec<String> {
    parse(text)
        .errors
        .iter()
        .map(|error| {
            let expected = error
                .expected
                .and_then(kinds::name)
                .map(|name| format!(" {name}"))
                .unwrap_or_default();
            format!("{}@{}{expected}", error.code, error.offset.raw())
        })
        .collect()
}

#[test]
fn reads_package_and_imports() {
    assert_eq!(
        tree("package a.b;\nimport static c.D.*;\nimport module java.base;"),
        "\
SOURCE_FILE@0..58
  PACKAGE_DECL@0..12
    PACKAGE_KW@0..7 \"package\"
    WHITESPACE@7..8 \" \"
    QUALIFIED_NAME@8..11
      NAME@8..9
        IDENT@8..9 \"a\"
      DOT@9..10 \".\"
      NAME@10..11
        IDENT@10..11 \"b\"
    SEMICOLON@11..12 \";\"
  WHITESPACE@12..13 \"\\n\"
  IMPORT_DECL@13..33
    IMPORT_KW@13..19 \"import\"
    WHITESPACE@19..20 \" \"
    STATIC_KW@20..26 \"static\"
    WHITESPACE@26..27 \" \"
    QUALIFIED_NAME@27..30
      NAME@27..28
        IDENT@27..28 \"c\"
      DOT@28..29 \".\"
      NAME@29..30
        IDENT@29..30 \"D\"
    DOT@30..31 \".\"
    STAR@31..32 \"*\"
    SEMICOLON@32..33 \";\"
  WHITESPACE@33..34 \"\\n\"
  IMPORT_DECL@34..58
    IMPORT_KW@34..40 \"import\"
    WHITESPACE@40..41 \" \"
    MODULE_KW@41..47 \"module\"
    WHITESPACE@47..48 \" \"
    QUALIFIED_NAME@48..57
      NAME@48..52
        IDENT@48..52 \"java\"
      DOT@52..53 \".\"
      NAME@53..57
        IDENT@53..57 \"base\"
    SEMICOLON@57..58 \";\"
"
    );
    assert_eq!(errors("import module java.base;"), Vec::<String>::new());
    // A module named `module` is imported like any other.
    assert!(tree("import module;").contains("IDENT@7..13 \"module\""));
}

#[test]
fn annotations_and_comments_belong_to_the_package() {
    let text = "// loose\n\n/** Docs. */\n@Deprecated(since = \"9\")\npackage p;";
    let tree = tree(text);
    assert!(
        tree.starts_with("SOURCE_FILE@0..58\n  LINE_COMMENT@0..8"),
        "{tree}"
    );
    assert!(
        tree.contains("  PACKAGE_DECL@10..58\n    DOC_COMMENT@10..22"),
        "{tree}"
    );
    assert!(tree.contains("      ANNOTATION@23..47"), "{tree}");
    assert!(tree.contains("ANNOTATION_ARGS@34..47"), "{tree}");
}

#[test]
fn reads_module_declarations() {
    let text = "@Foo open module com.app {\n  requires transitive static java.sql;\n  \
                requires transitive;\n  exports a.b to c, d.e;\n  opens f;\n  uses g.H;\n  \
                provides g.H with i.J, k.L;\n}";
    assert!(errors(text).is_empty(), "{:?}", errors(text));
    let tree = tree(text);
    for line in [
        "MODULE_DECL@0..",
        "OPEN_KW@5..9 \"open\"",
        "MODULE_KW@10..16 \"module\"",
        "REQUIRES_DIRECTIVE@",
        "TRANSITIVE_KW@",
        "EXPORTS_DIRECTIVE@",
        "TO_KW@",
        "OPENS_DIRECTIVE@",
        "USES_DIRECTIVE@",
        "PROVIDES_DIRECTIVE@",
        "WITH_KW@",
    ] {
        assert!(tree.contains(line), "missing {line}:\n{tree}");
    }
    // `requires transitive;` needs a module named `transitive`.
    assert_eq!(tree.matches("TRANSITIVE_KW").count(), 1, "{tree}");
}

#[test]
fn recovers_inside_files_and_modules() {
    assert_eq!(
        errors("import a.;\npackage ;\nmodule m { exports ; frob x; provides A B; }"),
        [
            "syntax.expected@9 IDENT",
            "syntax.expected@19 IDENT",
            // A name missing in a node just started is reported where the next token is.
            "syntax.expected@40 IDENT",
            "java.parse.expected-directive@42",
            "syntax.expected@60 WITH_KW",
        ]
    );
    // What starts no declaration is one error up to the next one.
    let tree = tree("garbage ( more\nimport a;");
    assert!(tree.contains("  ERROR@0..14\n"), "{tree}");
    assert!(tree.contains("  IMPORT_DECL@15..24"), "{tree}");
}
