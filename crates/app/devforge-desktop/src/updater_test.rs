use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use devforge_base::{Error, PluginId};
use devforge_plugin_repository::{RepositoryEditor, RepositoryKeys};
use devforge_plugin_sign::KeyPair;
use devforge_updater::{Applied, Installation, current_target};
use semver::Version;
use serde_json::json;

use super::{Source, Status, Updater};
use crate::downloads::Downloads;
use crate::settings::SettingsService;

const DAY: u64 = 86_400_000;

fn keys() -> RepositoryKeys {
    RepositoryKeys {
        root: vec![KeyPair::from_seed(&[21; 32])],
        timestamp: KeyPair::from_seed(&[22; 32]),
        snapshot: KeyPair::from_seed(&[23; 32]),
        targets: KeyPair::from_seed(&[24; 32]),
    }
}

/// A release repository in `dir` offering `releases` (version, channel) as AppImages.
fn repository(dir: &Path, releases: &[(&str, &str)]) -> Source {
    let now = crate::marketplace::now_ms();
    let mut editor = RepositoryEditor::create(dir.to_path_buf(), keys(), now, DAY).expect("create");
    for (version, channel) in releases {
        editor
            .add_target(
                &format!("app/{}/{version}/DevForge.AppImage", current_target()),
                format!("image {version}").as_bytes(),
                json!({ "release": { "version": version, "channel": channel, "format": "appImage",
                                     "notes": { "en": "Faster" } } }),
            )
            .expect("add");
    }
    editor.publish(now).expect("publish");
    Source {
        url: dir.display().to_string(),
        root: std::fs::read(dir.join("1.root.json")).expect("root"),
    }
}

fn updater(source: Option<Source>) -> (Updater, Arc<SettingsService>) {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let updater = Updater::new(
        Arc::new(Downloads::new(Arc::clone(&settings))),
        Arc::clone(&settings),
        source,
    );
    updater.set_current(Version::new(1, 0, 0));
    (updater, settings)
}

#[test]
fn checks_downloads_and_restarts_into_an_update() {
    let dir = tempfile::tempdir().expect("dir");
    let source = repository(
        &dir.path().join("releases"),
        &[("1.1.0", "stable"), ("1.2.0-beta.1", "beta")],
    );
    let (updater, settings) = updater(Some(source));
    let image = dir.path().join("DevForge.AppImage");
    std::fs::write(&image, b"image 1.0.0").expect("installed");
    updater.set_installation(Installation::AppImage(image.clone()));
    updater.set_cache(dir.path().join("cache"));
    let restarted = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&restarted);
    updater.set_restart(Box::new(move |applied| {
        assert_eq!(applied, Applied::Restart);
        seen.store(true, Ordering::Relaxed);
    }));

    let view = updater.check();
    assert!(view.configured && view.supported);
    assert_eq!(view.status, Status::Available);
    assert_eq!(
        view.release
            .as_ref()
            .map(|r| r.version.to_string())
            .as_deref(),
        Some("1.1.0")
    );
    assert!(view.checked_ms.is_some());

    // The beta channel is offered the beta.
    settings
        .set("updates.channel", json!("beta"))
        .expect("channel");
    let view = updater.check();
    assert_eq!(
        view.release
            .as_ref()
            .map(|r| r.version.to_string())
            .as_deref(),
        Some("1.2.0-beta.1")
    );

    assert_eq!(
        updater.restart().expect_err("nothing downloaded").code(),
        "update.not-ready"
    );
    assert_eq!(updater.download().expect("download").status, Status::Ready);
    // Checking again keeps the download.
    assert_eq!(updater.check().status, Status::Ready);
    updater.restart().expect("restart");
    assert!(restarted.load(Ordering::Relaxed));
    assert_eq!(std::fs::read(&image).expect("image"), b"image 1.2.0-beta.1");
}

#[test]
fn says_why_it_cannot_update() {
    let (updater, _settings) = updater(None);
    let view = updater.check();
    assert!(!view.configured);
    assert_eq!(
        view.status,
        Status::Failed {
            error: Error::new("update.not-configured")
        }
    );

    let dir = tempfile::tempdir().expect("dir");
    let (updater, _settings) = updater_with(repository(dir.path(), &[("1.1.0", "stable")]));
    assert_eq!(updater.check().status, Status::Available);
    assert!(
        !updater.view().supported,
        "a build folder does not update itself"
    );
    assert_eq!(
        updater.download().expect_err("unmanaged").code(),
        "update.unsupported"
    );

    let (updater, _settings) = updater_with(repository(&dir.path().join("none"), &[]));
    assert_eq!(updater.check().status, Status::UpToDate);
}

#[test]
fn a_failure_reaches_the_page_with_what_its_message_names() {
    let dir = tempfile::tempdir().expect("dir");
    let mut source = repository(&dir.path().join("releases"), &[("1.1.0", "stable")]);
    // Nothing listens there.
    source.url = "http://127.0.0.1:1/releases".into();
    let (updater, _settings) = updater_with(source);
    let status = json!(updater.check().status);
    assert_eq!(status["kind"], "failed");
    assert_eq!(status["error"]["code"], "download.network", "{status}");
    assert!(status["error"]["params"]["url"].is_string(), "{status}");
}

fn updater_with(source: Source) -> (Updater, Arc<SettingsService>) {
    updater(Some(source))
}
