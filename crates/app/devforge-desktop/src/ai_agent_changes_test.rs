use std::collections::BTreeMap;
use std::sync::Mutex;

use devforge_refactor::Files;

use super::*;

#[derive(Default)]
struct Memory(Mutex<BTreeMap<PathBuf, String>>);

impl Memory {
    fn of(files: &[(&str, &str)]) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| (PathBuf::from(path), (*text).to_string()));
        Self(Mutex::new(files.collect()))
    }

    fn get(&self, path: &Path) -> Option<String> {
        self.0.lock().expect("files").get(path).cloned()
    }
}

struct Write<'a>(&'a Memory);

impl Files for Write<'_> {
    fn read(&self, path: &Path) -> Option<String> {
        self.0.get(path)
    }

    fn write(&mut self, path: &Path, text: &str) -> Result<()> {
        let mut files = self.0.0.lock().expect("files");
        files.insert(path.into(), text.into());
        Ok(())
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        let mut files = self.0.0.lock().expect("files");
        let text = files.remove(from).expect("a file");
        files.insert(to.into(), text);
        Ok(())
    }

    fn delete(&mut self, path: &Path) -> Result<()> {
        self.0.0.lock().expect("files").remove(path);
        Ok(())
    }
}

struct Setup {
    changes: AgentChanges,
    files: Memory,
}

const ROOT: &str = "/p";

fn setup(files: &[(&str, &str)]) -> Setup {
    let store = Arc::new(Store::in_memory().expect("store"));
    let sql = "CREATE TABLE ai_agent_session (id INTEGER PRIMARY KEY);
               INSERT INTO ai_agent_session (id) VALUES (7);";
    store
        .with(|db| {
            db.execute_batch(sql).map_err(|e| sql_error(&e))?;
            db.execute_batch(AgentChanges::TABLE)
                .map_err(|e| sql_error(&e))
        })
        .expect("tables");
    Setup {
        changes: AgentChanges::new(store),
        files: Memory::of(files),
    }
}

impl Setup {
    fn step(&self, path: &str, operation: Operation) -> Undo {
        let set = ChangeSet {
            changes: vec![FileChange {
                id: String::new(),
                path: path.into(),
                operation,
            }],
            ..ChangeSet::default()
        };
        self.apply(&set)
    }

    fn apply(&self, set: &ChangeSet) -> Undo {
        devforge_refactor::apply(set, &mut Write(&self.files)).expect("applied")
    }

    fn agent(&self, path: &str, operation: Operation) -> Undo {
        let undo = self.step(path, operation);
        self.changes
            .record(Path::new(ROOT), 7, &undo)
            .expect("record");
        undo
    }

    fn edit(&self, path: &str, to: &str) -> Undo {
        let now = self.files.get(Path::new(path)).expect("text");
        let edits = vec![replacement(&now, to)];
        self.agent(path, Operation::Edit { edits })
    }

    fn listed(&self) -> Vec<(String, &'static str)> {
        self.changes
            .list(Path::new(ROOT), &|path| self.files.get(path))
            .expect("list")
            .into_iter()
            .map(|f| (f.path.display().to_string(), f.status))
            .collect()
    }

    fn base(&self, path: &str) -> Option<String> {
        let base = self.changes.base(Path::new(path)).expect("base");
        base.map(|base| base.text)
    }

    fn put_back(&self, path: &str) {
        let set = self
            .changes
            .restoring(Path::new(path), &|path| self.files.get(path))
            .expect("restoring");
        if let Some((_, set)) = set {
            self.apply(&set);
        }
    }
}

#[test]
fn the_first_text_is_kept_through_later_changes_and_moves() {
    let s = setup(&[("/p/a", "one\ntwo\n")]);
    s.edit("/p/a", "ONE\ntwo\n");
    s.edit("/p/a", "ONE\nTWO\n");
    assert_eq!(s.base("/p/a").as_deref(), Some("one\ntwo\n"));
    let to = PathBuf::from("/p/b");
    let undo = s.agent("/p/a", Operation::Move { to });
    assert_eq!(s.listed(), [("/p/b".into(), "modified")]);
    assert_eq!(s.base("/p/b").as_deref(), Some("one\ntwo\n"));
    undo.undo(&mut Write(&s.files)).expect("undo");
    s.changes
        .taken_back(Path::new(ROOT), &undo)
        .expect("taken back");
    assert_eq!(s.listed(), [("/p/a".into(), "modified")]);
}

#[test]
fn accepting_takes_a_part_or_everything() {
    let s = setup(&[("/p/a", "one\ntwo\n")]);
    s.edit("/p/a", "ONE\nTWO\n");
    let read = |path: &Path| s.files.get(path);
    let accept = |base: Option<&str>| {
        s.changes
            .accept(Path::new("/p/a"), base.map(String::from), &read)
            .expect("accept");
    };
    accept(Some("ONE\ntwo\n"));
    assert_eq!(s.base("/p/a").as_deref(), Some("ONE\ntwo\n"));
    // The rest: nothing differs any more, however its lines end.
    accept(Some("ONE\r\nTWO\r\n"));
    assert_eq!(s.base("/p/a"), None);
    s.edit("/p/a", "three\n");
    accept(None);
    assert!(s.listed().is_empty());
}

#[test]
fn files_are_put_back_as_they_were() {
    let s = setup(&[("/p/a", "é one\n"), ("/p/gone", "text\n")]);
    s.edit("/p/a", "è two\n");
    let text = "new\n".to_string();
    s.agent("/p/new", Operation::Create { text });
    s.agent("/p/gone", Operation::Delete);
    assert_eq!(
        s.listed(),
        [
            ("/p/a".into(), "modified"),
            ("/p/gone".into(), "deleted"),
            ("/p/new".into(), "added")
        ]
    );
    for path in ["/p/a", "/p/gone", "/p/new"] {
        s.put_back(path);
    }
    assert_eq!(s.files.get(Path::new("/p/a")).as_deref(), Some("é one\n"));
    assert_eq!(s.files.get(Path::new("/p/gone")).as_deref(), Some("text\n"));
    assert_eq!(s.files.get(Path::new("/p/new")), None);
    assert!(s.listed().is_empty());
}

#[test]
fn a_file_made_and_deleted_again_is_not_listed() {
    let s = setup(&[]);
    let text = "new\n".to_string();
    s.agent("/p/new", Operation::Create { text });
    s.agent("/p/new", Operation::Delete);
    assert!(s.listed().is_empty());
}

#[test]
fn files_put_back_are_told_once() {
    let s = setup(&[]);
    for file in ["a", "b", "a"] {
        s.changes.note_put_back(7, file).expect("note");
    }
    assert_eq!(s.changes.take_put_back(7).expect("take"), ["a", "b"]);
    assert!(s.changes.take_put_back(7).expect("again").is_empty());
}
