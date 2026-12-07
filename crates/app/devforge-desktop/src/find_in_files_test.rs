use std::fs;
use std::path::Path;

use devforge_base::CancellationToken;

use super::{FileMatches, FindQuery, MAX_MATCHES, Mask, Matcher, Scope, find, find_in_text};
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
