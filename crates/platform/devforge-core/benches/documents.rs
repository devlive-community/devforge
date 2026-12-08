//! Editing an open document through the document manager: what a keystroke costs once the
//! core versions it, records undo and tells subscribers. Budgets are in `perf-budgets.toml`;
//! run with `cargo xtask bench`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use devforge_core::{DOCUMENT_CHANGED, DocumentManager, EditOrigin};
use devforge_ext::{MessageBus, Scope};
use devforge_text::{TextEdit, TextRange, TextSize};
use devforge_vfs::{Vfs, VfsPath};

const LINES: usize = 100_000;

fn corpus(lines: usize) -> String {
    let mut text = String::with_capacity(lines * 40);
    for i in 0..lines {
        text.push_str(&format!("    int value{i} = compute(\"文本\", {i});\n"));
    }
    text
}

fn documents(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Large.java");
    let text = corpus(LINES);
    std::fs::write(&file, &text).expect("write");
    let bus = MessageBus::new("bench");
    let scope = Scope::root("bench");
    // The desktop core always listens for changes.
    bus.subscribe(&DOCUMENT_CHANGED, &scope, |change| {
        black_box(change.version);
    })
    .expect("subscribe");
    let manager = DocumentManager::new(Arc::new(Vfs::new()), bus);
    let path = VfsPath::from_local(&file).expect("absolute");
    let id = manager.open(&path, "utf-8").expect("open").id;
    let at = TextSize::new(u32::try_from(text.len() / 2).expect("small"));
    let mut group = c.benchmark_group("document");

    group.bench_function("type_char_100k_lines", |b| {
        b.iter(|| {
            manager
                .edit(
                    id,
                    None,
                    vec![TextEdit::insert(at, "x")],
                    EditOrigin::User,
                    Some("typing"),
                )
                .expect("type");
            manager
                .edit(
                    id,
                    None,
                    vec![TextEdit::delete(TextRange::at(at, TextSize::new(1)))],
                    EditOrigin::User,
                    Some("typing"),
                )
                .expect("erase");
        });
    });

    group.bench_function("undo_redo_100k_lines", |b| {
        manager
            .edit(
                id,
                None,
                vec![TextEdit::insert(at, "renamed")],
                EditOrigin::User,
                None,
            )
            .expect("edit");
        b.iter(|| {
            manager.undo(id).expect("undo");
            manager.redo(id).expect("redo");
        });
    });

    group.finish();
}

criterion_group!(benches, documents);
criterion_main!(benches);
