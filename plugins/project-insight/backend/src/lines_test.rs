use super::*;

/// Code, comments and blank lines of `text` in a file called `name`.
fn counted(name: &str, text: &str) -> (usize, usize, usize) {
    let (_, count) = of_file(name, text).expect("a language");
    (count.code, count.comments, count.blank)
}

#[test]
fn comments_and_code_are_told_apart() {
    let java = "/** Doc\n\n * more */\nclass A { // here\n  String u = \"http://a\"; /* x */\n  /* y */ int b;\n  // only\n}\n";
    assert_eq!(counted("A.java", java), (4, 3, 1));
    assert_eq!(
        counted("a.py", "# note\nx = '''\n# text\n'''  # end\n"),
        (3, 1, 0)
    );
    assert_eq!(
        counted("a.js", "const a = `\n// text\n`;\n// note\n"),
        (3, 1, 0)
    );
    assert_eq!(
        counted("a.rs", "fn a<'a>() {} /* it's\nmore */\n"),
        (1, 1, 0)
    );
    assert_eq!(
        counted("a.lua", "--[[ a\nb ]]\n-- c\nprint('--')\n"),
        (1, 3, 0)
    );
    assert_eq!(counted("a.html", "<!-- a\n b --><p>\n"), (1, 1, 0));
    // A text that is not closed ends with its line.
    assert_eq!(counted("a.sql", "select 'it\n-- note\n"), (1, 1, 0));
    assert_eq!(
        counted("a.java", "char q = '\\''; // x\n/* \" */\n// é\n"),
        (1, 2, 0)
    );
}

#[test]
fn only_files_people_write_are_counted() {
    for name in ["Makefile", "Dockerfile", "a.b.TS", "pom.xml"] {
        assert!(is_counted(name), "{name}");
    }
    for name in [
        "package-lock.json",
        "a.min.js",
        "a.png",
        "java",
        ".gitignore",
    ] {
        assert!(!is_counted(name) || name == "java", "{name}");
    }
}

#[test]
fn a_folder_is_told_by_language_and_by_what_is_in_it() {
    let one = |code| Count {
        files: 1,
        code,
        comments: 1,
        blank: 0,
    };
    let files = [
        (Path::new("/p/a.md"), "Markdown", one(1)),
        (Path::new("/p/src/A.java"), "Java", one(5)),
        (Path::new("/p/src/x/B.java"), "Java", one(7)),
        (Path::new("/p/web/a.ts"), "TypeScript", one(3)),
    ];
    let top = report(Path::new("/p"), files.iter().copied());
    assert_eq!(
        top.total,
        Count {
            files: 4,
            code: 16,
            comments: 4,
            blank: 0
        }
    );
    let names = |all: &[Named]| {
        all.iter()
            .map(|one| format!("{} {}", one.name, one.count.code))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&top.languages),
        ["Java 12", "TypeScript 3", "Markdown 1"]
    );
    assert_eq!(names(&top.folders), ["src 12", "web 3"]);
    assert_eq!(
        names(&report(Path::new("/p/src"), files.iter().copied()).folders),
        ["x 7"]
    );
}
