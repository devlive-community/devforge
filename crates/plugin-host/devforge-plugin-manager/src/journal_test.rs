use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use devforge_base::PluginId;
use semver::Version;
use serde_json::json;

use super::{Journal, PendingAction, PendingOp, TxState, new_txid};

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn update(name: &str, to: &str) -> PendingAction {
    PendingAction {
        id: id(name),
        op: PendingOp::Update {
            from: Version::new(1, 0, 0),
            to: Version::parse(to).expect("version"),
            staged: PathBuf::from(format!("staging/org.devlive.devforge.{name}@{to}")),
        },
    }
}

fn journal() -> (tempfile::TempDir, Journal) {
    let dir = tempfile::tempdir().expect("tempdir");
    let journal = Journal::new(dir.path().join("plugins/pending-actions.jsonl"));
    (dir, journal)
}

#[test]
fn records_the_design_format() {
    let (_dir, journal) = journal();
    let (tx, superseded) = journal.prepare(update("maven", "1.4.2")).expect("prepare");
    assert!(superseded.is_empty());
    let text = std::fs::read_to_string(journal.path()).expect("read");
    let value: serde_json::Value = serde_json::from_str(text.trim_end()).expect("json");
    assert_eq!(
        value,
        json!({
            "txid": tx.txid,
            "op": "update",
            "id": "org.devlive.devforge.maven",
            "from": "1.0.0",
            "to": "1.4.2",
            "staged": "staging/org.devlive.devforge.maven@1.4.2",
            "state": "prepared",
            "at": tx.at,
        })
    );
    let uninstall = PendingAction {
        id: id("old"),
        op: PendingOp::Uninstall,
    };
    journal.prepare(uninstall.clone()).expect("prepare");
    assert_eq!(journal.transactions().expect("list")[1].action, uninstall);
}

#[test]
fn moves_through_its_states() {
    let (_dir, journal) = journal();
    let (tx, _) = journal.prepare(update("maven", "1.4.2")).expect("prepare");
    assert!(journal.mark(&tx.txid, TxState::Committed).is_err());
    journal.mark(&tx.txid, TxState::Applying).expect("applying");
    // Resuming an interrupted apply is allowed.
    journal.mark(&tx.txid, TxState::Applying).expect("resume");
    assert_eq!(
        journal
            .pending_for(&id("maven"))
            .expect("pending")
            .map(|t| t.state),
        Some(TxState::Applying)
    );
    journal.mark(&tx.txid, TxState::Committed).expect("commit");
    let error = journal
        .mark(&tx.txid, TxState::RolledBack)
        .expect_err("finished");
    assert_eq!(error.code(), "plugin.journal.invalid-transition");
    assert_eq!(
        journal
            .mark("nope", TxState::Applying)
            .expect_err("unknown")
            .code(),
        "plugin.journal.unknown"
    );
    assert!(journal.pending().expect("pending").is_empty());
    // Every step is a line; the latest one counts.
    let lines = std::fs::read_to_string(journal.path())
        .expect("read")
        .lines()
        .count();
    assert_eq!(lines, 4);
}

#[test]
fn the_latest_request_for_a_plugin_wins() {
    let (_dir, journal) = journal();
    let (first, _) = journal.prepare(update("maven", "1.4.2")).expect("first");
    journal
        .prepare(update("spring", "2.0.0"))
        .expect("other plugin");
    let (second, superseded) = journal.prepare(update("maven", "1.5.0")).expect("second");
    assert_eq!(superseded.len(), 1);
    assert_eq!(superseded[0].txid, first.txid);
    assert_eq!(superseded[0].state, TxState::Cancelled);
    let pending: Vec<_> = journal
        .pending()
        .expect("pending")
        .into_iter()
        .map(|tx| tx.txid)
        .collect();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[1], second.txid);

    journal
        .mark(&second.txid, TxState::Applying)
        .expect("applying");
    let busy = journal
        .prepare(PendingAction {
            id: id("maven"),
            op: PendingOp::Uninstall,
        })
        .expect_err("busy");
    assert_eq!(busy.code(), "plugin.journal.busy");
}

#[test]
fn survives_a_torn_last_line_and_reports_corruption() {
    let (_dir, journal) = journal();
    let (tx, _) = journal.prepare(update("maven", "1.4.2")).expect("prepare");
    let mut file = OpenOptions::new()
        .append(true)
        .open(journal.path())
        .expect("open");
    file.write_all(b"{\"txid\":\"01J").expect("torn write");
    drop(file);

    assert_eq!(journal.transactions().expect("read").len(), 1);
    journal
        .mark(&tx.txid, TxState::Applying)
        .expect("append after torn line");
    let text = std::fs::read_to_string(journal.path()).expect("read");
    assert_eq!(text.lines().count(), 2);
    assert!(text.ends_with('\n'));

    std::fs::write(journal.path(), format!("not json\n{}", text)).expect("corrupt");
    let error = journal.transactions().expect_err("corrupt");
    assert_eq!(error.code(), "plugin.journal.corrupt");
}

#[test]
fn compaction_keeps_only_unfinished_work() {
    let (_dir, journal) = journal();
    journal.compact().expect("nothing to compact");
    let (done, _) = journal.prepare(update("maven", "1.4.2")).expect("prepare");
    let (open, _) = journal.prepare(update("spring", "2.0.0")).expect("prepare");
    journal
        .mark(&done.txid, TxState::Applying)
        .expect("applying");
    journal
        .mark(&done.txid, TxState::Committed)
        .expect("commit");
    journal
        .mark(&open.txid, TxState::Applying)
        .expect("applying");

    journal.compact().expect("compact");
    let text = std::fs::read_to_string(journal.path()).expect("read");
    assert_eq!(text.lines().count(), 1);
    let left = journal.transactions().expect("read");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].txid, open.txid);
    assert_eq!(left[0].state, TxState::Applying);

    journal
        .mark(&open.txid, TxState::RolledBack)
        .expect("roll back");
    journal.compact().expect("compact");
    assert!(!journal.path().exists());
}

#[test]
fn txids_are_unique_and_time_ordered() {
    let ids: Vec<String> = (0..1000).map(|_| new_txid()).collect();
    assert!(ids.iter().all(|id| id.len() == 26));
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());
    let first = new_txid();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let later = new_txid();
    assert!(first[..10] < later[..10]);
}
