use std::collections::BTreeMap;
use std::path::Path;

use devforge_core::MenuRegistry;
use serde_json::json;

use super::{
    CUSTOM, Contributed, FILE_TEMPLATE_POINT, FileTemplates, TemplateSetting, civil, fill,
    package_of, template_def,
};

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

/// The texts of the entries in `menus`.
fn texts(menus: &MenuRegistry) -> Vec<String> {
    menus.actions().into_iter().map(|a| a.text).collect()
}

#[test]
fn a_plugin_s_setting_holds_its_templates() {
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.rules\"\nname = \"n\"\nversion = \"1.0.0\"\n\
         [compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    let of = |payload: serde_json::Value| template_def(&manifest, &payload);
    let kept = json!({ "id": "r", "setting": "templates", "edit": "e", "append": true });
    let Contributed::Setting(setting) = of(kept).expect("setting") else {
        panic!("a setting");
    };
    let (templates, menus) = (FileTemplates::default(), MenuRegistry::new());
    let first = json!([
        { "title": "a", "file": ".toolignore", "body": "x" },
        { "title": "b", "file": "$NAME$.rules", "body": "" },
    ]);
    let key = "rules.templates".to_string();
    templates
        .add_setting(key.clone(), setting, &first, &menus)
        .expect("taken");
    assert_eq!(texts(&menus), ["a", "b", "e"]);
    let appends = |n: u8| {
        let id = format!("com.example.rules.fileTemplate.r.{n}");
        templates.get(&id).map(|t| t.append)
    };
    // One the user names is a new file each time.
    assert_eq!((appends(0), appends(1)), (Some(true), Some(false)));

    let next = |_: &str| json!([{ "title": "c", "file": "c", "body": "" }]);
    templates
        .refresh(&["other".to_string()], next, &menus)
        .expect("not its key");
    assert_eq!(texts(&menus), ["a", "b", "e"]);
    templates.refresh(&[key], next, &menus).expect("taken");
    assert_eq!(texts(&menus), ["c", "e"]);
    assert_eq!(appends(1), None);

    for bad in [
        json!({ "id": "r", "setting": "s", "text": "t" }),
        json!({ "id": "r", "edit": "e", "text": "t", "file": "f" }),
        json!({ "id": "r", "file": "f" }),
    ] {
        assert!(of(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn the_user_s_own_templates_take_the_place_of_the_ones_before() {
    let (templates, menus) = (FileTemplates::default(), MenuRegistry::new());
    let own = json!([
        { "title": "Page", "file": "$NAME$.page.ts", "body": "x" },
        { "title": "Bad", "file": "a/b", "body": "" },
        { "title": "Notes", "file": "NOTES.md", "body": "" },
    ]);
    let setting = TemplateSetting::own().expect("own");
    assert_eq!(setting.templates(&json!("odd")), []);
    templates
        .add_setting(CUSTOM.into(), setting, &own, &menus)
        .expect("taken");
    assert_eq!(texts(&menus), ["Page", "Notes"]);
    let page = templates.get("platform.fileTemplate.0").expect("page");
    assert_eq!(page.around_name(), Some(("", ".page.ts")));
    let notes = templates.get("platform.fileTemplate.2").expect("notes");
    assert_eq!(notes.around_name(), None);

    templates
        .refresh(&[CUSTOM.to_string()], |_| json!([]), &menus)
        .expect("none");
    assert_eq!(texts(&menus), Vec::<String>::new());
    assert!(templates.get("platform.fileTemplate.0").is_none());
}

/// A plugin answers for its own templates only: several are in a submenu it declares, and none
/// is in another plugin's.
#[test]
fn the_official_plugins_keep_their_templates_apart() {
    let plugins = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
    let mut seen = 0;
    for folder in std::fs::read_dir(plugins).expect("plugins").flatten() {
        let Ok(text) = std::fs::read_to_string(folder.path().join("plugin.toml")) else {
            continue;
        };
        let manifest = devforge_plugin_manifest::Manifest::parse(&text).expect("manifest");
        let of = |point: &str| manifest.extensions.get(point).cloned().unwrap_or_default();
        let groups: Vec<String> = of(crate::plugins::ACTION_GROUP_POINT)
            .iter()
            .filter_map(|group| group["id"].as_str().map(ToString::to_string))
            .collect();
        let templates = of(FILE_TEMPLATE_POINT);
        let several = templates.len() > 1 || templates.iter().any(|t| t.get("setting").is_some());
        for template in &templates {
            let name = folder.file_name();
            match template["group"].as_str() {
                Some(group) => assert!(groups.iter().any(|own| own == group), "{name:?}: {group}"),
                None => assert!(!several, "{name:?} needs a submenu of its own"),
            }
            seen += 1;
        }
    }
    assert!(seen > 50, "{seen}");
}
