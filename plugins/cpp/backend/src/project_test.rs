use super::*;

#[test]
fn targets_and_tests_are_found_in_cmakes_files() {
    let dir = tempfile::tempdir().expect("a folder");
    let base = dir.path();
    let write = |path: &str, text: &str| {
        let path = base.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(&path, text).expect("written");
        path
    };
    write(
        "app/CMakeLists.txt",
        "project(shop CXX)\n# add_executable(no main.cpp)\nadd_subdirectory(tests)\nAdd_Executable (${PROJECT_NAME}\n  \"src/main.cpp\" other.cpp)\nadd_executable(tool tool.cpp)\nadd_test(NAME plain COMMAND tool)\n",
    );
    write(
        "app/tests/CMakeLists.txt",
        "add_executable(checks ${FILES})\n",
    );
    let main = write("app/src/main.cpp", "");
    let tool = write("app/tool.cpp", "");
    let lost = write("app/src/lost.cpp", "");
    let cart = write("app/tests/cart.cc", "\nTEST(Cart, Adds) {}\n");
    write("app/out/CMakeCache.txt", "");
    write("app/out/copy.cc", "TEST(Only, There) {}\n");
    let app = root(base, &cart).expect("a project");
    assert_eq!(app, base.join("app"));
    assert_eq!(root(&base.join("app/src"), &main), None);
    assert_eq!(target(&app, &main).as_deref(), Some("shop"));
    assert_eq!(target(&app, &tool).as_deref(), Some("tool"));
    assert_eq!(target(&app, &cart).as_deref(), Some("checks"));
    assert_eq!(target(&app, &lost), None);
    assert_eq!(test(&app, "Many/Cart.Adds/0"), Some((cart, 1)));
    assert_eq!(test(&app, "plain"), Some((app.join(LISTS), 6)));
    assert_eq!(test(&app, "Only.There"), None);
}

#[test]
fn cmake_tells_of_its_programs() {
    let dir = tempfile::tempdir().expect("a folder");
    let reply = dir.path().join(".cmake/api/v1/reply");
    std::fs::create_dir_all(&reply).expect("made");
    let write = |name: &str, text: Value| {
        std::fs::write(reply.join(name), text.to_string()).expect("written");
    };
    write("index-1.json", Value::Null);
    write(
        "index-2.json",
        serde_json::json!({ "reply": { "client-devforge": { "codemodel-v2": { "jsonFile": "m" } } } }),
    );
    write(
        "m",
        serde_json::json!({ "paths": { "source": "/src", "build": "/out" }, "configurations": [
            { "name": "Release", "targets": [] },
            { "name": "Debug", "targets": [{ "jsonFile": "a" }, { "jsonFile": "l" }] },
        ] }),
    );
    write(
        "a",
        serde_json::json!({ "type": "EXECUTABLE", "name": "a", "nameOnDisk": "a.exe",
            "artifacts": [{ "path": "bin/a.pdb" }, { "path": "bin/a.exe" }],
            "sources": [{ "path": "main.c" }] }),
    );
    write(
        "l",
        serde_json::json!({ "type": "STATIC_LIBRARY", "name": "l" }),
    );
    assert_eq!(
        executables(dir.path(), "Debug"),
        [Executable {
            name: "a".into(),
            program: "/out/bin/a.exe".into(),
            sources: vec!["/src/main.c".into()],
        }]
    );
    assert!(executables(dir.path(), "Release").is_empty());
    assert!(executables(Path::new("/gone"), "Debug").is_empty());
}
