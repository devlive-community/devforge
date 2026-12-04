use std::collections::HashMap;

use super::{FileId, PluginId};

#[test]
fn numeric_ids_are_transparent() {
    let id = FileId::new(42);
    assert_eq!(id.raw(), 42);
    assert_eq!(id.index(), 42);
    assert_eq!(format!("{id:?}"), "FileId(42)");
    assert_eq!(serde_json::to_string(&id).expect("serialize"), "42");
    assert_eq!(
        serde_json::from_str::<FileId>("7").expect("deserialize"),
        FileId::new(7)
    );
}

#[test]
fn accepts_reverse_dns_plugin_ids() {
    for id in [
        "org.devlive.devforge.maven",
        "org.devlive.devforge.java-debug",
        "org.devlive.devforge.pack.java",
        "com.example.x2",
    ] {
        assert_eq!(PluginId::parse(id).expect(id).as_str(), id);
    }
    assert_eq!(PluginId::platform().as_str(), PluginId::PLATFORM);
}

#[test]
fn rejects_malformed_plugin_ids() {
    for id in [
        "",
        "maven",
        "Org.devlive.x",
        "org..maven",
        "org.-maven",
        "org.maven_",
        "org.maven.",
    ] {
        let error = PluginId::parse(id).expect_err(id);
        assert_eq!(error.code(), "plugin.id.invalid");
    }
}

#[test]
fn plugin_ids_round_trip_through_serde_and_lookup_by_str() {
    let id = PluginId::parse("org.devlive.devforge.gradle").expect("valid");
    let json = serde_json::to_string(&id).expect("serialize");
    assert_eq!(json, r#""org.devlive.devforge.gradle""#);
    assert_eq!(
        serde_json::from_str::<PluginId>(&json).expect("deserialize"),
        id
    );
    assert!(serde_json::from_str::<PluginId>(r#""Bad Id""#).is_err());

    let mut map = HashMap::new();
    map.insert(id, 1);
    assert_eq!(map.get("org.devlive.devforge.gradle"), Some(&1));
}
