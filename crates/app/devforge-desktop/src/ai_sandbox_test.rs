use super::*;

/// A project with a repository, and a folder beside it. Commands are not confined on Windows,
/// which has no such names either.
#[cfg(unix)]
fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().expect("temp");
    let base = std::fs::canonicalize(temp.path()).expect("real");
    let (root, beside) = (base.join("a \"b\""), base.join("beside"));
    for folder in [".git/hooks", ".git/objects"] {
        std::fs::create_dir_all(root.join(folder)).expect("git");
    }
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").expect("head");
    std::fs::write(root.join(".git/config"), "").expect("config");
    std::fs::create_dir(&beside).expect("beside");
    (temp, root, beside)
}

#[cfg(unix)]
#[test]
fn a_worktree_reaches_its_repository_only_when_that_knows_it() {
    let (_temp, root, beside) = project();
    let own = root.join(".git/worktrees/w");
    std::fs::create_dir_all(&own).expect("own");
    std::fs::write(beside.join(".git"), format!("gitdir: {}\n", own.display())).expect("link");
    assert_eq!(repository_of(&beside), None);
    let back = beside.join(".git").display().to_string();
    std::fs::write(own.join("gitdir"), back).expect("back");
    let places = Places::new(&beside, &[], None);
    assert_eq!(places.writable, [beside, root.join(".git")]);
    assert!(places.kept.contains(&root.join(".git/hooks")));
}

#[cfg(unix)]
#[test]
fn bubblewrap_opens_the_project_and_keeps_the_hooks() {
    let (_temp, root, _beside) = project();
    let places = Places::new(&root, &[], None);
    let told = places.wrapping(Sandbox::Offline).join("\n");
    let at = |piece: String| {
        told.find(&piece)
            .unwrap_or_else(|| panic!("{piece}: {told}"))
    };
    let root = root.display().to_string();
    let open = at(format!("--bind\n{root}\n{root}"));
    let kept = at(format!("--ro-bind\n{root}/.git/hooks"));
    assert!(at("--ro-bind\n/\n/".into()) < open && open < kept);
    assert!(told.ends_with("--unshare-net\n--"));
    let open = places.wrapping(Sandbox::Project).join("\n");
    assert!(!open.contains("--unshare-net"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_confined_command_writes_only_where_it_may() {
    use std::process::Command;

    let (_temp, root, beside) = project();
    let places = Places::new(&root, &[], None);
    let run = |sandbox: Sandbox, line: &str| {
        let output = Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &places.profile(sandbox), "sh", "-c", line])
            .current_dir(&root)
            .output()
            .expect("run");
        output.status.success()
    };
    let at = |path: &str| format!("'{}'", beside.join(path).display());
    let project = |line: &str| run(Sandbox::Project, line);
    assert!(project(
        "echo a > a.txt && mkdir -p b/c && mv a.txt b/ && rm -r b"
    ));
    assert!(project("echo x > /dev/null 2>&1 && cat .git/config"));
    assert!(project("echo x > .git/index"), "git itself still works");
    assert!(!project(&format!("echo a > {}", at("a.txt"))));
    assert!(!project(&format!("ln -s {} out && echo a > out/a", at(""))));
    assert!(!project("echo a > .git/hooks/pre-commit"));
    assert!(!project("echo a >> .git/config"));
    assert!(!project("mv .git other"));
    assert_eq!(std::fs::read_dir(&beside).expect("beside").count(), 0);

    // This computer stays in reach, others do not.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    assert!(run(Sandbox::Offline, &format!("nc -z 127.0.0.1 {port}")));
    // Refused at once: nothing is sent to that address, which is one for examples.
    let refused = "nc -v -z -G 1 192.0.2.1 80 2>&1 | grep -q 'not permitted'";
    assert!(run(Sandbox::Offline, refused));
}

#[test]
fn a_console_shows_the_command_without_what_confines_it() {
    let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
    let shown = |program, arguments: &str| confined(program, &words(arguments)).map(<[_]>::to_vec);
    assert_eq!(
        shown(SEATBELT, "-p profile sh -c x"),
        Some(words("sh -c x"))
    );
    assert_eq!(
        shown(BUBBLEWRAP, "--dev /dev -- sh -c x"),
        Some(words("sh -c x"))
    );
    assert_eq!(shown("sh", "-c x"), None);
}
