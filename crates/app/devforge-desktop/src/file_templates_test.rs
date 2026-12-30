use std::collections::BTreeMap;
use std::path::Path;

use devforge_core::MenuRegistry;
use serde_json::json;

use super::{
    CUSTOM, FILE_TEMPLATE_POINT, FileTemplates, TemplateSet, civil, fill, package_of, template_def,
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
    let sources = ["java", "kotlin"].map(String::from).into();
    assert_eq!(
        package_of(Path::new("/w/app/src/main/java/com/shop"), None, &sources),
        "com.shop"
    );
    assert_eq!(
        package_of(Path::new("/w/app/src/main/kotlin"), None, &sources),
        ""
    );
    assert_eq!(package_of(Path::new("/w/docs"), None, &sources), "");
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
fn the_user_changes_the_templates_of_a_plugin() {
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.rules\"\nname = \"n\"\nversion = \"1.0.0\"\n\
         [compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    let of = |payload: serde_json::Value| template_def(&manifest, &payload);
    let came = [
        json!({ "id": "a", "text": "a", "file": ".toolignore", "group": "g", "append": true, "body": "x" }),
        json!({ "id": "b", "text": "b", "extension": "rules", "group": "g" }),
    ];
    let set = |payloads: &[serde_json::Value]| {
        let all = payloads
            .iter()
            .map(|one| of(one.clone()).expect("template"));
        TemplateSet::of(manifest.id(), all.collect())
    };
    let property = set(&came).property();
    assert_eq!(
        property["x-templates"][1],
        json!({ "id": "b", "title": "b", "file": "$NAME$.rules", "body": "" })
    );
    let (templates, menus) = (FileTemplates::default(), MenuRegistry::new());
    let key = "rules.fileTemplates".to_string();
    templates
        .add(key.clone(), set(&came), &json!([]), &menus)
        .expect("taken");
    let edit = "action.editPluginTemplates";
    assert_eq!(texts(&menus), ["a", "b", edit]);

    let next = |_: &str| {
        json!([
            { "id": "a", "title": "A", "file": ".toolignore", "body": "mine" },
            { "id": "b", "removed": true },
            { "id": "gone", "title": "G", "file": "g", "body": "" },
            { "title": "c", "file": ".toolignore", "body": "" },
            { "title": "d", "file": "$NAME$.d", "body": "" },
            { "title": "", "file": "e", "body": "" },
        ])
    };
    templates
        .refresh(&["other".to_string()], next, &menus)
        .expect("not its key");
    assert_eq!(texts(&menus), ["a", "b", edit]);
    templates.refresh(&[key], next, &menus).expect("taken");
    assert_eq!(texts(&menus), ["A", "c", "d", edit]);
    let get = |id: &str| templates.get(&format!("com.example.rules.fileTemplate.{id}"));
    // It keeps its id, so a shortcut for it still works.
    assert_eq!(
        get("a").map(|t| (t.body, t.append)),
        Some(("mine".into(), true))
    );
    assert!(get("b").is_none());
    // Rules for the same file add up as the plugin's do; one the user names is a new file.
    assert_eq!(get("own.0").map(|t| t.append), Some(true));
    assert_eq!(get("own.1").map(|t| t.append), Some(false));

    templates.remove_plugin(manifest.id(), &menus);
    assert_eq!(texts(&menus), Vec::<String>::new());
    assert!(get("a").is_none());

    // Directly under New there is no entry to change them for each plugin.
    let alone = json!({ "id": "a", "text": "a", "file": "a" });
    templates
        .add("k".into(), set(&[alone]), &json!([]), &menus)
        .expect("taken");
    assert_eq!(texts(&menus), ["a"]);

    for bad in [
        json!({ "id": "r", "setting": "s" }),
        json!({ "id": "r", "file": "f" }),
        json!({ "id": "edit", "text": "t", "file": "f" }),
        json!({ "id": "own.1", "text": "t", "file": "f" }),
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
    let setting = TemplateSet::own().expect("own");
    assert_eq!(setting.templates(&json!("odd")), []);
    templates
        .add(CUSTOM.into(), setting, &own, &menus)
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
        let declared = of(crate::plugins::ACTION_GROUP_POINT);
        // The submenu is called what the plugin and its settings page are.
        for group in &declared {
            if group["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("ProjectView.Popup.New."))
            {
                assert_eq!(group["text"].as_str(), Some(&*manifest.plugin.name));
            }
        }
        let groups: Vec<String> = declared
            .iter()
            .filter_map(|group| group["id"].as_str().map(ToString::to_string))
            .collect();
        let templates = of(FILE_TEMPLATE_POINT);
        let several = templates.len() > 1;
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
