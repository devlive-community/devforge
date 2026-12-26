use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Project, Rename, SourceFile};

const SHOP: &str = "package shop;
import java.util.Map;
import java.util.Set;
import java.utill.Gone;
public class Shop {
    List<String> names;
    Kind kind;
}
";

fn project(text: &str) -> (Project, SourceFile) {
    let mut classes = ClassSet::new();
    for binary in [
        "java.lang.Object",
        "java.lang.String",
        "java.util.List",
        "java.awt.List",
        "java.util.Map",
        "java.util.Set",
        "acme.List",
    ] {
        classes.add_class(binary);
    }
    let path = PathBuf::from("/src/shop/Shop.java");
    let file = SourceFile::parse(path.clone(), text.to_string());
    let project = Project::new(classes, vec![Arc::new(file)]);
    (project, SourceFile::parse(path, text.to_string()))
}

/// The text `rename` makes of `text`, the edits of one file.
fn applied(text: &str, rename: &Rename) -> String {
    let mut out = text.to_string();
    for edit in rename.edits.iter().rev() {
        out.replace_range(edit.start..edit.end, &edit.text);
    }
    out
}

fn ids(project: &Project, file: &SourceFile, at: &str) -> Vec<String> {
    let offset = SHOP.find(at).expect("place");
    project
        .quick_fixes(file, offset)
        .into_iter()
        .map(|fix| fix.id)
        .collect()
}

#[test]
fn an_unknown_type_is_imported_from_the_classes_named_so_the_jdk_first() {
    let (project, file) = project(SHOP);
    assert_eq!(
        ids(&project, &file, "List<"),
        [
            "import:java.awt.List",
            "import:java.util.List",
            "import:acme.List"
        ]
    );
    let offset = SHOP.find("List<").expect("place");
    let (fix, rename) = project
        .quick_fix(&file, offset, "import:java.util.List")
        .expect("fix");
    assert_eq!(fix.title, "java.fix.import");
    assert_eq!(fix.params, vec![("name", "java.util.List".to_string())]);
    let text = applied(SHOP, &rename);
    assert!(
        text.contains("import java.util.List;\nimport java.util.Map;"),
        "{text}"
    );
    // A type no class is named after has nothing to import.
    assert!(ids(&project, &file, "Kind kind").is_empty());
}

#[test]
fn imports_that_are_unused_or_wrong_are_removed() {
    let (project, file) = project(SHOP);
    assert_eq!(
        ids(&project, &file, "import java.util.Map"),
        ["removeImport:14", "removeUnusedImports"]
    );
    let offset = SHOP.find("import java.util.Map").expect("place");
    let (_, rename) = project
        .quick_fix(&file, offset, "removeUnusedImports")
        .expect("fix");
    let text = applied(SHOP, &rename);
    assert!(
        text.starts_with("package shop;\nimport java.utill.Gone;\npublic class"),
        "{text}"
    );
    // An import of what does not exist; the caret anywhere on its line.
    let wrong = SHOP.find("import java.utill").expect("place");
    let fixes = project.quick_fixes(&file, wrong);
    assert_eq!(fixes.len(), 1);
    let (_, rename) = project.quick_fix(&file, wrong, &fixes[0].id).expect("fix");
    assert!(!applied(SHOP, &rename).contains("Gone"));
    // A fix that no longer applies.
    assert_eq!(
        project.quick_fix(&file, wrong, "import:java.util.List"),
        Err("java.fix.gone")
    );
}

#[test]
fn no_empty_lines_are_left_where_the_last_imports_were() {
    let shop = |imports: &str| format!("package shop;\n\n{imports}\n\npublic class Shop {{}}\n");
    let without = |imports: &str, fix: &str| {
        let text = shop(imports);
        let (project, file) = project(&text);
        let offset = text.find("import").expect("import");
        let (_, rename) = project.quick_fix(&file, offset, fix).expect("fix");
        applied(&text, &rename)
    };
    let two = "import java.util.List;\nimport java.util.Map;";
    assert_eq!(
        without(two, "removeUnusedImports"),
        "package shop;\n\npublic class Shop {}\n"
    );
    assert_eq!(
        without("import java.util.Map;", "removeImport:15"),
        "package shop;\n\npublic class Shop {}\n"
    );
    let noted = "import java.util.List;\n// Kept.\n\nimport java.util.Map;";
    let left = without(noted, "removeUnusedImports");
    assert!(left.contains("// Kept."), "{left:?}");
}

const COUNTER: &str = "package shop;
class Counter {
    private int spare = 1;
    /** Not called. */
    private int helper() { return 1; }

    int count() {
        int unused = 2;
        int called = helper2();
        return 0;
    }

    int helper2() { return 2; }
}
";

#[test]
fn unused_declarations_are_removed_or_their_warning_suppressed() {
    let (project, file) = project(COUNTER);
    let at = |text: &str| COUNTER.find(text).expect("place");
    let fixes = project.quick_fixes(&file, at("spare"));
    let titles: Vec<&str> = fixes.iter().map(|f| f.title).collect();
    assert_eq!(titles, ["java.fix.removeField", "java.fix.suppressUnused"]);
    let (_, rename) = project
        .quick_fix(&file, at("spare"), &fixes[0].id)
        .expect("remove");
    assert!(!applied(COUNTER, &rename).contains("spare"));
    let (_, rename) = project
        .quick_fix(&file, at("spare"), &fixes[1].id)
        .expect("suppress");
    assert!(
        applied(COUNTER, &rename)
            .contains("    @SuppressWarnings(\"unused\")\n    private int spare = 1;")
    );

    // A method goes with its comment's line kept apart from it.
    let fixes = project.quick_fixes(&file, at("helper()"));
    assert_eq!(fixes[0].title, "java.fix.removeMethod");
    let (_, rename) = project
        .quick_fix(&file, at("helper()"), &fixes[0].id)
        .expect("remove");
    assert!(!applied(COUNTER, &rename).contains("helper()"));

    // A local's annotation goes on its line; one whose initializer calls is not removed.
    let fixes = project.quick_fixes(&file, at("unused"));
    assert_eq!(fixes.len(), 2);
    let (_, rename) = project
        .quick_fix(&file, at("unused"), &fixes[1].id)
        .expect("suppress");
    assert!(applied(COUNTER, &rename).contains("@SuppressWarnings(\"unused\") int unused = 2;"));
    let fixes = project.quick_fixes(&file, at("called ="));
    let titles: Vec<&str> = fixes.iter().map(|f| f.title).collect();
    assert_eq!(titles, ["java.fix.suppressUnused"]);
}
