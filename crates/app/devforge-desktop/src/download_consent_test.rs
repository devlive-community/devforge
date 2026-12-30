use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use devforge_base::{CancellationToken, PluginId, Result};
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};
use devforge_settings::Layer;
use serde_json::{Value, json};

use super::{ASKED, Answer, Component, DownloadConsent};
use crate::sessions::Windows;
use crate::settings::{DOWNLOADS, SettingsService};

const PATIENCE: Duration = Duration::from_secs(20);

struct Fixture {
    consent: Arc<DownloadConsent>,
    settings: Arc<SettingsService>,
    page: Endpoint,
}

fn fixture() -> Fixture {
    let windows: Arc<Windows> = Arc::default();
    let (page, core) = in_proc_pair();
    windows.register("w1", core);
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let consent = Arc::new(DownloadConsent::new(Arc::clone(&settings), windows));
    Fixture {
        consent,
        settings,
        page,
    }
}

fn plugin() -> PluginId {
    PluginId::parse("org.example.python").expect("id")
}

fn component(name: &str, wanted: bool) -> Component {
    Component {
        name: name.into(),
        urls: vec![format!("https://files.example.org/{name}.zip")],
        size: Some(5),
        wanted,
        ..Component::default()
    }
}

impl Fixture {
    fn ask(
        &self,
        components: Vec<Component>,
        cancel: &CancellationToken,
    ) -> Receiver<Result<Vec<bool>>> {
        let (send, receive) = channel();
        let (consent, cancel) = (Arc::clone(&self.consent), cancel.clone());
        std::thread::spawn(move || {
            let _ = send.send(consent.ask(&plugin(), components, &cancel, &|_| {}));
        });
        receive
    }

    /// What the page is told waits now.
    fn told(&self) -> Value {
        let frame = self.page.recv_frame(Some(PATIENCE)).expect("frame");
        let Some(Frame::Text(text)) = frame else {
            panic!("nothing was told");
        };
        match decode(&text).expect("decode") {
            Message::Notification { method, params } => {
                assert_eq!(method, ASKED);
                params
            }
            other => panic!("expected a notification, got {other:?}"),
        }
    }

    fn answer(&self, question: &Value, allowed: &[bool], always: bool) {
        let answer = Answer {
            id: question["id"].as_u64().expect("id"),
            allowed: allowed.to_vec(),
            always,
        };
        self.consent.answer(&answer).expect("answer");
    }
}

fn answered(receive: &Receiver<Result<Vec<bool>>>) -> Result<Vec<bool>> {
    receive.recv_timeout(PATIENCE).expect("an answer in time")
}

#[test]
fn a_download_waits_for_the_user_and_is_asked_about_once() {
    let f = fixture();
    let never = CancellationToken::new();
    let two = || vec![component("server", false), component("extra", false)];
    let first = f.ask(two(), &never);
    let told = f.told();
    assert_eq!(told[0]["plugin"], "org.example.python");
    assert_eq!(told[0]["components"][0]["name"], "server");
    assert_eq!(
        told[0]["components"][0]["from"],
        json!(["files.example.org"])
    );
    // The same asked for elsewhere meanwhile is settled by the one question.
    let second = f.ask(vec![component("server", false)], &never);
    assert!(first.try_recv().is_err());
    f.answer(&told[0], &[true, false], false);
    assert_eq!(answered(&first).expect("first"), [true, false]);
    assert_eq!(answered(&second).expect("second"), [true]);
    assert_eq!(f.told(), json!([]));
    // Neither is asked about again.
    assert_eq!(
        answered(&f.ask(two(), &never)).expect("again"),
        [true, false]
    );
    // A second window's late answer changes nothing.
    f.answer(&told[0], &[false, true], false);
    assert_eq!(
        answered(&f.ask(two(), &never)).expect("again"),
        [true, false]
    );
}

#[test]
fn what_was_declined_is_asked_about_again_when_the_user_wants_it() {
    let f = fixture();
    let never = CancellationToken::new();
    let asked = f.ask(vec![component("debugger", false)], &never);
    f.answer(&f.told()[0], &[false], false);
    assert_eq!(answered(&asked).expect("declined"), [false]);
    assert_eq!(f.told(), json!([]));
    let refused = f
        .consent
        .require(&plugin(), component("debugger", false), &never, &|_| {});
    let error = refused.expect_err("declined");
    assert_eq!(error.code(), "download.declined");

    // Started by the user, and a failed task started again.
    let asked = f.ask(vec![component("debugger", true)], &never);
    f.answer(&f.told()[0], &[false], false);
    assert_eq!(answered(&asked).expect("declined"), [false]);
    assert_eq!(f.told(), json!([]));
    f.consent.ask_again(&plugin());
    let asked = f.ask(vec![component("debugger", false)], &never);
    f.answer(&f.told()[0], &[true], false);
    assert_eq!(answered(&asked).expect("allowed"), [true]);
}

#[test]
fn the_setting_answers_for_the_user() {
    let f = fixture();
    let never = CancellationToken::new();
    let set = |value: &str| {
        let value = Some(json!(value));
        f.settings
            .settings()
            .set(Layer::User, DOWNLOADS, value)
            .expect("set");
    };
    set("never");
    let refused = f
        .consent
        .require(&plugin(), component("a", true), &never, &|_| {});
    assert_eq!(refused.expect_err("never").code(), "download.not-allowed");
    set("ask");
    let asked = f.ask(vec![component("a", true)], &never);
    f.answer(&f.told()[0], &[true], true);
    assert_eq!(answered(&asked).expect("allowed"), [true]);
    assert_eq!(f.settings.settings().get(DOWNLOADS), Some(json!("always")));
    let other = f
        .consent
        .require(&plugin(), component("b", false), &never, &|_| {});
    other.expect("always");
}

#[test]
fn a_cancelled_task_takes_its_question_away() {
    let f = fixture();
    let cancel = CancellationToken::new();
    let asked = f.ask(vec![component("a", false)], &cancel);
    assert_eq!(f.told().as_array().map(Vec::len), Some(1));
    cancel.cancel();
    let error = answered(&asked).expect_err("cancelled");
    assert_eq!(error.code(), "task.cancelled");
    assert_eq!(f.told(), json!([]));
}

#[test]
fn nobody_is_asked_without_a_window() {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let consent =
        DownloadConsent::new(settings, Arc::default()).without_window(Duration::from_millis(50));
    let cancel = CancellationToken::new();
    let refused = consent.require(&plugin(), component("a", true), &cancel, &|_| {});
    assert_eq!(refused.expect_err("no window").code(), "download.unasked");
}
