use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use devforge_base::{PluginId, Result};
use devforge_refactor::Files;
use devforge_store::Store;
use serde_json::json;

use super::{AGENTS, ExternalAgents, FileHost, agent_names, inside};
use crate::ai_egress::Egress;
use crate::settings::SettingsService;

#[test]
fn paths_must_stay_inside_the_workspace() {
    // Absolute on every system.
    let at = |path: &str| PathBuf::from(format!("{}{path}", if cfg!(windows) { "C:" } else { "" }));
    let root = at("/work/app");
    assert_eq!(
        inside(&root, &at("/work/app/src/../a.txt")),
        Some((at("/work/app/a.txt"), "a.txt".to_string()))
    );
    assert_eq!(inside(&root, &at("/work/app/../other/a.txt")), None);
    assert_eq!(inside(&root, Path::new("src/a.txt")), None);
    assert_eq!(inside(&root, &at("/work/app")), None);
    assert_eq!(agent_names(&json!({ "b": {}, "a": {} })), ["a", "b"]);
}

struct Disk;

impl Files for Disk {
    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn write(&mut self, path: &Path, text: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("dir");
        }
        std::fs::write(path, text)
            .map_err(|e| devforge_base::Error::new("io").with("reason", e.to_string()))
    }
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        std::fs::rename(from, to)
            .map_err(|e| devforge_base::Error::new("io").with("reason", e.to_string()))
    }
    fn delete(&mut self, path: &Path) -> Result<()> {
        std::fs::remove_file(path)
            .map_err(|e| devforge_base::Error::new("io").with("reason", e.to_string()))
    }
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < until, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_agent_reads_asks_and_writes_through_the_ide() {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let egress = Arc::new(
        Egress::new(
            Arc::clone(&settings),
            Arc::new(Store::in_memory().expect("store")),
        )
        .expect("egress"),
    );
    settings
        .set(
            AGENTS,
            json!({ "fake": {
                "command": std::env::current_exe().expect("exe").to_string_lossy(),
                "args": ["--exact", "acp::tests::fake_agent", "--nocapture", "--test-threads=1"],
                "env": { "DEVFORGE_ACP_FAKE": "1" }
            } }),
        )
        .expect("set");
    let agents = Arc::new(ExternalAgents::new(settings, egress));
    agents.set_files(FileHost {
        read: Box::new(|path| std::fs::read_to_string(path).ok()),
        apply: Box::new(|set| devforge_refactor::apply(&set, &mut Disk)),
        undo: Box::new(|undo| undo.undo(&mut Disk)),
    });
    let root = tempfile::tempdir().expect("root");
    let root = root.path().canonicalize().expect("canonical");
    std::fs::write(root.join("a.txt"), "hello").expect("a");

    assert_eq!(agents.agents().last().expect("agent").id, "fake");
    assert_eq!(
        agents
            .start("none", &root, None)
            .expect_err("unknown")
            .code(),
        "acp.agent-unknown"
    );
    assert_eq!(
        agents.history("fake", &root).expect_err("off").code(),
        "acp.history-off"
    );
    let started = agents.start("fake", &root, None).expect("start");
    assert_eq!(started.agent_info["name"], "fake");
    let live = agents.session(started.session).expect("live");

    // A model that is chosen is used again in the next session.
    assert_eq!(started.models.current.as_deref(), Some("a"));
    let error = agents
        .set_model(started.session, "none")
        .expect_err("unknown");
    assert_eq!(error.code(), "acp.model-unknown");
    agents.set_model(started.session, "b").expect("choose");
    let second = agents.start("fake", &root, None).expect("second");
    assert_eq!(second.models.current.as_deref(), Some("b"));
    agents.stop(second.session);

    agents
        .prompt(started.session, "do it", &[])
        .expect("prompt");
    assert_eq!(
        agents
            .prompt(started.session, "again", &[])
            .expect_err("busy")
            .code(),
        "acp.busy"
    );
    wait("the question", || !super::lock(&live.asking).is_empty());
    let request = super::lock(&live.asking)
        .keys()
        .next()
        .cloned()
        .expect("request");
    agents
        .answer(started.session, &request, Some("allow"))
        .expect("answer");
    wait("the turn to end", || !live.busy.load(Ordering::SeqCst));

    assert_eq!(
        std::fs::read_to_string(root.join("b.txt")).expect("b"),
        "hello!"
    );
    assert!(!root.join(".devforge/ai.toml").exists());
    assert_eq!(agents.undo(started.session).expect("undo"), 1);
    assert!(!root.join("b.txt").exists());
    agents.stop(started.session);
    assert_eq!(
        agents
            .prompt(started.session, "x", &[])
            .expect_err("gone")
            .code(),
        "acp.session-unknown"
    );
}
