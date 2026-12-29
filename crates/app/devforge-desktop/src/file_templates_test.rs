use std::collections::BTreeMap;
use std::path::Path;

use devforge_core::MenuRegistry;
use serde_json::json;

use super::{FileTemplates, civil, fill, own_templates, package_of};

const CLASS: &str =
    "#if ($PACKAGE$)package $PACKAGE$;\n\n#end public class $NAME$ {\n    $END$\n}\n";

fn vars(pairs: &[(&'static str, &str)]) -> BTreeMap<&'static str, String> {
    pairs.iter().map(|(k, v)| (*k, (*v).to_string())).collect()
}

#[test]
fn templates_fill_their_variables_and_keep_conditional_parts_only_when_set() {
    let filled = fill(CLASS, &vars(&[("NAME", "Shape"), ("PACKAGE", "geo")]));
    assert_eq!(
        filled.text,
        "package geo;\n\n public class Shape {\n    \n}\n"
    );
    assert_eq!(
        &filled.text[..filled.cursor],
        "package geo;\n\n public class Shape {\n    "
    );

    let plain = fill(CLASS, &vars(&[("NAME", "Shape"), ("PACKAGE", "")]));
    assert_eq!(plain.text, " public class Shape {\n    \n}\n");

    // `$$` is a dollar; unknown variables and stray dollars stay.
    let other = fill("cost: $$5 $UNKNOWN$ a$b", &vars(&[]));
    assert_eq!(other.text, "cost: $5 $UNKNOWN$ a$b");
    assert_eq!(other.cursor, other.text.len());
}

#[test]
fn a_folder_s_package_comes_from_its_source_root_or_its_layout() {
    assert_eq!(
        package_of(Path::new("/w/app/src/main/java/com/shop"), None),
        "com.shop"
    );
    assert_eq!(package_of(Path::new("/w/app/src/main/kotlin"), None), "");
    assert_eq!(package_of(Path::new("/w/docs"), None), "");
}

#[test]
fn days_count_from_the_epoch() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(20_806), (2026, 12, 19));
}

#[test]
fn the_user_s_own_templates_take_the_place_of_the_ones_before() {
    let (templates, menus) = (FileTemplates::default(), MenuRegistry::new());
    let own = json!([
        { "title": "Page", "file": "$NAME$.page.ts", "body": "x" },
        { "title": "Bad", "file": "a/b", "body": "" },
        { "title": "Notes", "file": "NOTES.md", "body": "" },
    ]);
    templates.use_own(&own, &menus).expect("taken");
    let texts = |menus: &MenuRegistry| -> Vec<String> {
        menus.actions().into_iter().map(|a| a.text).collect()
    };
    assert_eq!(texts(&menus), ["Page", "Notes"]);
    let page = templates.get("platform.fileTemplate.0").expect("page");
    assert_eq!(page.around_name(), Some(("", ".page.ts")));
    let notes = templates.get("platform.fileTemplate.2").expect("notes");
    assert_eq!(notes.around_name(), None);

    templates.use_own(&json!([]), &menus).expect("none");
    assert_eq!(texts(&menus), Vec::<String>::new());
    assert!(templates.get("platform.fileTemplate.0").is_none());
    assert_eq!(own_templates(&json!("odd")).expect("nothing"), []);
}
