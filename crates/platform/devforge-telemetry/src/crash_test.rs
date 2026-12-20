use super::{CRASHES, install_panic_hook};
use crate::report::{CrashReport, Meta};
use crate::spool::Spool;

#[test]
fn panics_are_written_down_without_paths() {
    let dir = tempfile::tempdir().expect("dir");
    let spool = Spool::new(dir.path().to_path_buf());
    install_panic_hook(spool.clone(), Meta::current("1.0.0", "en"), || 42);
    let crashed = std::thread::Builder::new()
        .name("crash-test".into())
        .spawn(|| panic!("cannot read /home/someone/acme/notes.txt"))
        .expect("thread")
        .join();
    assert!(crashed.is_err());
    let reports: Vec<CrashReport> = spool
        .pending()
        .into_iter()
        .filter(|(kind, _)| kind == CRASHES)
        .filter_map(|(_, path)| serde_json::from_slice(&std::fs::read(path).ok()?).ok())
        .collect();
    let report = reports
        .iter()
        .find(|r| r.thread == "crash-test")
        .expect("report");
    assert_eq!(report.message, "cannot read <path>");
    assert_eq!(report.meta.version, "1.0.0");
    assert!(
        report
            .location
            .starts_with("crates/platform/devforge-telemetry/src/crash_test.rs:"),
        "{}",
        report.location
    );
    assert!(
        !serde_json::to_string(report)
            .expect("json")
            .contains("someone")
    );
}
