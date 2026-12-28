use std::sync::Mutex;

use serde_json::json;

use super::*;

fn sample() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn def(version: &str) -> CodeBlockDef {
    CodeBlockDef {
        plugin: sample(),
        version: version.into(),
        payload: Payload {
            id: "sample".into(),
            languages: vec!["sample".into()],
            extensions: vec![".sample".into()],
            module: "ui/sample/index.js".into(),
        },
    }
}

#[test]
fn windows_hear_of_blocks_that_come_and_go() {
    let blocks = CodeBlocks::default();
    let heard = Arc::new(Mutex::new(0));
    let count = Arc::clone(&heard);
    blocks.on_change(move || *count.lock().expect("count") += 1);
    blocks.add(def("1.0.0"));
    blocks.add(def("1.0.0"));
    assert_eq!(*heard.lock().expect("count"), 1, "nothing new");
    blocks.add(def("1.1.0"));
    let listed = to_value(&blocks.list()).expect("value");
    assert_eq!(
        listed,
        json!([{
            "plugin": "com.example.sample", "version": "1.1.0", "id": "sample",
            "languages": ["sample"], "extensions": [".sample"], "module": "ui/sample/index.js",
        }])
    );
    blocks.remove_plugin(&sample());
    blocks.remove_plugin(&sample());
    assert_eq!(*heard.lock().expect("count"), 3);
}
