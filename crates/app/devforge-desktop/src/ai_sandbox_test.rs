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

/// A home folder beside the project with a key, a password file and something harmless.
#[cfg(unix)]
fn home(beside: &Path) -> Places {
    for folder in [".ssh", ".config"] {
        std::fs::create_dir_all(beside.join(folder)).expect("folder");
    }
    for file in [".ssh/id", ".netrc", ".config/plain"] {
        std::fs::write(beside.join(file), "secret\n").expect("file");
    }
    let root = beside.parent().expect("base").join("a \"b\"");
    Places::new(&root, &[], Some(beside))
}

#[cfg(unix)]
#[test]
fn bubblewrap_hides_keys_and_passwords() {
    let (_temp, _root, beside) = project();
    let told = home(&beside).wrapping(Sandbox::Project).join("\n");
    let beside = beside.display().to_string();
    assert!(told.contains(&format!("--tmpfs\n{beside}/.ssh")), "{told}");
    assert!(told.contains(&format!("--ro-bind\n/dev/null\n{beside}/.netrc")));
    assert!(!told.contains("plain") && !told.contains(".aws"));
}

#[cfg(unix)]
#[test]
fn a_project_in_a_folder_of_keys_stays_open() {
    let (_temp, _root, beside) = project();
    let inside = beside.join(".ssh/project");
    std::fs::create_dir_all(&inside).expect("inside");
    assert_eq!(
        Places::new(&inside, &[], Some(&beside)).secret,
        Vec::<PathBuf>::new()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_confined_command_reads_no_keys() {
    let (_temp, root, beside) = project();
    let profile = home(&beside).profile(Sandbox::Project);
    std::os::unix::fs::symlink(beside.join(".ssh"), root.join("link")).expect("link");
    let reads = |path: PathBuf| {
        std::process::Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &profile, "/bin/cat"])
            .arg(path)
            .output()
            .expect("run")
            .status
            .success()
    };
    assert!(reads(beside.join(".config/plain")));
    assert!(!reads(beside.join(".ssh/id")));
    assert!(!reads(beside.join(".netrc")));
    assert!(!reads(root.join("link/id")), "nor through a link");
}

/// On Linux only where `DEVFORGE_TEST_SERVER` names a `devforge-server`, which is to start
/// itself again inside: a test program cannot.
#[cfg(unix)]
#[test]
fn a_command_confined_to_hosts_reaches_them_through_the_proxy() {
    let server = std::env::var("DEVFORGE_TEST_SERVER");
    if cfg!(not(target_os = "macos")) && server.is_err() {
        return;
    }
    let (_temp, root, _beside) = project();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let _ = std::io::Read::read(&mut client, &mut [0; 1024]);
            let _ = std::io::Write::write_all(
                &mut client,
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi",
            );
        }
    });
    let confinement = Confinement {
        level: Sandbox::Hosts,
        hosts: vec!["localhost".into()],
    };
    let run = |line: &str| {
        let (program, mut arguments) = command(&root, line, &confinement).expect("command");
        if let Some(at) = arguments.iter().position(|a| a == crate::ai_bridge::FLAG) {
            arguments[at - 1] = server.clone().expect("server");
        }
        let shown = confined(&program, &arguments).expect("shown");
        assert!(!shown.join(" ").contains("PROXY"), "{shown:?}");
        let output = std::process::Command::new(program)
            .args(&arguments)
            .current_dir(&root)
            .output()
            .expect("run");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    // Through the proxy even for this computer, which it would leave out by itself.
    let ask = |url: &str| run(&format!("curl -s -m 5 --noproxy '' {url}"));
    assert_eq!(ask(&format!("http://localhost:{port}/")), "hi");
    assert!(
        ask("http://192.0.2.1/").contains("192.0.2.1"),
        "refused by the proxy"
    );
    let past = "curl -s -m 5 --noproxy '*' http://192.0.2.1/ || echo $?";
    assert_eq!(run(past).trim(), "7", "not permitted at once");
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
    assert_eq!(
        shown(SEATBELT, "-p profile /usr/bin/env A=b C=d sh -c x=y"),
        Some(words("sh -c x=y"))
    );
    #[cfg(unix)]
    assert_eq!(
        shown(BUBBLEWRAP, "-- app --confined-bridge /tmp/s sh -c x=y"),
        Some(words("sh -c x=y"))
    );
    assert_eq!(shown("sh", "-c x"), None);
}
