use std::path::PathBuf;

use serde_json::json;

use super::{Choice, Decision, Mode, decide};
use crate::local::LocalJava;
use crate::runtime::Runtime;

fn local(name: &str) -> LocalJava {
    LocalJava {
        home: PathBuf::from(format!("/jvm/{name}")),
        java: PathBuf::from(format!("/jvm/{name}/bin/java")),
        version: "25.0.4".into(),
        feature: 25,
        product: name.into(),
    }
}

fn own() -> Runtime {
    Runtime {
        name: "jdk-25.0.2+4".into(),
        version: "25.0.2+4".into(),
        home: "/data/runtime/jre".into(),
        java: "/data/runtime/jre/bin/java".into(),
    }
}

fn choice(mode: Mode) -> Choice {
    Choice {
        mode,
        java_home: String::new(),
    }
}

#[test]
fn settings_read_with_defaults() {
    let values = |v: serde_json::Value| v.as_object().cloned().expect("object");
    assert_eq!(Choice::from_settings(&values(json!({}))), Choice::default());
    assert_eq!(
        Choice::from_settings(&values(json!({
            "jvm-bridge.runtime": "local",
            "jvm-bridge.javaHome": " /jvm/graal ",
        }))),
        Choice {
            mode: Mode::Local,
            java_home: "/jvm/graal".into()
        }
    );
    assert_eq!(
        Choice::from_settings(&values(json!({ "jvm-bridge.runtime": "other" }))).mode,
        Mode::Ask
    );
    assert_eq!(Mode::Download.as_str(), "download");
}

#[test]
fn asking_keeps_a_downloaded_runtime_and_otherwise_offers_the_local_one() {
    let found = [local("GraalVM"), local("Temurin")];
    assert_eq!(
        decide(&choice(Mode::Ask), Some(own()), None, &found),
        Decision::Use(own())
    );
    assert_eq!(
        decide(&choice(Mode::Ask), None, None, &found),
        Decision::Ask(local("GraalVM"))
    );
    assert_eq!(
        decide(&choice(Mode::Ask), None, None, &[]),
        Decision::Download
    );
}

#[test]
fn local_uses_the_chosen_java_or_the_newest_and_downloads_without_one() {
    let found = [local("GraalVM"), local("Temurin")];
    assert_eq!(
        decide(
            &choice(Mode::Local),
            Some(own()),
            Some(local("Temurin")),
            &found
        ),
        Decision::Use(local("Temurin").runtime())
    );
    assert_eq!(
        decide(&choice(Mode::Local), None, None, &found),
        Decision::Use(local("GraalVM").runtime())
    );
    assert_eq!(
        decide(&choice(Mode::Local), Some(own()), None, &[]),
        Decision::Use(own())
    );
    assert_eq!(
        decide(&choice(Mode::Local), None, None, &[]),
        Decision::Download
    );
}

#[test]
fn download_ignores_the_machine() {
    let found = [local("GraalVM")];
    assert_eq!(
        decide(&choice(Mode::Download), None, None, &found),
        Decision::Download
    );
    assert_eq!(
        decide(&choice(Mode::Download), Some(own()), None, &found),
        Decision::Use(own())
    );
}
