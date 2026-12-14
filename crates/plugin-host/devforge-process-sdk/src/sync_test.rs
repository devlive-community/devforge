use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use devforge_base::Result;
use serde_json::{Value, json};

use super::{PluginMutex, PluginRwLock, Serial, holding};
use crate::context::Cx;
use crate::jsonrpc::{RpcId, RpcMessage};
use crate::pool::Lanes;
use crate::serve::Plugin;
use crate::serve::UiCaller;
use crate::serve::tests::Ide;

#[test]
fn guards_count_while_held_and_survive_a_panic() {
    let state = Arc::new(PluginMutex::new(vec![1]));
    let table = PluginRwLock::new(0);
    assert!(!holding());
    {
        let mut items = state.lock();
        items.push(2);
        assert!(holding());
        let _read = table.read();
        let _again = table.read();
    }
    assert!(!holding());
    *table.write() += 1;
    assert_eq!(*table.read(), 1);
    let poisoned = Arc::clone(&state);
    let broke = std::thread::spawn(move || {
        let _items = poisoned.lock();
        panic!("broken while held");
    })
    .join();
    assert!(broke.is_err());
    assert_eq!(*state.lock(), vec![1, 2]);
    assert!(!holding());
    assert_eq!(table.into_inner(), 1);
}

/// Asks the IDE while holding its lock, which is wrong.
#[derive(Default)]
struct Careless {
    state: PluginMutex<u32>,
}

impl Plugin for Careless {
    fn ui_request(
        &self,
        cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        let mut state = self.state.lock();
        *state += 1;
        if method == "careful" {
            drop(state);
        }
        cx.request("ide/question", Value::Null)
    }
}

#[test]
#[cfg(debug_assertions)]
fn asking_the_ide_while_holding_a_lock_panics_in_debug_builds() {
    let lanes = Lanes {
        threads: 2,
        events_apart: true,
        grow: true,
    };
    let mut ide = Ide::shared(Arc::new(Careless::default()), lanes);
    ide.ui(1, "careless", json!({}));
    let RpcMessage::Response { id, outcome } = ide.next() else {
        panic!("expected the careless call's answer");
    };
    assert_eq!(id, Some(RpcId::Number(1)));
    let error = outcome.expect_err("panicked").into_error();
    assert_eq!(error.code(), "plugin.panicked");
    ide.ui(2, "careful", json!({}));
    let RpcMessage::Request { id, method, .. } = ide.next() else {
        panic!("expected the careful call's question");
    };
    assert_eq!(method, "ide/question");
    ide.send(&RpcMessage::response(id, Ok(json!("fine"))));
    assert_eq!(
        ide.next(),
        RpcMessage::response(RpcId::Number(2), Ok(json!("fine")))
    );
    ide.finish();
}

#[test]
fn work_for_one_key_takes_turns_and_other_keys_go_on() {
    let serial = Serial::<String>::new();
    let (inside, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let start = Arc::new(Barrier::new(4));
    let began = Instant::now();
    // When each finished, by key.
    let finished = Arc::new(Mutex::new(Vec::<(String, Instant)>::new()));
    let workers: Vec<_> = ["a", "a", "a", "b"]
        .into_iter()
        .map(|key| {
            let (serial, start) = (serial.clone(), Arc::clone(&start));
            let (inside, most) = (Arc::clone(&inside), Arc::clone(&most));
            let finished = Arc::clone(&finished);
            std::thread::spawn(move || {
                start.wait();
                serial.run(key.to_string(), || {
                    if key == "a" {
                        let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                        most.fetch_max(now, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(150));
                    if key == "a" {
                        inside.fetch_sub(1, Ordering::SeqCst);
                    }
                });
                let mut finished = finished.lock().expect("finished");
                finished.push((key.to_string(), Instant::now()));
            })
        })
        .collect();
    for worker in workers {
        worker.join().expect("worker");
    }
    // The three "a" took turns; "b" ran beside them.
    assert_eq!(most.load(Ordering::SeqCst), 1);
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(450), "{took:?}");
    // "b" did not wait for them: it was done before the last "a", however slow the machine.
    let finished = finished.lock().expect("finished");
    let done = |wanted: &str| {
        finished
            .iter()
            .filter(|(key, _)| key == wanted)
            .map(|(_, at)| *at)
            .max()
            .expect("finished")
    };
    assert!(done("b") < done("a"), "{finished:?}");
}

#[test]
fn a_turn_can_be_skipped_and_handed_to_another_thread() {
    let serial = Serial::new();
    let turn = serial.try_claim(7).expect("free");
    assert_eq!(*turn.key(), 7);
    assert!(serial.is_busy(&7));
    assert!(serial.try_claim(7).is_none());
    assert!(serial.try_claim(8).is_some());
    std::thread::spawn(move || drop(turn))
        .join()
        .expect("thread");
    assert!(!serial.is_busy(&7));
    assert_eq!(serial.run(7, || "ran"), "ran");
}
