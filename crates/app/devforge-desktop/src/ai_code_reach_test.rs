use std::collections::BTreeMap;
use std::path::PathBuf;

use devforge_base::PluginId;
use devforge_protocol::in_proc_pair;
use devforge_refactor::Undo;

use super::*;
use crate::language_servers::{Launch, ServerDef};
use crate::run_configurations::RunTypes;
use crate::testing::{FakeShell, fake_language_server};

struct Fixture {
    dir: tempfile::TempDir,
    documents: Arc<Documents>,
    servers: Arc<LanguageServers>,
    code: Code,
    /// What the weak links lead to.
    _kept: Box<dyn std::any::Any>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert("main".into(), dir.path().to_path_buf());
    let shell: Arc<dyn Shell> = shell;
    let documents = Arc::new(Documents::new().expect("documents"));
    let decorations = Arc::new(Decorations::new());
    let servers = LanguageServers::new(
        Arc::clone(&documents),
        Arc::clone(&decorations),
        Arc::clone(&shell),
    );
    servers.follow(&documents);
    servers.add(ServerDef {
        plugin: PluginId::parse("com.example.sample").expect("id"),
        id: "fake".into(),
        language_id: "plaintext".into(),
        language_ids: BTreeMap::new(),
        extensions: vec![".txt".into()],
        filenames: Vec::new(),
        launch: Launch::Program {
            program: fake_language_server().to_path_buf(),
            args: Vec::new(),
        },
        initialization_options: json!({}),
        plugin_name: "plugin.name".into(),
        logs: Vec::new(),
        shown_as: Default::default(),
    });
    let windows = Arc::new(Windows::default());
    windows.register("main", in_proc_pair().1);
    let executions = Executions::new(
        Arc::new(RunTypes::default()),
        Arc::clone(&shell),
        Arc::clone(&windows),
    );
    let translations = Arc::new(Translations::new(Vec::new()).expect("translations"));
    let (docs, marks) = (Arc::downgrade(&documents), Arc::downgrade(&decorations));
    let ide = Arc::new(Ide {
        symbols: Box::new(|_, _, _| Vec::new()),
        problems: Box::new(move |path| {
            let (id, _, _) = docs.upgrade()?.open_state(path)?;
            let layers = marks.upgrade()?.get(id);
            Some(
                layers
                    .into_iter()
                    .flat_map(|layer| layer.diagnostics)
                    .map(|diagnostic| Problem {
                        line: 1,
                        severity: "warning".into(),
                        message: diagnostic.message,
                        source: None,
                    })
                    .collect(),
            )
        }),
        open_files: Box::new(Vec::new),
        apply: Box::new(|_| Ok(Undo::default())),
    });
    let formatters = Arc::new(Formatters::default());
    let code = Links {
        waited: Arc::default(),
        documents: Arc::downgrade(&documents),
        servers: Arc::downgrade(&servers),
        executions: Arc::downgrade(&executions),
        decorations: Arc::downgrade(&decorations),
        translations: Arc::downgrade(&translations),
        windows: Arc::downgrade(&windows),
        formatters: Arc::downgrade(&formatters),
        shell,
        ide,
    }
    .code(Box::new(|_| Ok(Undo::default())));
    Fixture {
        dir,
        documents,
        servers,
        code,
        _kept: Box::new((executions, decorations, translations, windows, formatters)),
    }
}

impl Fixture {
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).expect("write");
        path
    }

    fn check(&self, file: &Path) -> Option<usize> {
        let token = CancellationToken::new();
        (self.code.check)(self.dir.path(), file, true, &token)
            .expect("checked")
            .map(|problems| problems.len())
    }
}

#[test]
fn a_file_no_editor_shows_is_checked_and_not_left_open() {
    let f = fixture();
    let wrong = f.file("a.txt", "hello TODO\n");
    assert_eq!(f.check(&wrong), Some(1));
    assert!(f.documents.open_state(&wrong).is_none(), "it stays open");
    // As it is now, not as it was.
    std::fs::write(&wrong, "hello TODO TODO\n").expect("write");
    assert_eq!(f.check(&wrong), Some(2));
    // Nothing checks it, which is not the same as no problems.
    assert_eq!(f.check(&f.file("b.other", "TODO\n")), None);
    f.servers.stop_all();
}

#[cfg(unix)]
#[test]
fn a_command_goes_on_in_the_run_window_until_it_is_ended() {
    let f = fixture();
    let root = f.dir.path();
    let token = CancellationToken::new();
    let run = |line: &str, limit: Duration| {
        let start = Start::Command {
            line: line.into(),
            sandbox: devforge_ai::Confinement::default(),
        };
        (f.code.run)(root, &start, limit, &token).expect("run")
    };
    let served = run("echo up; echo bad >&2;\n sleep 60", Duration::from_secs(1));
    assert!(served.running);
    assert_eq!(served.name, "echo up; echo bad >&2; sleep 60");
    assert!(wait(Duration::from_secs(10), &token, || {
        let output = (f.code.report)(root, served.id).expect("report").output;
        output.contains("up\n") && output.contains("bad\n")
    }));
    (f.code.stop)(root, served.id).expect("stop");
    assert!(wait(Duration::from_secs(10), &token, || {
        !(f.code.report)(root, served.id).expect("report").running
    }));
    assert!((f.code.report)(root, served.id).expect("report").stopped);

    let failed = run("exit 4", Duration::from_secs(20));
    assert_eq!((failed.running, failed.exit_code), (false, Some(4)));
}

#[test]
fn a_project_no_window_shows_has_no_answers() {
    let f = fixture();
    let elsewhere = tempfile::tempdir().expect("temp");
    let file = elsewhere.path().join("a.txt");
    std::fs::write(&file, "TODO\n").expect("write");
    let token = CancellationToken::new();
    let error =
        (f.code.ask)(elsewhere.path(), &file, 0, &Question::Usages, &token).expect_err("no window");
    assert_eq!(error.code(), "ai.tool-no-window");
    let checked = (f.code.check)(elsewhere.path(), &file, true, &token).expect("checked");
    assert!(checked.is_none());
}
