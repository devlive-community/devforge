use std::sync::{Arc, Mutex};

use devforge_base::{PluginId, Result};
use devforge_store::Store;
use devforge_telemetry::{CRASHES, Spool, Upload, UsageReport};

use super::Telemetry;
use crate::settings::SettingsService;

#[derive(Default)]
struct Sent(Mutex<Vec<(String, Vec<u8>)>>);

impl Upload for Sent {
    fn send(&self, kind: &str, body: &[u8]) -> Result<()> {
        self.0
            .lock()
            .expect("lock")
            .push((kind.to_string(), body.to_vec()));
        Ok(())
    }
}

fn store() -> Arc<Store> {
    Arc::new(Store::in_memory().expect("store"))
}

fn settings() -> Arc<SettingsService> {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    Arc::new(SettingsService::new(&platform, None).expect("settings"))
}

#[test]
fn records_and_sends_only_what_the_user_agreed_to() {
    let dir = tempfile::tempdir().expect("dir");
    let sent = Arc::new(Sent::default());
    let store = store();
    let telemetry = Telemetry::new(
        settings(),
        Arc::clone(&store),
        Some(Arc::clone(&sent) as Arc<dyn Upload>),
    )
    .expect("telemetry");
    // Not the real directory: the panic hook it installs writes here during this test run.
    telemetry.set_dir(dir.path().to_path_buf());

    let view = telemetry.view();
    assert!(view.configured && !view.asked && !view.usage && !view.crashes);
    assert!(telemetry.claim(), "the first page asks");
    assert!(!telemetry.claim(), "and only the first");
    telemetry.recorder().count("command.platform.settings.open");
    telemetry.flush(true);
    assert_eq!(
        telemetry.send().expect("send"),
        0,
        "nothing is recorded before agreeing"
    );

    let view = telemetry.answer(true, false).expect("answer");
    assert!(view.asked && view.usage && !view.crashes);
    telemetry.recorder().count("command.platform.settings.open");
    telemetry.recorder().time("startup.plugins", 120);
    let preview = telemetry.preview();
    assert_eq!(preview.counters["command.platform.settings.open"], 1);
    assert_eq!(preview.installation.len(), 32);
    let installation = preview.installation.clone();

    // A crash report not agreed to is dropped, the usage report sent.
    let spool = Spool::new(dir.path().join("spool"));
    spool.put(CRASHES, b"{}", 1).expect("crash");
    telemetry.flush(true);
    assert_eq!(telemetry.send().expect("send"), 1);
    let sent_now = sent.0.lock().expect("lock").clone();
    assert_eq!(sent_now.len(), 1);
    assert_eq!(sent_now[0].0, "usage");
    let report: UsageReport = serde_json::from_slice(&sent_now[0].1).expect("report");
    assert_eq!(report.installation, installation);
    assert_eq!(report.histograms["startup.plugins"].iter().sum::<u64>(), 1);
    assert!(spool.pending().is_empty());

    // Turning usage off forgets it, and a new id is used when it comes back on.
    telemetry.recorder().count("command.platform.settings.open");
    telemetry.answer(false, false).expect("off");
    assert!(telemetry.preview().counters.is_empty());
    telemetry.answer(true, true).expect("on again");
    assert_ne!(telemetry.preview().installation, installation);

    // Asked once means asked for good.
    let again = Telemetry::new(settings(), store, Some(sent as Arc<dyn Upload>)).expect("again");
    again.set_dir(dir.path().to_path_buf());
    assert!(again.view().asked);
    assert!(!again.claim());
}

#[test]
fn a_build_without_a_service_collects_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let telemetry = Telemetry::new(settings(), store(), None).expect("telemetry");
    telemetry.set_dir(dir.path().to_path_buf());
    assert!(!telemetry.claim());
    assert!(!telemetry.view().configured);
    telemetry.recorder().count("command.platform.settings.open");
    assert!(telemetry.preview().counters.is_empty());
}
