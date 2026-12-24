use std::fs;

use serde_json::json;

use super::*;

#[test]
fn classes_are_found_in_files_and_folders_of_other_names() {
    let dir = tempfile::tempdir().expect("project");
    let root = dir.path();
    // Kotlin's convention leaves out the folders of the package all code shares.
    let files = [
        ("app/main/Start.kt", "package com.shop\nfun main() {}\n"),
        (
            "app/main/cart/All.kt",
            "package com.shop.cart\nclass Cart\nobject Tool {\n  @JvmStatic fun main(a: Array<String>) {}\n}\n",
        ),
        (
            "lib/test/Tests.kt",
            "package com.shop\nclass ATest {\n  @Test\n  fun `is ok`() {}\n}\n",
        ),
    ];
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        fs::write(path, text).expect("file");
    }
    let url = |name: &str| {
        format!(
            "file://{}{}",
            if cfg!(windows) { "/" } else { "" },
            root.join(name).display()
        )
    };
    let model = json!({ "modules": {
        "app": { "contentRoots": [{ "sourceRoots": [{ "path": url("app/main"), "kind": "main" }] }] },
        "lib": { "contentRoots": [{ "sourceRoots": [
            { "path": url("lib/test"), "kind": "test" },
            { "path": url("lib/res"), "kind": "resources" },
        ] }] },
    } });
    let pair = |class: &str| (class.to_string(), "app".to_string());
    assert_eq!(
        main_classes(&model),
        [pair("com.shop.StartKt"), pair("com.shop.cart.Tool")]
    );
    assert_eq!(
        module_of(&model, "main", "com.shop.StartKt").as_deref(),
        Some("app")
    );
    assert_eq!(module_of(&model, "main", "com.shop.Nope"), None);
    assert_eq!(
        module_of(&model, "test", "com.shop.ATest").as_deref(),
        Some("lib")
    );
    let tests = root.join("lib/test/Tests.kt");
    assert_eq!(
        locate(&model, "com.shop.ATest", Some("is ok")),
        Some((tests.clone(), 3))
    );
    assert_eq!(locate(&model, "com.shop.ATest", None), Some((tests, 1)));
    assert_eq!(roots(&model).len(), 2);
}
