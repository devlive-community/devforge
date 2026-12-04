use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::ProjectId;
use devforge_store::rusqlite::params;
use devforge_store::{Store, sql_error};
use devforge_vfs::VfsPath;

use super::WorkspaceCache;
use crate::model::{EntitySource, Module, Project};

fn project() -> Project {
    let mut project = Project::new(
        ProjectId::new(7),
        "shop",
        VfsPath::parse("file:///work/shop").expect("valid"),
    );
    project.modules.insert(
        "shop".into(),
        Arc::new(Module {
            name: "shop".into(),
            source: EntitySource::new("maven"),
            kind: "java".into(),
            content_roots: Vec::new(),
            dependencies: Vec::new(),
            sdk: None,
            properties: BTreeMap::new(),
        }),
    );
    project
}

#[test]
fn saves_loads_and_overwrites_snapshots() {
    let store = Store::in_memory().expect("store");
    let cache = WorkspaceCache::new(&store).expect("cache");
    let mut snapshot = project();
    cache.save(&snapshot).expect("save");
    assert_eq!(
        cache.load(&snapshot.root).expect("load"),
        Some(snapshot.clone())
    );

    snapshot.name = "shop-renamed".into();
    cache.save(&snapshot).expect("overwrite");
    assert_eq!(
        cache
            .load(&snapshot.root)
            .expect("load")
            .expect("present")
            .name,
        "shop-renamed"
    );

    cache.remove(&snapshot.root).expect("remove");
    assert_eq!(cache.load(&snapshot.root).expect("load"), None);
}

#[test]
fn drops_unreadable_or_outdated_snapshots() {
    let store = Store::in_memory().expect("store");
    let cache = WorkspaceCache::new(&store).expect("cache");
    let root = project().root;
    for (format, snapshot) in [(1_i64, "{not json"), (0, "{}")] {
        store
            .with(|conn| {
                conn.execute(
                    "INSERT OR REPLACE INTO workspace_snapshots VALUES (?1, ?2, 0, ?3)",
                    params![root.to_string(), format, snapshot],
                )
                .map_err(|err| sql_error(&err))
            })
            .expect("insert");
        assert_eq!(cache.load(&root).expect("load"), None);
        let remaining: i64 = store
            .with(|conn| {
                conn.query_row("SELECT count(*) FROM workspace_snapshots", [], |row| {
                    row.get(0)
                })
                .map_err(|err| sql_error(&err))
            })
            .expect("count");
        assert_eq!(remaining, 0);
    }
}
