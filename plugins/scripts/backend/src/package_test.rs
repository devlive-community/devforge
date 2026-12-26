use super::*;

#[test]
fn scripts_are_read_in_the_order_of_the_file() {
    let text = r#"{
  "name": "test",
  "test": "not a script",
  "scripts": {
    "start": "node test.js",
    "test": "node --test",
    "build:prod": "vite build"
  }
}"#;
    let found: Vec<(String, usize)> = scripts(text)
        .into_iter()
        .map(|entry| (entry.name, entry.line))
        .collect();
    assert_eq!(
        found,
        [
            ("start".to_string(), 4),
            ("test".into(), 5),
            ("build:prod".into(), 6)
        ]
    );
    assert!(scripts("{ \"scripts\": {").is_empty());
}
