use std::collections::BTreeMap;

use devforge_plugin_sign::Target;
use semver::Version;
use serde_json::json;

use super::{Channel, Format, choose};

fn target(version: &str, channel: &str, format: &str) -> Target {
    serde_json::from_value(json!({
        "length": 3,
        "hashes": { "sha256": "00" },
        "custom": { "release": { "version": version, "channel": channel, "format": format,
                                 "notes": { "en": format!("Version {version}") } } }
    }))
    .expect("target")
}

fn targets() -> BTreeMap<String, Target> {
    [
        (
            "app/macos-aarch64/1.1.0/DevForge.app.tar.gz",
            target("1.1.0", "stable", "macApp"),
        ),
        (
            "app/macos-aarch64/1.2.0-beta.1/DevForge.app.tar.gz",
            target("1.2.0-beta.1", "beta", "macApp"),
        ),
        (
            "app/macos-aarch64/1.3.0-nightly.5/DevForge.app.tar.gz",
            target("1.3.0-nightly.5", "nightly", "macApp"),
        ),
        (
            "app/linux-x86_64/1.5.0/DevForge.AppImage",
            target("1.5.0", "stable", "appImage"),
        ),
        // A release in the wrong folder, a file that is no release, and a plugin are ignored.
        (
            "app/macos-aarch64/9.0.0/x.tar.gz",
            target("1.9.0", "stable", "macApp"),
        ),
        (
            "app/macos-aarch64/readme.txt",
            target("2.0.0", "stable", "macApp"),
        ),
        (
            "org.example.notes/1.0.0.dfp",
            target("3.0.0", "stable", "macApp"),
        ),
    ]
    .into_iter()
    .map(|(path, target)| (path.to_string(), target))
    .collect()
}

fn version(text: &str) -> Version {
    Version::parse(text).expect("version")
}

#[test]
fn each_channel_gets_the_newest_release_it_accepts() {
    let current = version("1.0.0");
    let pick = |channel| {
        choose(&targets(), channel, &current, "macos-aarch64").map(|r| r.version.to_string())
    };
    assert_eq!(pick(Channel::Stable).as_deref(), Some("1.1.0"));
    assert_eq!(pick(Channel::Beta).as_deref(), Some("1.2.0-beta.1"));
    assert_eq!(pick(Channel::Nightly).as_deref(), Some("1.3.0-nightly.5"));

    let release = choose(&targets(), Channel::Stable, &current, "linux-x86_64").expect("linux");
    assert_eq!(release.format, Format::AppImage);
    assert_eq!(release.file_name(), "DevForge.AppImage");
    assert_eq!(release.notes_in("zh-CN"), Some("Version 1.5.0"));
}

#[test]
fn nothing_newer_means_no_release() {
    assert!(
        choose(
            &targets(),
            Channel::Stable,
            &version("1.1.0"),
            "macos-aarch64"
        )
        .is_none()
    );
    assert!(
        choose(
            &targets(),
            Channel::Nightly,
            &version("2.0.0"),
            "macos-aarch64"
        )
        .is_none()
    );
    assert!(
        choose(
            &targets(),
            Channel::Stable,
            &version("1.0.0"),
            "windows-x86_64"
        )
        .is_none()
    );
}

#[test]
fn channels_parse_and_order() {
    assert_eq!(Channel::parse("beta"), Some(Channel::Beta));
    assert_eq!(Channel::parse("weekly"), None);
    assert!(Channel::Nightly.accepts(Channel::Stable));
    assert!(!Channel::Stable.accepts(Channel::Beta));
}
