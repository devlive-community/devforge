use std::sync::mpsc;
use std::time::Duration;

use notify::event::{EventKind, ModifyKind, RenameMode};

use super::{ChangeCoalescer, ChangeKind, FileWatcher, VfsChangeSet, WatchConfig, translate};
use crate::VfsPath;

fn p(name: &str) -> VfsPath {
    VfsPath::parse(&format!("file:///w/{name}")).expect("valid")
}

#[test]
fn coalesces_to_net_effect() {
    use ChangeKind::{Created, Modified, Removed};
    let mut coalescer = ChangeCoalescer::new();
    coalescer.push(p("new"), Created);
    coalescer.push(p("new"), Modified);
    coalescer.push(p("temp"), Created);
    coalescer.push(p("temp"), Removed);
    coalescer.push(p("edited"), Modified);
    coalescer.push(p("edited"), Modified);
    coalescer.push(p("replaced"), Removed);
    coalescer.push(p("replaced"), Created);
    coalescer.push(p("gone"), Modified);
    coalescer.push(p("gone"), Removed);

    assert_eq!(
        coalescer.flush(),
        VfsChangeSet {
            created: vec![p("new")],
            modified: vec![p("edited"), p("replaced")],
            deleted: vec![p("gone")],
        }
    );
    assert!(coalescer.is_empty());
}

#[test]
fn delivers_debounced_changes_from_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Event paths are canonical (on macOS /var is a symlink to /private/var).
    let root = dir.path().canonicalize().expect("canonical");
    std::fs::create_dir(root.join("target")).expect("mkdir");

    let (sender, receiver) = mpsc::channel();
    let ignored_root = VfsPath::from_local(&root.join("target")).expect("absolute");
    let mut watcher = FileWatcher::new(
        WatchConfig::default(),
        move |path| path.starts_with(&ignored_root),
        move |set| {
            let _ = sender.send(set);
        },
    )
    .expect("watcher");
    watcher.watch(&root).expect("watch");
    std::thread::sleep(Duration::from_millis(200));

    std::fs::write(root.join("Main.java"), "class Main {}").expect("write");
    std::fs::write(root.join("target/Main.class"), "x").expect("write ignored");

    let expected = VfsPath::from_local(&root.join("Main.java")).expect("absolute");
    let mut seen = VfsChangeSet::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if let Ok(set) = receiver.recv_timeout(Duration::from_millis(200)) {
            seen.created.extend(set.created);
            seen.modified.extend(set.modified);
            seen.deleted.extend(set.deleted);
            if seen.created.contains(&expected) || seen.modified.contains(&expected) {
                break;
            }
        }
    }
    assert!(
        seen.created.contains(&expected) || seen.modified.contains(&expected),
        "missing change for Main.java: {seen:?}"
    );
    let all: Vec<_> = seen.created.iter().chain(&seen.modified).collect();
    assert!(
        all.iter().all(|path| !path.path().contains("/target/")),
        "ignored paths leaked: {all:?}"
    );
    drop(watcher);
}

#[test]
fn a_save_tells_of_its_file_alone() {
    let root = std::env::temp_dir();
    let event = notify::Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
        .add_path(root.join(".devforge-save-x1"))
        .add_path(root.join("a.txt"));
    let target = VfsPath::from_local(&root.join("a.txt")).expect("absolute");
    assert_eq!(translate(&event), [(target, ChangeKind::Created)]);
}
