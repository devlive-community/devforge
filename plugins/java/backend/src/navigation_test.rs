use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use devforge_base::Result;
use serde_json::{Value, json};

use super::{Asked, Navigation, Sources};

/// The IDE as a test sets it: one project model, no JDK.
struct Fake(Mutex<Value>);

impl Sources for Fake {
    fn workspace(&self, _root: &Path) -> Result<Value> {
        Ok(self.0.lock().expect("model").clone())
    }

    fn jdk(&self, _root: &Path) -> Option<PathBuf> {
        None
    }
}

/// Sources that tell when a model was made.
struct Telling(Fake, std::sync::mpsc::Sender<PathBuf>);

impl Sources for Telling {
    fn workspace(&self, root: &Path) -> Result<Value> {
        self.0.workspace(root)
    }

    fn jdk(&self, root: &Path) -> Option<PathBuf> {
        self.0.jdk(root)
    }

    fn made(&self, root: &Path) {
        let _ = self.1.send(root.to_path_buf());
    }
}

fn url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// A model of one Java module whose main sources are at `root`.
fn model(root: &Path) -> Value {
    json!({ "project": { "modules": { "app": {
        "kind": "java",
        "contentRoots": [{ "sourceRoots": [{ "path": url(root), "kind": "main" }] }],
    } } } })
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, text).expect("write");
}

const USER: &str = "package p;\nclass User { void go() { new Thing().spin(); } }\n";

/// Where `definition` of `word` in `text` (the file at `path`) goes, as `(file name, text)`.
fn go(
    navigation: &Navigation,
    sources: &Fake,
    path: &Path,
    text: &str,
    word: &str,
) -> Vec<(String, String)> {
    ask(Asked::Declaration, navigation, sources, path, text, word)
}

/// What `asked` finds for `word` in `text` (the file at `path`), as `(file name, text)`.
fn ask(
    asked: Asked,
    navigation: &Navigation,
    sources: &Fake,
    path: &Path,
    text: &str,
    word: &str,
) -> Vec<(String, String)> {
    let offset = text.find(word).expect("word");
    let answer = navigation
        .places(
            asked,
            json!({ "path": path, "version": 1, "text": text, "offset": offset }),
            sources,
        )
        .expect("places");
    answer
        .as_array()
        .expect("list")
        .iter()
        .map(|place| {
            let target = PathBuf::from(place["path"].as_str().expect("path"));
            // The file asked about is as the editor has it.
            let text = if target == path {
                text.to_string()
            } else {
                std::fs::read_to_string(&target).expect("target")
            };
            let (start, end) = (
                place["start"].as_u64().expect("start") as usize,
                place["end"].as_u64().expect("end") as usize,
            );
            (
                target
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned(),
                text[start..end].to_string(),
            )
        })
        .collect()
}

fn found(file: &str, name: &str) -> Vec<(String, String)> {
    vec![(file.to_string(), name.to_string())]
}

#[test]
fn declarations_are_found_in_the_sources_the_project_model_names() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    let thing = main.join("p/Thing.java");
    write(&user, USER);
    write(&thing, "package p;\nclass Thing { void spin() {} }\n");
    // Outside the source roots: not part of the project.
    write(
        &root.join("scripts/p/Thing.java"),
        "package p;\nclass Thing {}\n",
    );
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());

    assert!(
        go(&navigation, &sources, &user, USER, "Thing").is_empty(),
        "no open project holds the file"
    );
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    assert_eq!(
        go(&navigation, &sources, &user, USER, "Thing"),
        found("Thing.java", "Thing")
    );
    assert_eq!(
        go(&navigation, &sources, &user, USER, "spin"),
        found("Thing.java", "spin")
    );

    // A file changed on disk is read again.
    write(
        &thing,
        "package p;\nclass Thing {\n  void stop() {}\n  void spin() {}\n}\n",
    );
    let later = SystemTime::now() + Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&thing)
        .and_then(|file| file.set_modified(later))
        .expect("touch");
    let edited = USER.replace("spin()", "stop()");
    assert_eq!(
        go(&navigation, &sources, &user, &edited, "stop"),
        found("Thing.java", "stop")
    );

    // The text the editor sends is the file asked about, saved or not.
    let unsaved = "package p;\nclass User { Thing kept; void go() { kept.spin(); } }\n";
    assert_eq!(
        go(&navigation, &sources, &user, unsaved, "kept."),
        found("User.java", "kept"),
        "{unsaved}"
    );
}

#[test]
fn implementations_and_types_are_answered_from_the_same_model() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    write(
        &main.join("p/Thing.java"),
        "package p;\ninterface Thing { void spin(); }\n",
    );
    write(
        &main.join("p/Top.java"),
        "package p;\nclass Top implements Thing { public void spin() {} }\n",
    );
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(root, Arc::clone(&sources) as Arc<dyn Sources + Send>);

    let text = "package p;\nclass User { Thing it; void go() { it.spin(); } }\n";
    write(&user, text);
    let implementations = |word| {
        ask(
            Asked::Implementations,
            &navigation,
            &sources,
            &user,
            text,
            word,
        )
    };
    assert_eq!(implementations("Thing"), found("Top.java", "Top"));
    assert_eq!(implementations("spin"), found("Top.java", "spin"));
    assert_eq!(
        ask(
            Asked::TypeDeclaration,
            &navigation,
            &sources,
            &user,
            text,
            "it."
        ),
        found("Thing.java", "Thing")
    );
}

#[test]
fn without_a_project_model_the_project_folder_is_read_without_build_output() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().to_path_buf();
    let user = root.join("p/User.java");
    write(&user, USER);
    write(
        &root.join("q/Thing.java"),
        "package p;\nclass Thing { void spin() {} }\n",
    );
    write(
        &root.join("target/p/Thing.java"),
        "package p;\nclass Thing {}\n",
    );
    write(
        &root.join(".hidden/p/Thing.java"),
        "package p;\nclass Thing {}\n",
    );
    let sources = Arc::new(Fake(Mutex::new(json!({ "project": { "modules": {} } }))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    assert_eq!(
        go(&navigation, &sources, &user, USER, "Thing"),
        found("Thing.java", "Thing")
    );
    let answer = navigation
        .places(Asked::Declaration,
            json!({ "path": user, "version": 1, "text": USER, "offset": USER.find("Thing").expect("at") }),
            sources.as_ref(),
        )
        .expect("definition");
    assert!(
        answer[0]["path"]
            .as_str()
            .expect("path")
            .replace('\\', "/")
            .contains("/q/"),
        "{answer}"
    );

    // A new project model makes the model anew.
    let other = root.join("other");
    write(
        &other.join("p/Thing.java"),
        "package p;\nclass Thing { void spin() {} }\n",
    );
    *sources.0.lock().expect("model") = model(&other);
    write(&other.join("p/User.java"), USER);
    navigation.changed(&root, Arc::clone(&sources) as Arc<dyn Sources + Send>);
    let answer = navigation
        .places(Asked::Declaration,
            json!({ "path": user, "version": 1, "text": USER, "offset": USER.find("Thing").expect("at") }),
            sources.as_ref(),
        )
        .expect("definition");
    assert!(
        answer[0]["path"]
            .as_str()
            .expect("path")
            .replace('\\', "/")
            .contains("/other/"),
        "{answer}"
    );
}

#[test]
fn arguments_that_are_no_definition_question_are_refused() {
    let navigation = Navigation::default();
    let sources = Fake(Mutex::new(json!({})));
    let error = navigation
        .places(Asked::Declaration, json!({ "path": "/x/A.java" }), &sources)
        .expect_err("no text");
    assert_eq!(error.code(), "plugin.params.invalid");
}

#[test]
fn once_the_model_is_made_files_are_colored_by_what_their_names_are() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    write(
        &main.join("p/Thing.java"),
        "package p;\nclass Thing { static int count; }\n",
    );
    let text = "package p;\nclass User { int go() { return Thing.count; } }\n";
    write(&user, text);
    let navigation = Arc::new(Navigation::default());
    let args = json!({ "path": user, "version": 1, "text": text });
    let styles = |answer: &Value| -> Vec<String> {
        answer["highlights"]
            .as_array()
            .expect("highlights")
            .iter()
            .map(|h| h["style"].as_str().expect("style").to_string())
            .collect()
    };
    let before = crate::analyze_in(args.clone(), &navigation).expect("analyze");
    assert!(
        !styles(&before).contains(&"field".to_string()),
        "no model yet"
    );

    let (tell, told) = std::sync::mpsc::channel();
    navigation.opened(
        root.clone(),
        Arc::new(Telling(Fake(Mutex::new(model(&main))), tell)),
    );
    let made = told.recv_timeout(Duration::from_secs(10)).expect("made");
    assert_eq!(made, root);
    let after = crate::analyze_in(args, &navigation).expect("analyze");
    let styles = styles(&after);
    for style in ["keyword", "type", "field", "static", "method"] {
        assert!(styles.contains(&style.to_string()), "{style} in {styles:?}");
    }
}

#[test]
fn hovers_describe_the_sources_once_the_model_is_made() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    write(
        &main.join("p/Thing.java"),
        "package p;\nclass Thing {\n  /** How many. */\n  static int count;\n}\n",
    );
    let text = "package p;\nclass User { int go() { return Thing.count; } }\n";
    write(&user, text);
    let navigation = Arc::new(Navigation::default());
    let offset = text.find("count").expect("count");
    let args = json!({ "path": user, "text": text, "offset": offset });
    assert_eq!(
        navigation.hover(args.clone()).expect("hover"),
        Value::Null,
        "no model yet"
    );

    let (tell, told) = std::sync::mpsc::channel();
    navigation.opened(
        root.clone(),
        Arc::new(Telling(Fake(Mutex::new(model(&main))), tell)),
    );
    told.recv_timeout(Duration::from_secs(10)).expect("made");
    let found = navigation.hover(args).expect("hover");
    assert_eq!(
        found,
        json!({
            "markdown": "<code>p.Thing</code>\n\n```java\nstatic int count\n```\n\nHow many.",
            "start": offset,
            "end": offset + "count".len(),
        })
    );
}

#[test]
fn completions_come_from_the_model_once_it_is_made() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    write(
        &main.join("p/Thing.java"),
        "package p;\nclass Thing { static int count; static void reset() {} }\n",
    );
    let text = "package p;\nclass User { int go() { return Thing.; } }\n";
    write(&user, text);
    let navigation = Arc::new(Navigation::default());
    let offset = text.find("Thing.").expect("thing") + "Thing.".len();
    let args = json!({ "path": user, "text": text, "offset": offset, "trigger": "." });
    assert_eq!(
        navigation.complete(args.clone()).expect("complete"),
        json!({ "items": [], "incomplete": false }),
        "no model yet"
    );

    let (tell, told) = std::sync::mpsc::channel();
    navigation.opened(
        root.clone(),
        Arc::new(Telling(Fake(Mutex::new(model(&main))), tell)),
    );
    told.recv_timeout(Duration::from_secs(10)).expect("made");
    let found = navigation.complete(args).expect("complete");
    let labels: Vec<&str> = found["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i["label"].as_str().expect("label"))
        .collect();
    assert_eq!(labels, ["count", "reset()"]);
    assert_eq!(found["items"][1]["kind"], json!("method"));
}

#[test]
fn a_hierarchy_is_answered_and_its_items_come_back_for_what_is_under_them() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    write(
        &main.join("p/Thing.java"),
        "package p;\ninterface Thing { void spin(); }\n",
    );
    let top =
        "package p;\nclass Top implements Thing { public void spin() {} void go() { spin(); } }\n";
    write(&main.join("p/Top.java"), top);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(root, Arc::clone(&sources) as Arc<dyn Sources + Send>);
    let path = main.join("p/Top.java");
    let names = |answer: &Value| -> Vec<String> {
        answer
            .as_array()
            .expect("items")
            .iter()
            .map(|i| i["name"].as_str().unwrap_or("").to_string())
            .collect()
    };

    let at = top.find("Top").expect("Top");
    let types = navigation
        .hierarchy(
            false,
            json!({ "path": path, "text": top, "offset": at }),
            sources.as_ref(),
        )
        .expect("types");
    assert_eq!(names(&types), ["Top"]);
    assert_eq!(types[0]["origin"], json!(path), "{types}");
    let up = navigation
        .hierarchy(
            false,
            json!({ "item": types[0], "direction": "supertypes" }),
            sources.as_ref(),
        )
        .expect("supertypes");
    assert_eq!(names(&up), ["Object", "Thing"]);
    // An item outside the sources still knows its project.
    assert_eq!(up[0].get("path"), None);
    let object_up = navigation
        .hierarchy(
            false,
            json!({ "item": up[0], "direction": "supertypes" }),
            sources.as_ref(),
        )
        .expect("object");
    assert_eq!(names(&object_up), Vec::<String>::new());

    let at = top.find("spin()").expect("spin");
    let calls = navigation
        .hierarchy(
            true,
            json!({ "path": path, "text": top, "offset": at }),
            sources.as_ref(),
        )
        .expect("calls");
    assert_eq!(names(&calls), ["spin()"]);
    let callers = navigation
        .hierarchy(
            true,
            json!({ "item": calls[0], "direction": "incoming" }),
            sources.as_ref(),
        )
        .expect("callers");
    assert_eq!(names(&callers), ["go()"]);
    assert_eq!(callers[0]["calls"].as_array().map(Vec::len), Some(1));
}

#[test]
fn parameter_info_and_hints_come_once_the_model_is_made() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    write(
        &main.join("p/Thing.java"),
        "package p;\nclass Thing {\n  static void copy(String path, boolean force) {}\n}\n",
    );
    let text = "package p;\nclass User { void go() { Thing.copy(\"a\", true); } }\n";
    write(&user, text);
    let navigation = Arc::new(Navigation::default());
    let offset = text.find("true").expect("true");
    let at = json!({ "path": user, "text": text, "offset": offset, "trigger": "," });
    let range = json!({ "path": user, "text": text, "start": 0, "end": text.len() });
    assert_eq!(
        navigation.signature_help(at.clone()).expect("help"),
        Value::Null
    );
    assert_eq!(
        navigation.inlay_hints(range.clone()).expect("hints"),
        json!([])
    );

    let (tell, told) = std::sync::mpsc::channel();
    navigation.opened(
        root.clone(),
        Arc::new(Telling(Fake(Mutex::new(model(&main))), tell)),
    );
    told.recv_timeout(Duration::from_secs(10)).expect("made");
    assert_eq!(
        navigation.signature_help(at).expect("help"),
        json!({
            "signatures": [{
                "label": "copy(String path, boolean force)",
                "parameters": [[5, 16], [18, 31]],
                "active": 1,
            }],
            "active": 0,
        })
    );
    let quote = text.find("\"a\"").expect("a");
    assert_eq!(
        navigation.inlay_hints(range).expect("hints"),
        json!([
            { "offset": quote, "label": "path:", "kind": "parameter", "padRight": true },
            { "offset": offset, "label": "force:", "kind": "parameter", "padRight": true },
        ])
    );
}

#[test]
fn generating_code_needs_the_model() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    let text = "package p;\nclass User {\n    private int age;\n}\n";
    write(&user, text);
    let navigation = Arc::new(Navigation::default());
    let offset = text.find("age;").expect("age") + 4;
    let at = json!({ "path": user, "text": text, "offset": offset });
    let mut generate = at.clone();
    generate["action"] = json!("getter");
    generate["members"] = json!(["age"]);
    assert_eq!(
        navigation.generate_actions(at.clone()).expect("actions"),
        json!([])
    );
    assert_eq!(
        navigation.generate(generate.clone()).expect("generate"),
        json!({ "reason": "java.generate.not-ready" })
    );

    let (tell, told) = std::sync::mpsc::channel();
    navigation.opened(
        root.clone(),
        Arc::new(Telling(Fake(Mutex::new(model(&main))), tell)),
    );
    told.recv_timeout(Duration::from_secs(10)).expect("made");
    let actions = navigation.generate_actions(at).expect("actions");
    assert_eq!(actions[1]["id"], "getter");
    assert_eq!(actions[1]["title"], "java.generate.getter");
    assert_eq!(actions[1]["members"][0]["label"], "age");
    let generated = navigation.generate(generate).expect("generate");
    let insert = "\n\n    public int getAge() {\n        return age;\n    }";
    assert_eq!(
        generated,
        json!({
            "edits": [{ "start": offset, "end": offset, "text": insert }],
            "cursor": offset + 6,
        })
    );
}

#[test]
fn annotated_types_are_read_for_other_plugins() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().to_path_buf();
    write(
        &root.join("fw/Mark.java"),
        "package fw;\npublic @interface Mark {}\n",
    );
    write(
        &root.join("p/User.java"),
        "package p;\n@fw.Mark class User {}\n",
    );
    write(&root.join("p/Plain.java"), "package p;\nclass Plain {}\n");
    let sources = Arc::new(Fake(Mutex::new(model(&root))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let answer = navigation
        .annotated(
            json!({ "path": root.join("p"), "annotations": ["fw.Mark"] }),
            sources.as_ref(),
        )
        .expect("annotated");
    let names: Vec<&str> = answer["types"]
        .as_array()
        .expect("types")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["p.User"]);
    // The editor's copy of a file counts over the one on disk.
    let edited = navigation
        .annotated(
            json!({ "path": root.join("p/Plain.java"), "annotations": ["fw.Mark"],
                    "text": "package p;\n@fw.Mark class Plain {}\n" }),
            sources.as_ref(),
        )
        .expect("edited");
    assert_eq!(edited["types"].as_array().map(Vec::len), Some(2));
    // Outside every open project there is nothing.
    let outside = navigation
        .annotated(
            json!({ "path": "/elsewhere", "annotations": ["fw.Mark"] }),
            sources.as_ref(),
        )
        .expect("outside");
    assert_eq!(outside["types"], json!([]));
    let named = navigation
        .types(
            json!({ "path": root.join("p"), "names": ["p.Plain", "p.Missing"] }),
            sources.as_ref(),
        )
        .expect("types");
    let names: Vec<&str> = named["types"]
        .as_array()
        .expect("types")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["p.Plain"]);
    assert_eq!(named["types"][0]["direct"], json!(["java.lang.Object"]));
    let packages = navigation
        .packages(json!({ "path": root }), sources.as_ref())
        .expect("packages");
    let own = packages["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .find(|one| one["name"] == "p")
        .expect("p");
    let names: Vec<&str> = own["types"]
        .as_array()
        .expect("types")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["p.Plain", "p.User"]);
}

#[test]
fn renames_are_change_sets_of_the_project() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    let thing = main.join("p/Thing.java");
    write(&user, USER);
    write(
        &thing,
        "package p;\n// A Thing spins.\nclass Thing { void spin() {} }\n",
    );
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let offset = USER.find("Thing").expect("Thing");
    let at = json!({ "path": user, "version": 1, "text": USER, "offset": offset });

    let prepared = navigation
        .prepare_rename(at.clone(), &*sources)
        .expect("prepare");
    assert_eq!(
        prepared,
        json!({ "start": offset, "end": offset + 5, "name": "Thing", "textOccurrences": true })
    );

    let mut asked = at.clone();
    asked["newName"] = json!("Gadget");
    asked["textOccurrences"] = json!(true);
    let set = navigation.rename(asked.clone(), &*sources).expect("rename");
    assert_eq!(set["title"], "java.rename.title");
    assert_eq!(
        set["titleParams"],
        json!({ "from": "Thing", "to": "Gadget" })
    );
    let changes = set["changes"].as_array().expect("changes");
    let summary: Vec<(String, String, usize)> = changes
        .iter()
        .map(|c| {
            let name = PathBuf::from(c["path"].as_str().expect("path"));
            let name = name
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned();
            (
                name,
                c["kind"].as_str().expect("kind").to_string(),
                c["edits"].as_array().map_or(0, Vec::len),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("Thing.java".to_string(), "edit".to_string(), 2),
            ("User.java".to_string(), "edit".to_string(), 1),
            ("Thing.java".to_string(), "move".to_string(), 0),
        ]
    );
    assert_eq!(changes[0]["edits"][0]["category"], "comment");
    assert_eq!(changes[2]["to"], json!(main.join("p").join("Gadget.java")));

    asked["newName"] = json!("class");
    assert_eq!(
        navigation.rename(asked, &*sources).expect("refused"),
        json!({ "problem": "java.rename.invalid-name" })
    );
    let keyword = json!({ "path": user, "version": 1, "text": USER, "offset": USER.find("void").expect("void") });
    assert_eq!(
        navigation
            .prepare_rename(keyword, &*sources)
            .expect("nothing"),
        Value::Null
    );
}

#[test]
fn moves_are_change_sets_of_the_project() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let user = main.join("p/User.java");
    let thing = main.join("p/Thing.java");
    write(&user, USER);
    let thing_text = "package p;\nclass Thing { void spin() {} }\n";
    write(&thing, thing_text);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let at = json!({ "path": thing, "version": 1, "text": thing_text, "offset": thing_text.find("Thing").expect("Thing") });

    let subject = navigation
        .prepare_move(at.clone(), &*sources)
        .expect("prepare");
    assert_eq!(
        subject,
        json!({ "kind": "class", "name": "Thing", "from": "p", "packages": ["p"] })
    );
    let mut asked = at;
    asked["target"] = json!("q");
    let set = navigation.move_to(asked, &*sources).expect("move");
    assert_eq!(set["title"], "java.move.class.title");
    assert_eq!(set["titleParams"], json!({ "name": "Thing", "to": "q" }));
    let kinds: Vec<&str> = set["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .map(|c| c["kind"].as_str().expect("kind"))
        .collect();
    assert_eq!(kinds, ["edit", "edit", "move"]);
    assert_eq!(
        set["changes"][2]["to"],
        json!(main.join("q").join("Thing.java"))
    );
    // Thing is not public: User, left in p, can no longer reach it.
    assert_eq!(set["conflicts"][0]["key"], "java.move.loses-access");
}

#[test]
fn extractions_are_change_sets_of_the_project() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let path = main.join("p/Sum.java");
    let text =
        "package p;\nclass Sum {\n    int twice(int a) {\n        return a * 2 + 1;\n    }\n}\n";
    write(&path, text);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let start = text.find("a * 2").expect("a * 2");
    let at = json!({
        "path": path, "version": 1, "text": text,
        "start": start, "end": start + 5, "kind": "variable",
    });

    let prepared = navigation
        .prepare_extract(at.clone(), &*sources)
        .expect("prepare");
    assert_eq!(
        prepared,
        json!({
            "start": start, "end": start + 5, "type": "int",
            "names": ["number", "value"], "occurrences": 1, "parameters": [],
        })
    );
    let mut asked = at.clone();
    asked["name"] = json!("doubled");
    let set = navigation.extract(asked, &*sources).expect("extract");
    assert_eq!(set["title"], "java.extract.variable.title");
    assert_eq!(set["titleParams"], json!({ "name": "doubled" }));
    let edits: Vec<&str> = set["changes"][0]["edits"]
        .as_array()
        .expect("edits")
        .iter()
        .map(|e| e["text"].as_str().expect("text"))
        .collect();
    assert_eq!(edits, ["int doubled = a * 2;\n        ", "doubled"]);

    let cursor = text.find("2 + 1").expect("2");
    let mut around = at.clone();
    around["start"] = json!(cursor);
    around["end"] = json!(cursor);
    let choices = navigation
        .prepare_extract(around, &*sources)
        .expect("choices");
    assert_eq!(choices["choices"].as_array().map(Vec::len), Some(3));

    let mut method = at.clone();
    method["kind"] = json!("method");
    let prepared = navigation
        .prepare_extract(method.clone(), &*sources)
        .expect("method");
    assert_eq!(prepared["parameters"], json!(["int a"]));
    method["name"] = json!("doubled");
    let set = navigation
        .extract(method, &*sources)
        .expect("extract method");
    assert_eq!(set["title"], "java.extract.method.title");

    let mut unknown = at;
    unknown["kind"] = json!("lambda");
    assert!(navigation.prepare_extract(unknown, &*sources).is_err());
}

#[test]
fn inlines_are_change_sets_of_the_project() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let path = main.join("p/Sum.java");
    let text = "package p;\nclass Sum {\n    int twice(int a) {\n        int b = a + 1;\n        return b * 2;\n    }\n}\n";
    write(&path, text);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let offset = text.find("b * 2").expect("b");
    let at = json!({ "path": path, "version": 1, "text": text, "offset": offset });
    assert_eq!(
        navigation
            .prepare_inline(at.clone(), &*sources)
            .expect("prepare"),
        json!({ "kind": "variable", "name": "b", "occurrences": 1, "here": true })
    );
    let mut asked = at;
    asked["all"] = json!(true);
    let set = navigation.inline(asked, &*sources).expect("inline");
    assert_eq!(set["title"], "java.inline.title");
    assert_eq!(set["titleParams"], json!({ "name": "b" }));
    assert_eq!(set["changes"][0]["edits"].as_array().map(Vec::len), Some(2));
}

#[test]
fn signature_changes_are_change_sets_of_the_project() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let path = main.join("p/Sum.java");
    let text = "package p;\nclass Sum {\n    int add(int a, int b) {\n        return a + b;\n    }\n    int three() {\n        return add(1, 2);\n    }\n}\n";
    write(&path, text);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let offset = text.find("add(int").expect("add");
    let at = json!({ "path": path, "version": 1, "text": text, "offset": offset });
    assert_eq!(
        navigation
            .prepare_signature(at.clone(), &*sources)
            .expect("prepare"),
        json!({
            "name": "add", "returnType": "int", "methods": 1,
            "parameters": [{ "name": "a", "type": "int" }, { "name": "b", "type": "int" }],
        })
    );
    let mut asked = at;
    asked["signature"] = json!({
        "name": "add", "returnType": "int",
        "parameters": [{ "name": "b", "type": "int", "from": 1 }, { "name": "a", "type": "int", "from": 0 }],
    });
    let set = navigation
        .change_signature(asked, &*sources)
        .expect("change");
    assert_eq!(set["title"], "java.signature.title");
    let texts: Vec<&str> = set["changes"][0]["edits"]
        .as_array()
        .expect("edits")
        .iter()
        .map(|e| e["text"].as_str().expect("text"))
        .collect();
    assert_eq!(texts, ["int b, int a", "2, 1"]);
}

#[test]
fn safe_deletes_and_member_moves_are_change_sets_of_the_project() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let base = main.join("p/Base.java");
    let path = main.join("p/Leaf.java");
    let base_text = "package p;\nclass Base {\n}\n";
    let text = "package p;\nclass Leaf extends Base {\n    int unused;\n\n    int one() {\n        return 1;\n    }\n}\n";
    write(&base, base_text);
    write(&path, text);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let offset = text.find("unused").expect("field");
    let at = json!({ "path": path, "version": 1, "text": text, "offset": offset });
    assert_eq!(
        navigation
            .prepare_safe_delete(at.clone(), &*sources)
            .expect("prepare"),
        json!({ "kind": "field", "name": "unused", "usages": 0 })
    );
    let set = navigation.safe_delete(at, &*sources).expect("delete");
    assert_eq!(set["title"], "java.safeDelete.title");
    assert_eq!(set["titleParams"]["name"], "unused");

    let offset = text.find("one()").expect("method");
    let mut at =
        json!({ "path": path, "version": 1, "text": text, "offset": offset, "direction": "up" });
    let prepared = navigation
        .prepare_move_members(at.clone(), &*sources)
        .expect("prepare");
    assert_eq!(prepared["class"], "p.Leaf");
    assert_eq!(
        prepared["targets"],
        json!([{ "class": "p.Base", "interface": false }])
    );
    let id = prepared["members"][1]["id"].clone();
    assert_eq!(prepared["members"][1]["selected"], true);
    at["members"] = json!([id]);
    at["target"] = json!("p.Base");
    let set = navigation.move_members(at, &*sources).expect("move");
    assert_eq!(set["title"], "java.members.up.title");
    assert_eq!(set["titleParams"], json!({ "count": 1, "class": "Base" }));
    assert_eq!(set["changes"].as_array().expect("changes").len(), 2);
}

#[test]
fn quick_fixes_are_listed_and_made_as_change_sets() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let main = root.join("src/main/java");
    let path = main.join("p/Leaf.java");
    let text = "package p;\nclass Leaf {\n}\n";
    write(&path, text);
    let sources = Arc::new(Fake(Mutex::new(model(&main))));
    let navigation = Arc::new(Navigation::default());
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    let mut at = json!({ "path": path, "version": 1, "text": text, "offset": 12 });
    assert_eq!(
        navigation
            .quick_fixes(at.clone(), &*sources)
            .expect("fixes"),
        json!({ "fixes": [] })
    );
    at["fix"] = json!("removeUnusedImports");
    assert_eq!(
        navigation.quick_fix(at, &*sources).expect("fix"),
        json!({ "problem": "java.fix.gone" })
    );
    let outside =
        json!({ "path": dir.path().join("Other.java"), "version": 1, "text": text, "offset": 0 });
    assert_eq!(
        navigation.quick_fixes(outside, &*sources).expect("outside"),
        Value::Null
    );
}

/// Sources whose first model waits, once asked for, until it is told to go on.
struct Slow {
    model: Mutex<Value>,
    asked: std::sync::mpsc::Sender<()>,
    go_on: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    made: std::sync::atomic::AtomicUsize,
}

impl Sources for Slow {
    fn workspace(&self, _root: &Path) -> Result<Value> {
        let answer = self.model.lock().expect("model").clone();
        let first = self.go_on.lock().expect("first").take();
        if let Some(go_on) = first {
            let _ = self.asked.send(());
            let _ = go_on.recv();
        }
        Ok(answer)
    }

    fn jdk(&self, _root: &Path) -> Option<PathBuf> {
        None
    }

    fn made(&self, _root: &Path) {
        self.made.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = self.asked.send(());
    }
}

#[test]
fn a_model_that_changed_while_it_was_made_is_given_up_for_the_next() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path().join("app");
    let (old, new) = (root.join("old"), root.join("new"));
    let thing = "package p;\nclass Thing { void spin() {} }\n";
    write(&old.join("p/Thing.java"), thing);
    write(&new.join("p/Thing.java"), thing);
    let user = new.join("p/User.java");
    write(&user, USER);

    let (asked, was_asked) = std::sync::mpsc::channel();
    let (go_on, wait) = std::sync::mpsc::channel();
    let sources = Arc::new(Slow {
        model: Mutex::new(model(&old)),
        asked,
        go_on: Mutex::new(Some(wait)),
        made: std::sync::atomic::AtomicUsize::new(0),
    });
    let navigation = Arc::new(Navigation::default());
    let patient = Duration::from_secs(30);
    navigation.opened(
        root.clone(),
        Arc::clone(&sources) as Arc<dyn Sources + Send>,
    );
    was_asked.recv_timeout(patient).expect("the first is made");

    // Asked while the first is made: waits, and is answered from the second.
    let question = {
        let (navigation, sources) = (Arc::clone(&navigation), Arc::clone(&sources));
        std::thread::spawn(move || {
            let at = USER.find("Thing").expect("at");
            navigation.places(
                Asked::Declaration,
                json!({ "path": user, "text": USER, "offset": at }),
                sources.as_ref(),
            )
        })
    };
    *sources.model.lock().expect("model") = model(&new);
    navigation.changed(&root, Arc::clone(&sources) as Arc<dyn Sources + Send>);
    was_asked.recv_timeout(patient).expect("the second is made");
    go_on.send(()).expect("go on");
    let answer = question.join().expect("thread").expect("places");
    let path = answer[0]["path"].as_str().expect("path");
    assert!(Path::new(path).starts_with(&new), "{answer}");
    assert_eq!(sources.made.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_library_is_read_once_until_it_changes_or_nobody_has_it() {
    let dir = tempfile::tempdir().expect("dir");
    let jar = dir.path().join("a.jar");
    // Not a jar: it has no classes, and is not tried again either.
    std::fs::write(&jar, "x").expect("write");
    let libraries = super::Libraries::default();
    let reads = || libraries.reads.load(std::sync::atomic::Ordering::SeqCst);
    let jars = [jar.clone(), jar.clone()];
    let held = libraries.classes(None, &jars, &|| true).expect("classes");
    libraries.prune();
    let again = libraries.classes(None, &jars, &|| true).expect("classes");
    assert_eq!(reads(), 1);
    std::fs::write(&jar, "longer").expect("write");
    let changed = libraries.classes(None, &jars, &|| true).expect("classes");
    assert_eq!(reads(), 2);
    drop((held, again, changed));
    libraries.prune();
    assert!(libraries.classes(None, &jars, &|| false).is_none());
    assert!(libraries.classes(None, &jars, &|| true).is_some());
    assert_eq!(reads(), 3);
}
