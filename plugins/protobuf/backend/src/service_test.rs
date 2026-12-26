use super::*;
use crate::project::{Projects, Texts};

const MONEY: &str = "syntax = \"proto3\";\npackage pay.v1;\n// An amount.\n// In cents.\nmessage Money { int64 cents = 1; enum Unit { EUR = 0; } }\n";

struct Asked {
    _dir: tempfile::TempDir,
    world: World,
    offset: usize,
}

/// A project of `money.proto` and a file `text` with the cursor at `|`.
fn asked(text: &str) -> Asked {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(dir.path().join("money.proto"), MONEY).expect("written");
    let offset = text.find('|').expect("a cursor");
    let text = text.replacen('|', "", 1);
    let main = dir.path().join("main.proto");
    let world = Projects::default().world(Some(dir.path()), &main, &text, &Texts::new());
    Asked {
        _dir: dir,
        world,
        offset,
    }
}

fn completed(text: &str) -> Vec<Value> {
    let asked = asked(text);
    complete(&asked.world, asked.offset)
}

fn labels(text: &str) -> Vec<String> {
    let items = completed(text);
    items
        .iter()
        .filter_map(|i| i["label"].as_str().map(Into::into))
        .collect()
}

#[test]
fn a_type_of_another_file_brings_its_import() {
    let items = completed("syntax = \"proto3\";\npackage shop;\n\nmessage A { Mon| }");
    let money = items
        .iter()
        .find(|i| i["label"] == "Money")
        .expect("offered");
    assert_eq!(money["insert"], "pay.v1.Money ");
    assert_eq!(money["edits"][0]["insert"], "\n\nimport \"money.proto\";");
    assert_eq!(money["edits"][0]["start"], 32);
    let items = completed("import \"money.proto\";\npackage pay.v1;\nmessage A { repeated Mon| }");
    let money = items
        .iter()
        .find(|i| i["label"] == "Money")
        .expect("offered");
    assert_eq!(money["insert"], "Money ");
    assert!(money["edits"].is_null());
    assert!(
        !items.iter().any(|i| i["label"] == "message"),
        "a label is followed by a type"
    );
    let time = items
        .iter()
        .find(|i| i["label"] == "Timestamp")
        .expect("offered");
    assert_eq!(time["insert"], "google.protobuf.Timestamp ");
}

#[test]
fn what_is_offered_follows_the_place() {
    assert!(labels("|").contains(&"syntax".to_string()));
    assert_eq!(labels("syntax = |"), ["\"proto3\"", "\"proto2\""]);
    assert_eq!(labels("import \"mon|\";")[0], "money.proto");
    assert_eq!(
        labels("message A { reserved 3; int32 a = 1; oneof x { int32 b = 2; int32 c = | } }"),
        ["4"]
    );
    assert_eq!(labels("enum E { A = | }"), ["0"]);
    assert_eq!(labels("service S { | }"), ["rpc", "option"]);
    assert_eq!(
        labels("message A {}\nservice S { rpc Do(A) | }"),
        ["returns"]
    );
    let taken = labels("message A {}\nenum E { X = 0; }\nservice S { rpc Do(| }");
    assert!(taken.contains(&"A".into()) && taken.contains(&"stream".into()));
    assert!(!taken.contains(&"E".into()) && !taken.contains(&"int32".into()));
    assert!(labels("message A { int32 a = 1 [|]; }").contains(&"json_name".into()));
    assert_eq!(labels("message A { int32 a| }"), [""; 0]);
    assert_eq!(labels("// mes|"), [""; 0]);
}

#[test]
fn a_name_leads_to_its_declaration_over_files() {
    let asked = asked("import \"money.proto\";\nmessage A { pay.v1.Mo|ney.Unit u = 1; }");
    let (proto, span) = definition(&asked.world, asked.offset).expect("declared");
    assert!(proto.path.ends_with("money.proto"));
    assert_eq!(span.of(&proto.text), "Money");
    let (markdown, _) = hover(&asked.world, asked.offset).expect("shown");
    assert!(markdown.contains("message Money {"), "{markdown}");
    assert!(
        markdown.ends_with("`pay.v1.Money`\n\nAn amount.\nIn cents."),
        "{markdown}"
    );
    let asked = super::tests::asked("import \"mo|ney.proto\";");
    let (proto, _) = definition(&asked.world, asked.offset).expect("a file");
    assert!(proto.path.ends_with("money.proto"));
}

#[test]
fn a_message_is_renamed_in_every_file() {
    let asked = asked(
        "import \"money.proto\";\nmessage A { pay.v1.Money.Unit u = 1; pay.v1.Mo|ney m = 2; }",
    );
    let named = prepare_rename(&asked.world, asked.offset);
    assert_eq!(named["name"], "Money");
    let set = rename(&asked.world, asked.offset, "Amount");
    let counts: Vec<usize> = set["changes"]
        .as_array()
        .expect("changes")
        .iter()
        .map(|change| change["edits"].as_array().map_or(0, Vec::len))
        .collect();
    assert_eq!(counts, [2, 1]);
    assert_eq!(set["conflicts"][0]["key"], "rename.generated");
    assert_eq!(
        rename(&asked.world, asked.offset, "a b")["problem"],
        "rename.invalid-name"
    );
}

#[test]
fn a_name_taken_already_is_said() {
    let asked = asked("message A| {}\nmessage B {}");
    let set = rename(&asked.world, asked.offset, "B");
    assert_eq!(set["conflicts"][0]["key"], "rename.exists");
}

#[test]
fn every_place_can_be_asked_about() {
    let text = "syntax = \"proto3\";\nimport \"money.proto\";\nmessage A { map<string, pay.v1.Money> m = 1; }\nservice S { rpc Do(A) returns (stream A) { option deprecated = true; } }|";
    let asked = asked(text);
    for offset in 0..=asked.offset {
        complete(&asked.world, offset);
        hover(&asked.world, offset);
        definition(&asked.world, offset);
        rename(&asked.world, offset, "X");
    }
}
