use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use devforge_base::{Error, PluginId};
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};
use serde_json::{Value, json};

use super::*;
use crate::testing::FakeShell;

struct Fixture {
    guard: QuitGuard,
    shell: Arc<FakeShell>,
    settings: Arc<SettingsService>,
    page: Endpoint,
    saved: Arc<AtomicUsize>,
    _windows: Arc<Windows>,
}

fn fixture(pending: Pending, save_fails: bool) -> Fixture {
    let shell = Arc::new(FakeShell::default());
    let windows: Arc<Windows> = Arc::default();
    let (page, core) = in_proc_pair();
    windows.register("w1", core);
    let platform = PluginId::parse("org.devlive.devforge.platform").expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let saved = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&saved);
    let guard = QuitGuard::new(
        Arc::clone(&shell) as Arc<dyn crate::projects::Shell>,
        Arc::clone(&windows),
        Arc::clone(&settings),
        move || pending,
        move || {
            if save_fails {
                return Err(Error::new("document.save.failed"));
            }
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(1)
        },
    )
    .with_ack_timeout(Duration::from_millis(100));
    Fixture {
        guard,
        shell,
        settings,
        page,
        saved,
        _windows: windows,
    }
}

fn next(page: &Endpoint) -> Option<(String, Value)> {
    let frame = page.recv_frame(Some(Duration::from_millis(300))).ok()??;
    let Frame::Text(text) = frame else {
        panic!("expected text");
    };
    match decode(&text).expect("decode") {
        Message::Notification { method, params } => Some((method, params)),
        other => panic!("expected a notification, got {other:?}"),
    }
}

fn quit(shell: &FakeShell) -> bool {
    shell.quit.load(Ordering::SeqCst)
}

#[test]
fn quitting_asks_the_window_s_page_first() {
    let f = fixture(
        Pending {
            unsaved: 2,
            tasks: 1,
        },
        false,
    );
    assert!(!f.guard.request("w1"));
    assert_eq!(
        next(&f.page),
        Some((
            REQUESTED.to_string(),
            json!({ "seq": 1, "unsaved": 2, "tasks": 1 })
        ))
    );
    f.guard.ack(1);
    std::thread::sleep(Duration::from_millis(250));
    assert!(
        !quit(&f.shell),
        "an acknowledged question waits for the user"
    );

    f.guard.answer(Answer::default()).expect("answer");
    assert!(quit(&f.shell));
    // Once agreed, the system's own quit that follows passes.
    assert!(f.guard.request("w1"));
    assert_eq!(f.saved.load(Ordering::SeqCst), 0);
}

#[test]
fn a_page_that_does_not_answer_does_not_trap_the_user() {
    let f = fixture(Pending::default(), false);
    assert!(!f.guard.request("w1"));
    std::thread::sleep(Duration::from_millis(400));
    assert!(quit(&f.shell));
}

#[test]
fn without_a_page_to_ask_the_application_quits() {
    let f = fixture(Pending::default(), false);
    assert!(f.guard.request("gone"));
}

#[test]
fn not_asking_again_is_remembered_but_unsaved_changes_are_still_asked_about() {
    let f = fixture(Pending::default(), false);
    f.guard
        .answer(Answer {
            dont_ask_again: true,
            save_all: false,
        })
        .expect("answer");
    assert_eq!(
        f.settings.settings().get(crate::settings::CONFIRM_QUIT),
        Some(Value::Bool(false))
    );

    let quiet = fixture(Pending::default(), false);
    quiet
        .settings
        .set(crate::settings::CONFIRM_QUIT, Value::Bool(false))
        .expect("set");
    assert!(quiet.guard.request("w1"));
    assert_eq!(next(&quiet.page), None);

    let unsaved = fixture(
        Pending {
            unsaved: 1,
            tasks: 0,
        },
        false,
    );
    unsaved
        .settings
        .set(crate::settings::CONFIRM_QUIT, Value::Bool(false))
        .expect("set");
    assert!(!unsaved.guard.request("w1"));
}

#[test]
fn saving_first_quits_only_once_everything_is_saved() {
    let f = fixture(
        Pending {
            unsaved: 1,
            tasks: 0,
        },
        false,
    );
    f.guard
        .answer(Answer {
            dont_ask_again: false,
            save_all: true,
        })
        .expect("answer");
    assert_eq!(f.saved.load(Ordering::SeqCst), 1);
    assert!(quit(&f.shell));

    let failing = fixture(
        Pending {
            unsaved: 1,
            tasks: 0,
        },
        true,
    );
    let error = failing
        .guard
        .answer(Answer {
            dont_ask_again: false,
            save_all: true,
        })
        .expect_err("save fails");
    assert_eq!(error.code(), "document.save.failed");
    assert!(!quit(&failing.shell));
}

#[test]
fn the_quit_action_asks_then_quits() {
    let f = fixture(Pending::default(), false);
    f.guard.quit("gone");
    assert!(quit(&f.shell));
}
