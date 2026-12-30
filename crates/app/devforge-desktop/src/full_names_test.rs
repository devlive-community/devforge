use std::fs;

use super::*;

fn names(list: &[(&str, &str)]) -> Vec<Name> {
    list.iter()
        .map(|(from, to)| Name {
            from: (*from).to_string(),
            to: (*to).to_string(),
        })
        .collect()
}

fn changed(text: &str, list: &[(&str, &str)], build: bool, short: bool) -> String {
    let mut out = text.to_string();
    for (start, end, new) in found(text, &names(list), build, short).into_iter().rev() {
        out.replace_range(start..end, &new);
    }
    out
}

#[test]
fn only_whole_names_change() {
    let list = [("com.shop.service", "com.shop.core")];
    assert_eq!(
        changed(
            "com.shop.service com.shop.service.Order com.shop.services my.com.shop.service \
             com.shop.service-api \"com.shop.service\"",
            &list,
            false,
            false
        ),
        "com.shop.core com.shop.core.Order com.shop.services my.com.shop.service \
         com.shop.service-api \"com.shop.core\""
    );
}

#[test]
fn artifacts_keep_their_names_in_build_files() {
    let list = [("com.shop", "com.store")];
    let pom = "<groupId>com.shop</groupId>\n<mainClass>com.shop.App</mainClass>\n";
    assert_eq!(
        changed(pom, &list, true, false),
        "<groupId>com.shop</groupId>\n<mainClass>com.store.App</mainClass>\n"
    );
    let gradle =
        "group = 'com.shop'\nimplementation 'com.shop.lib:core:1'\nmainClass = 'com.shop.App'\n";
    assert_eq!(
        changed(gradle, &list, true, true),
        "group = 'com.shop'\nimplementation 'com.shop.lib:core:1'\nmainClass = 'com.store.App'\n"
    );
    // A log level in YAML is a package's.
    assert_eq!(
        changed("com.shop: debug", &list, false, false),
        "com.store: debug"
    );
}

#[test]
fn code_that_imports_a_class_writes_its_simple_name() {
    let list = [("a.Order", "a.Purchase")];
    let importing = "import a.Order\nval o: Order = Order()\nval p = OrderBook() // b.Order\nval s = \"Order\"\n";
    assert_eq!(
        changed(importing, &list, false, true),
        "import a.Purchase\nval o: Purchase = Purchase()\nval p = OrderBook() // b.Order\nval s = \"Order\"\n"
    );
    assert_eq!(
        changed("package a\nval o = Order()\n", &list, false, true),
        "package a\nval o = Purchase()\n"
    );
    // Another class of that name.
    let other = "import b.Order\nval o = Order()\n";
    assert_eq!(changed(other, &list, false, true), other);
}

#[test]
fn a_change_set_is_completed_with_the_other_files() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("folder")).expect("folder");
        fs::write(&path, text).expect("write");
        path
    };
    let java = write("src/Use.java", "import a.b.Order;\n/** a.b.Order */\n");
    let xml = write("mapper.xml", "<select resultType=\"a.b.Order\"/>\n");
    let readme = write("README.md", "See a.b.Order\n");
    let service = write("META-INF/services/a.b.Order", "a.b.Order$Fast\n");
    write(".gitignore", "target/\n");
    let output = write("target/classes/mapper.xml", "a.b.Order");
    let set = json!({
        "changes": [
            { "path": java, "kind": "edit", "edits": [{ "start": 11, "end": 16, "old": "Order", "text": "Purchase" }] },
        ],
        "names": [{ "from": "a.b.Order", "to": "a.b.Purchase" }],
    });
    let read = |path: &Path| fs::read_to_string(path).ok();
    let paths = |set: &Value| -> Vec<(String, PathBuf)> {
        set["changes"]
            .as_array()
            .expect("changes")
            .iter()
            .map(|c| {
                (
                    c["kind"].as_str().expect("kind").to_string(),
                    c["path"].as_str().expect("path").into(),
                )
            })
            .collect()
    };

    let mut plain = set.clone();
    let ending = |list: &[&str]| list.iter().map(ToString::to_string).collect();
    let kinds = NameFiles {
        full: ending(&["java", "xml"]),
        short: ending(&[]),
        artifacts: ending(&["pom.xml"]),
        folders: ending(&["META-INF"]),
    };
    complete(root, &kinds, &mut plain, false, &|_| None, &read);
    assert_eq!(
        paths(&plain),
        [
            ("edit".to_string(), service.clone()),
            ("edit".to_string(), xml),
            ("edit".to_string(), java),
            ("move".to_string(), service),
        ]
    );
    assert_eq!(plain["names"], Value::Null);
    let java_edits = plain["changes"][2]["edits"].as_array().expect("edits");
    assert_eq!(java_edits.len(), 2, "the import once, the comment too");
    let to = plain["changes"][3]["to"].as_str().expect("to");
    assert!(to.ends_with("a.b.Purchase"), "{to}");

    let mut told = set;
    complete(root, &kinds, &mut told, true, &|_| None, &read);
    let told = paths(&told);
    assert!(told.iter().any(|(_, path)| *path == readme));
    assert!(!told.iter().any(|(_, path)| *path == output));
}
