use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_ext::Scope;
use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use super::{CallKind, MeasuredLoader, PerfRecorder, PerfThresholds};
use crate::lifecycle::{PluginInstance, PluginLoader};
use crate::registry::{Origin, PluginRecord};
use crate::state::PluginState;

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn keeps_histograms_and_slow_calls_per_plugin() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let recorder = PerfRecorder::new(PerfThresholds {
        call: ms(100),
        startup: ms(500),
    })
    .with_listener(move |call| sink.lock().expect("lock").push(call.target.clone()));
    let maven = id("maven");
    for duration in [1, 3, 8, 40, 150] {
        recorder.record(
            &maven,
            CallKind::Command,
            Some("maven.build"),
            ms(duration),
            true,
        );
    }
    recorder.record(&maven, CallKind::Command, Some("maven.fail"), ms(2), false);
    // Startup has its own threshold.
    recorder.record(&maven, CallKind::Load, None, ms(300), true);
    recorder.record(&maven, CallKind::Activate, None, ms(600), true);
    recorder.record(
        &id("lombok"),
        CallKind::Event,
        Some("files.changed"),
        ms(5),
        true,
    );
    recorder.record_memory(&maven, 4096);

    let perf = recorder.plugin(&maven).expect("maven");
    let commands = &perf.calls[&CallKind::Command];
    assert_eq!((commands.count, commands.failures), (6, 1));
    assert_eq!(commands.max, ms(150));
    assert_eq!(commands.last, ms(2));
    assert_eq!(commands.mean(), ms(204) / 6);
    assert_eq!(commands.buckets[..8], [1, 1, 1, 1, 0, 1, 0, 1]);
    assert_eq!(commands.percentile(50), ms(5));
    assert_eq!(commands.percentile(100), ms(150));
    assert_eq!(perf.startup(), ms(900));
    assert_eq!(perf.slow_calls, 2);
    assert_eq!(perf.memory, Some(4096));

    let slow: Vec<(CallKind, Option<String>)> = recorder
        .slow_calls()
        .into_iter()
        .map(|call| (call.kind, call.target))
        .collect();
    assert_eq!(
        slow,
        [
            (CallKind::Command, Some("maven.build".to_string())),
            (CallKind::Activate, None)
        ]
    );
    assert_eq!(
        *seen.lock().expect("lock"),
        [Some("maven.build".to_string()), None]
    );

    let order: Vec<PluginId> = recorder.report().into_iter().map(|p| p.plugin).collect();
    assert_eq!(order, [maven.clone(), id("lombok")]);
    recorder.forget(&maven);
    assert!(recorder.plugin(&maven).is_none());
    assert!(recorder.slow_calls().is_empty());
}

#[test]
fn percentiles_of_an_empty_or_overflowing_histogram() {
    let recorder = PerfRecorder::new(PerfThresholds::default());
    let plugin = id("slow");
    recorder.record(
        &plugin,
        CallKind::Command,
        None,
        Duration::from_secs(9),
        true,
    );
    let stats = recorder.plugin(&plugin).expect("slow").calls[&CallKind::Command].clone();
    assert_eq!(stats.percentile(50), Duration::from_secs(9));
    assert_eq!(*stats.buckets.last().expect("overflow"), 1);
    assert_eq!(super::CallStats::default().percentile(99), Duration::ZERO);
}

/// Sleeps as long as a command's `ms` argument says.
struct Sleeper;

impl PluginInstance for Sleeper {
    fn activate(&self) -> Result<()> {
        Ok(())
    }

    fn handle_command(&self, id: &str, args: &Value) -> Result<Value> {
        std::thread::sleep(ms(args["ms"].as_u64().unwrap_or(0)));
        if id == "x.fail" {
            return Err(Error::new("test.failed"));
        }
        Ok(json!(id))
    }
}

struct SleeperLoader;

impl PluginLoader for SleeperLoader {
    fn load(&self, _record: &PluginRecord, _scope: &Arc<Scope>) -> Result<Arc<dyn PluginInstance>> {
        Ok(Arc::new(Sleeper))
    }
}

fn record(name: &str) -> PluginRecord {
    let manifest = Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"1.0.0\"\nruntime = \"wasm\"\nentry = \"plugin.wasm\"\n"
    ))
    .expect("manifest");
    PluginRecord {
        manifest: Arc::new(manifest),
        location: PathBuf::from("/plugins"),
        origin: Origin::User,
        reasons: BTreeSet::new(),
        state: PluginState::Resolved,
        pinned: false,
        problem: None,
    }
}

#[test]
fn the_measured_loader_times_loading_and_calls() {
    let recorder = Arc::new(PerfRecorder::new(PerfThresholds {
        call: ms(20),
        startup: Duration::from_secs(10),
    }));
    let loader = MeasuredLoader::new(Arc::new(SleeperLoader), Arc::clone(&recorder));
    let instance = loader
        .load(&record("x"), &Scope::root("test"))
        .expect("load");
    instance.activate().expect("activate");
    assert_eq!(
        instance
            .handle_command("x.fast", &json!({ "ms": 0 }))
            .expect("fast"),
        json!("x.fast")
    );
    instance
        .handle_command("x.slow", &json!({ "ms": 40 }))
        .expect("slow");
    instance
        .handle_command("x.fail", &json!({ "ms": 0 }))
        .expect_err("fail");
    let error = instance
        .call_extension("impl", "method", &Value::Null)
        .expect_err("unsupported");
    assert_eq!(error.code(), "plugin.extension.unsupported");

    let perf = recorder.plugin(&id("x")).expect("x");
    let kinds: Vec<CallKind> = perf.calls.keys().copied().collect();
    assert_eq!(
        kinds,
        [
            CallKind::Load,
            CallKind::Activate,
            CallKind::Command,
            CallKind::Extension
        ]
    );
    assert_eq!(perf.calls[&CallKind::Command].count, 3);
    assert_eq!(perf.calls[&CallKind::Command].failures, 1);
    assert!(perf.calls[&CallKind::Command].max >= ms(40));
    let slow = recorder.slow_calls();
    assert_eq!(slow.len(), 1);
    assert_eq!(slow[0].target.as_deref(), Some("x.slow"));
    assert_eq!(slow[0].threshold, ms(20));
}
