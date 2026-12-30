use super::*;
use serde_json::json;

#[test]
fn versions_with_an_archive_for_this_system_are_offered() {
    let (listed, name, ending) = here().expect("system");
    let list = json!([
        { "version": "v24.1.0", "files": [listed], "lts": "Krypton" },
        { "version": "v23.0.0", "files": ["headers"], "lts": false },
    ]);
    let found = read(&list);
    assert_eq!(found.len(), 1);
    let file = format!("https://nodejs.org/dist/v24.1.0/node-v24.1.0-{name}.{ending}");
    assert_eq!((found[0].url.as_str(), found[0].lts), (file.as_str(), true));
}
