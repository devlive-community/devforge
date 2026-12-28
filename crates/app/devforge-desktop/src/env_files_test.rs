use std::collections::BTreeMap;

use super::{find, parse, read};

fn parsed(text: &str) -> Result<Vec<(String, String)>, usize> {
    let mut variables = BTreeMap::new();
    let outside = |name: &str| (name == "HOME").then(|| "/home/me".to_string());
    parse(text, &mut variables, &outside).map(|()| variables.into_iter().collect())
}

fn one(text: &str) -> String {
    let mut found = parsed(text).expect(text);
    assert_eq!(found.len(), 1, "{text}");
    found.remove(0).1
}

#[test]
fn values_are_read_as_written_in_quotes_and_without() {
    assert_eq!(one("A=1"), "1");
    assert_eq!(one("export A = two words  # why\r\n"), "two words");
    assert_eq!(one("A=a#b"), "a#b");
    assert_eq!(one("A=#only a comment"), "");
    assert_eq!(one("A="), "");
    assert_eq!(one("A=\"x\\n\\\"y\\\" \\d\" # c"), "x\n\"y\" \\d");
    assert_eq!(one("A='${HOME} \\n'"), "${HOME} \\n");
    assert_eq!(one("A=${HOME}/bin:$PATH${NONE}"), "/home/me/bin:$PATH");
    assert_eq!(one("A=x=y"), "x=y");
    assert_eq!(one("\u{feff}A=\"第一\n第二\"\n"), "第一\n第二");
}

#[test]
fn variables_stand_for_those_above_them() {
    let found = parsed("# port\nPORT=80\n\nURL=http://x:${PORT}/\nPORT=81\n").expect("read");
    let found: Vec<(&str, &str)> = found.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(found, [("PORT", "81"), ("URL", "http://x:80/")]);
}

#[test]
fn what_is_no_variable_is_told_with_its_line() {
    assert_eq!(parsed("A=1\nnothing\n"), Err(2));
    assert_eq!(parsed("A=\"1\n2\"\n=x"), Err(3));
    assert_eq!(parsed("A=\"open\nB=1"), Err(1));
    assert_eq!(parsed("A='1' 2"), Err(1));
}

#[test]
fn later_files_win_and_a_missing_one_is_named() {
    let dir = tempfile::tempdir().expect("temp");
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, text).expect("write");
    };
    write(".env", "A=1\nB=1\n");
    write("web/.env.local", "B=2\nC=${A}\n");
    write("deploy/prod.env", "");
    write("node_modules/x/.env", "");
    write("env.txt", "");
    assert_eq!(
        find(dir.path()),
        [".env", "deploy/prod.env", "web/.env.local"]
    );
    let both = [".env".to_string(), "web/.env.local".to_string()];
    let found = read(dir.path(), &both).expect("read");
    let found: Vec<&str> = found.values().map(String::as_str).collect();
    assert_eq!(found, ["1", "2", "1"]);
    let error = read(dir.path(), &["gone.env".into()]).expect_err("missing");
    assert_eq!(error.code(), "run.env-file.unreadable");
}
