use std::fs;
use std::path::Path;

use devforge_base::CancellationToken;

use devforge_refactor::Operation;

use super::{
    FileMatches, FindQuery, MAX_MATCHES, Mask, Matcher, ReplaceQuery, Scope, find, find_in_text,
    replace_in_text, replacement,
};
use crate::search::index;

fn query(text: &str) -> FindQuery {
    FindQuery {
        query: text.into(),
        ..FindQuery::default()
    }
}

fn project(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("project");
    for (path, bytes) in files {
        let file = root.path().join(path);
        fs::create_dir_all(file.parent().expect("parent")).expect("dir");
        fs::write(file, bytes).expect("write");
    }
    root
}

fn run(
    root: &Path,
    query: &FindQuery,
    open_text: &dyn Fn(&Path) -> Option<String>,
) -> (Vec<FileMatches>, super::Summary) {
    let files = index(root);
    let scope = Scope {
        root,
        files: &files,
        open_text,
    };
    let mut found = Vec::new();
    let summary = find(&scope, query, &CancellationToken::new(), &mut |batch| {
        found.extend(batch);
    })
    .expect("find");
    (found, summary)
}

fn relatives(found: &[FileMatches]) -> Vec<&str> {
    found.iter().map(|f| f.relative.as_str()).collect()
}

#[test]
fn finds_lines_with_utf16_ranges_and_trimmed_previews() {
    let matcher = Matcher::new(&query("user")).expect("matcher");
    let lines = find_in_text(&matcher, "a\r\n    😀 User user\nnone", 100);
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert_eq!(line.line, 1);
    assert_eq!(line.preview, "😀 User user");
    assert_eq!(line.preview_start, 4);
    // The emoji takes two UTF-16 units.
    assert_eq!(line.ranges, vec![[7, 11], [12, 16]]);
}

#[test]
fn honours_case_whole_words_and_regular_expressions() {
    let text = "User users\nuser_id";
    let case = Matcher::new(&FindQuery {
        case_sensitive: true,
        ..query("user")
    })
    .expect("matcher");
    assert_eq!(find_in_text(&case, text, 100)[0].line, 0);
    assert_eq!(find_in_text(&case, text, 100)[0].ranges, vec![[5, 9]]);

    let words = Matcher::new(&FindQuery {
        whole_word: true,
        ..query("user")
    })
    .expect("matcher");
    let lines = find_in_text(&words, text, 100);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].ranges, vec![[0, 4]]);

    let regex = Matcher::new(&FindQuery {
        regex: true,
        ..query(r"user_\w+")
    })
    .expect("matcher");
    assert_eq!(find_in_text(&regex, text, 100)[0].line, 1);

    // Without `regex` the pattern is literal text.
    let literal = Matcher::new(&query("a.c")).expect("matcher");
    assert!(find_in_text(&literal, "abc", 100).is_empty());
}

#[test]
fn an_invalid_pattern_is_an_error_code() {
    let error = Matcher::new(&FindQuery {
        regex: true,
        ..query("(")
    })
    .expect_err("invalid");
    assert_eq!(error.code(), "search.pattern.invalid");
}

#[test]
fn cuts_long_lines_around_the_first_match() {
    let line = format!("{}needle{}", "x".repeat(500), "y".repeat(500));
    let matcher = Matcher::new(&query("needle")).expect("matcher");
    let found = &find_in_text(&matcher, &line, 100)[0];
    assert_eq!(found.preview_start, 460);
    assert_eq!(found.preview.len(), 240);
    assert!(found.preview.contains("needle"));
    assert_eq!(found.ranges, vec![[500, 506]]);
}

#[test]
fn masks_include_and_exclude_names() {
    let mask = Mask::parse("*.java, !*Test.java; pom.?ml");
    assert!(mask.fits("UserService.java"));
    assert!(mask.fits("POM.XML"));
    assert!(!mask.fits("UserServiceTest.java"));
    assert!(!mask.fits("main.rs"));
    assert!(Mask::parse("").fits("anything"));
    assert!(Mask::parse("!*.min.js").fits("app.js"));
}

#[test]
fn searches_project_files_skipping_binary_and_hidden_ones() {
    let root = project(&[
        ("src/Main.java", b"class Main { String user; }"),
        ("src/MainTest.java", b"user"),
        ("README.md", b"No match here"),
        ("logo.png", b"user\0\x89PNG"),
        (".git/config", b"user = me"),
    ]);
    let (found, summary) = run(root.path(), &query("user"), &|_| None);
    assert_eq!(relatives(&found), ["src/Main.java", "src/MainTest.java"]);
    assert_eq!(summary.files, 2);
    assert_eq!(summary.matches, 2);
    assert_eq!(summary.searched, 3);
    assert!(!summary.limited);

    let masked = FindQuery {
        mask: Some("*.java, !*Test.java".into()),
        ..query("user")
    };
    let (found, _) = run(root.path(), &masked, &|_| None);
    assert_eq!(relatives(&found), ["src/Main.java"]);
}

#[test]
fn searches_under_a_folder_only() {
    let root = project(&[
        ("src/a.txt", b"hit"),
        ("srcs/b.txt", b"hit"),
        ("c.txt", b"hit"),
    ]);
    let scoped = FindQuery {
        directory: Some(root.path().join("src").display().to_string()),
        ..query("hit")
    };
    let (found, _) = run(root.path(), &scoped, &|_| None);
    assert_eq!(relatives(&found), ["src/a.txt"]);

    let outside = FindQuery {
        directory: Some("/elsewhere".into()),
        ..query("hit")
    };
    let files = index(root.path());
    let scope = Scope {
        root: root.path(),
        files: &files,
        open_text: &|_| None,
    };
    let error =
        find(&scope, &outside, &CancellationToken::new(), &mut |_| {}).expect_err("outside");
    assert_eq!(error.code(), "search.directory.outside");
}

#[test]
fn only_the_files_and_folders_named_are_searched() {
    let root = project(&[("a.txt", b"hit"), ("ab.txt", b"hit"), ("new/c.txt", b"hit")]);
    let at = |name: &str| root.path().join(name).display().to_string();
    let only = |paths: Vec<String>| {
        let query = FindQuery {
            paths: Some(paths),
            ..query("hit")
        };
        run(root.path(), &query, &|_| None).0
    };
    let found = only(vec![at("a.txt"), at("new"), "/elsewhere/ab.txt".into()]);
    assert_eq!(relatives(&found), ["a.txt", "new/c.txt"]);
    assert!(only(Vec::new()).is_empty());
}

fn replaced(text: &str, find: FindQuery, with: &str) -> String {
    let matcher = Matcher::new(&find).expect("matcher");
    let query = ReplaceQuery {
        find,
        replacement: with.into(),
    };
    let mut new = text.to_string();
    for change in replace_in_text(&matcher, text, &query, 100).iter().rev() {
        assert_eq!(change.old.as_deref(), text.get(change.start..change.end));
        new.replace_range(change.start..change.end, &change.text);
    }
    new
}

#[test]
fn replacements_take_groups_from_an_expression_only() {
    let regex = |text: &str| FindQuery {
        regex: true,
        ..query(text)
    };
    assert_eq!(
        replaced("é a\r\nA", query("a"), "$1\\n"),
        "é $1\\n\r\n$1\\n"
    );
    assert_eq!(
        replaced("get(x)\nget(y)", regex(r"get\((\w)\)"), "$1.$&$$$2"),
        "x.get(x)$$2\ny.get(y)$$2"
    );
    // Digits after a group are its own only when there is such a group.
    assert_eq!(replaced("ab", regex("(a)(b)"), "$12"), "a2");
    assert_eq!(replaced("a", regex("(a)"), r"\t$1\\n"), "\ta\\n");
}

#[test]
fn a_replacement_is_a_change_of_each_file() {
    let root = project(&[("a.txt", b"one two\none"), ("b.txt", b"two")]);
    let files = index(root.path());
    let scope = Scope {
        root: root.path(),
        files: &files,
        open_text: &|_| None,
    };
    let replace = |with: &str| {
        let query = ReplaceQuery {
            find: query("one"),
            replacement: with.into(),
        };
        replacement(&scope, &query, &CancellationToken::new()).expect("replacement")
    };
    let made = replace("1");
    assert!(!made.limited);
    let [change] = made.change_set.changes.as_slice() else {
        panic!("one file: {made:?}");
    };
    assert_eq!(change.path, root.path().join("a.txt"));
    assert!(matches!(&change.operation, Operation::Edit { edits } if edits.len() == 2));
    // What is there already is no change.
    assert!(replace("one").change_set.changes.is_empty());
}

#[test]
fn open_documents_are_searched_as_edited() {
    let root = project(&[("a.txt", b"saved text")]);
    let edited = root.path().join("a.txt");
    let open = move |path: &Path| (path == edited).then(|| "unsaved needle".to_string());
    let (found, _) = run(root.path(), &query("needle"), &open);
    assert_eq!(relatives(&found), ["a.txt"]);
    let (found, _) = run(root.path(), &query("saved text"), &open);
    assert!(found.is_empty());
}

#[test]
fn stops_at_the_match_limit_and_when_cancelled() {
    let line = "x\n".repeat(MAX_MATCHES + 10);
    let root = project(&[("a.txt", line.as_bytes()), ("b.txt", b"x")]);
    let (found, summary) = run(root.path(), &query("x"), &|_| None);
    assert!(summary.limited);
    assert_eq!(summary.matches, MAX_MATCHES);
    assert_eq!(relatives(&found), ["a.txt"]);

    let files = index(root.path());
    let scope = Scope {
        root: root.path(),
        files: &files,
        open_text: &|_| None,
    };
    let token = CancellationToken::new();
    token.cancel();
    let summary = find(&scope, &query("x"), &token, &mut |_| {}).expect("find");
    assert!(summary.cancelled);
    assert_eq!(summary.searched, 0);
}

#[test]
fn an_empty_query_finds_nothing() {
    let root = project(&[("a.txt", b"anything")]);
    let (found, summary) = run(root.path(), &query(""), &|_| None);
    assert!(found.is_empty());
    assert_eq!(summary.searched, 0);
}

mod indexed {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use devforge_base::{CancellationToken, PluginId};

    use super::super::{FindInFiles, FindQuery, Summary};
    use super::{project, query, relatives};
    use crate::documents::Documents;
    use crate::i18n::{PLATFORM, Translations};
    use crate::indexing::{Indexing, State};
    use crate::menus::Menus;
    use crate::search::Search;
    use crate::sessions::{Windows, lock};
    use crate::settings::SettingsService;
    use crate::tasks::Tasks;
    use crate::testing::{FakeShell, projects};

    struct Fixture {
        _project: tempfile::TempDir,
        _store: tempfile::TempDir,
        root: std::path::PathBuf,
        indexing: Arc<Indexing>,
        find: FindInFiles,
    }

    fn fixture() -> Fixture {
        let project = project(&[
            ("a.txt", b"hello world"),
            ("b.txt", b"other text"),
            ("src/c.txt", b"say Hello"),
        ]);
        let store = tempfile::tempdir().expect("store");
        let root = project.path().to_path_buf();
        let shell = Arc::new(FakeShell::default());
        lock(&shell.projects).insert("main".into(), root.clone());
        let documents = Arc::new(Documents::new().expect("documents"));
        let indexing = Indexing::new(
            Arc::clone(&shell) as Arc<dyn crate::projects::Shell>,
            Arc::new(Tasks::new()),
            Arc::new(Windows::default()),
            Arc::clone(&documents),
        );
        indexing.set_root(store.path().to_path_buf());
        indexing.add_indexer(Arc::new(devforge_index::TrigramIndexer));
        let translations = Arc::new(Translations::new(vec!["en-US".into()]).expect("translations"));
        let settings = Arc::new(
            SettingsService::new(&PluginId::parse(PLATFORM).expect("id"), None).expect("settings"),
        );
        let menus = Arc::new(
            Menus::new(
                Arc::clone(&translations),
                Arc::new(projects(&shell)),
                Arc::clone(&documents),
                Arc::default(),
            )
            .expect("menus"),
        );
        let search = Arc::new(Search::new(shell, menus, settings, translations));
        Fixture {
            _project: project,
            _store: store,
            root,
            indexing,
            find: FindInFiles::new(search, documents),
        }
    }

    fn wait_ready(indexing: &Arc<Indexing>) {
        let started = Instant::now();
        loop {
            let status = indexing.status("main").expect("status").expect("a project");
            if status.state == State::Ready && !indexing.is_busy() {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "{status:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn run(find: &FindInFiles, query: &FindQuery) -> (Vec<String>, Summary) {
        let mut found = Vec::new();
        let summary = find
            .run("main", query, &CancellationToken::new(), &mut |batch| {
                found.extend(batch);
            })
            .expect("find");
        let mut names: Vec<String> = relatives(&found).into_iter().map(String::from).collect();
        names.sort();
        (names, summary)
    }

    #[test]
    fn the_trigram_index_narrows_the_files_read() {
        let fixture = fixture();
        let (found, summary) = run(&fixture.find, &query("hello"));
        assert_eq!(found, ["a.txt", "src/c.txt"]);
        assert_eq!(summary.searched, 3, "no indexes: every file is read");

        fixture.find.set_indexing(Arc::clone(&fixture.indexing));
        wait_ready(&fixture.indexing);
        let (found, summary) = run(&fixture.find, &query("hello"));
        assert_eq!(found, ["a.txt", "src/c.txt"], "case is ignored as before");
        assert_eq!(summary.searched, 2, "only the files holding the trigrams");

        let exact = FindQuery {
            case_sensitive: true,
            ..query("Hello")
        };
        let (found, summary) = run(&fixture.find, &exact);
        assert_eq!(found, ["src/c.txt"]);
        assert_eq!(
            summary.searched, 2,
            "the index ignores case, the match does not"
        );

        let regex = FindQuery {
            regex: true,
            ..query("wor(ld|ry)")
        };
        let (found, summary) = run(&fixture.find, &regex);
        assert_eq!(found, ["a.txt"]);
        assert_eq!(summary.searched, 1);

        let (found, summary) = run(&fixture.find, &query("xyz"));
        assert!(found.is_empty());
        assert_eq!(summary.searched, 0);

        let open = FindQuery {
            regex: true,
            ..query("[a-z]+ text")
        };
        let (found, _) = run(&fixture.find, &open);
        assert_eq!(
            found,
            ["b.txt"],
            "a part it cannot pin down still narrows by the rest"
        );

        let short = run(&fixture.find, &query("he")).1;
        assert_eq!(
            short.searched, 3,
            "too short for a trigram: every file is read"
        );
    }

    #[test]
    fn files_the_index_does_not_know_are_read() {
        let fixture = fixture();
        fixture.find.set_indexing(Arc::clone(&fixture.indexing));
        wait_ready(&fixture.indexing);
        std::fs::write(fixture.root.join("new.txt"), "hello again").expect("write");
        let (found, _) = run(&fixture.find, &query("hello"));
        assert!(found.contains(&"new.txt".to_string()), "{found:?}");
    }
}
