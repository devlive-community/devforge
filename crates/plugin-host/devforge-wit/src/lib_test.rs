use std::collections::BTreeSet;

use wit_parser::{Resolve, WorldItem, WorldKey};

use super::{PLATFORM_IMPORTS, PLATFORM_PACKAGE, PLUGIN_WORLD, platform_dir};

#[test]
fn platform_package_parses_and_matches_the_declared_surface() {
    let mut resolve = Resolve::new();
    let (package, _) = resolve.push_dir(platform_dir()).expect("wit parses");
    assert_eq!(resolve.packages[package].name.to_string(), PLATFORM_PACKAGE);

    let world = resolve
        .select_world(&[package], Some(PLUGIN_WORLD))
        .expect("world");
    let name_of = |key: &WorldKey, item: &WorldItem| match (key, item) {
        (_, WorldItem::Interface { id, .. }) => {
            resolve.interfaces[*id].name.clone().unwrap_or_default()
        }
        (WorldKey::Name(name), _) => name.clone(),
        (WorldKey::Interface(id), _) => resolve.interfaces[*id].name.clone().unwrap_or_default(),
    };
    let imports: BTreeSet<String> = resolve.worlds[world]
        .imports
        .iter()
        .map(|(key, item)| name_of(key, item))
        .filter(|name| name != "types")
        .collect();
    let expected: BTreeSet<String> = PLATFORM_IMPORTS.iter().map(|s| s.to_string()).collect();
    assert_eq!(imports, expected);
    let exports: Vec<String> = resolve.worlds[world]
        .exports
        .iter()
        .map(|(key, item)| name_of(key, item))
        .collect();
    assert_eq!(exports, ["plugin"]);
}
