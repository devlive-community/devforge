/// Every problem and message the code names has a text, and every text of a schema's problem
/// is there too.
#[test]
fn every_message_is_translated() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let texts = std::fs::read_to_string(root.join("locales/en.json")).expect("texts");
    let texts: serde_json::Value = serde_json::from_str(&texts).expect("JSON");
    let mut keys = 0;
    for file in [
        "backend/src/parse.rs",
        "backend/src/tree.rs",
        "backend/src/structure.rs",
        "../../crates/lang/devforge-json-schema/src/validate.rs",
    ] {
        let text = std::fs::read_to_string(root.join(file)).expect("source");
        for piece in text.split('"').skip(1).step_by(2) {
            let ours = ["toml.", "json.schema."];
            if ours.iter().any(|start| piece.starts_with(start)) && !piece.contains(' ') {
                assert!(texts[piece].is_string(), "{piece}");
                keys += 1;
            }
        }
    }
    assert!(keys > 40, "{keys}");
}
