use devforge_base::PluginId;

use super::{MemorySecretStore, SecretKey, SecretStore};

fn maven() -> PluginId {
    PluginId::parse("org.devlive.devforge.maven").expect("valid")
}

#[test]
fn stores_and_deletes_secrets_per_plugin() {
    let store = MemorySecretStore::new();
    let key = SecretKey::new(&maven(), "repository:central").expect("key");
    assert_eq!(
        key.account(),
        "org.devlive.devforge.maven/repository:central"
    );
    assert_eq!(store.get(&key).expect("get"), None);
    store.set(&key, "s3cr3t").expect("set");
    assert_eq!(store.get(&key).expect("get").as_deref(), Some("s3cr3t"));

    let other = SecretKey::new(&PluginId::platform(), "repository:central").expect("key");
    assert_eq!(
        store.get(&other).expect("get"),
        None,
        "namespaced by plugin"
    );

    store.delete(&key).expect("delete");
    store.delete(&key).expect("deleting again is fine");
    assert_eq!(store.get(&key).expect("get"), None);
}

#[test]
fn never_prints_values() {
    let store = MemorySecretStore::new();
    let key = SecretKey::new(&maven(), "token").expect("key");
    store.set(&key, "do-not-print").expect("set");
    let debug = format!("{store:?}");
    assert!(debug.contains("maven/token"));
    assert!(!debug.contains("do-not-print"));
}

#[test]
fn rejects_unusable_names() {
    for name in ["", "line\nbreak", &"x".repeat(201)] {
        assert_eq!(
            SecretKey::new(&maven(), name).expect_err(name).code(),
            "secrets.key.invalid"
        );
    }
}
