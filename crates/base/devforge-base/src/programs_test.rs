use super::*;

#[cfg(unix)]
#[test]
fn only_the_systems_folders_make_a_short_path() {
    assert!(is_short(None));
    assert!(is_short(Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin"))));
    assert!(!is_short(Some(OsStr::new("/opt/homebrew/bin:/usr/bin"))));
}

#[test]
fn the_answer_is_found_among_what_start_up_files_print() {
    let said = format!("Welcome!\nPATH=/no\n{MARK}\nPATH=/a:/b c\n{MARK}\n");
    assert_eq!(answer(&said), Some("/a:/b c".into()));
    assert_eq!(answer(&format!("{MARK}\nPATH=/a")), None, "not all there");
}

#[cfg(unix)]
#[test]
fn the_shells_folders_come_first_and_none_twice() {
    let path = joined(
        Some(OsStr::new("/home/me/bin:/usr/bin:relative")),
        Some(OsStr::new("/usr/bin:/bin")),
    );
    assert_eq!(
        path,
        "/home/me/bin:/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin"
    );
}

#[cfg(unix)]
#[test]
fn a_shell_says_its_path_and_a_stuck_one_is_given_up() {
    use std::os::unix::fs::PermissionsExt;

    let temp = std::env::temp_dir().join(format!("devforge-shell-{}", std::process::id()));
    std::fs::create_dir_all(&temp).expect("folder");
    let script = |name: &str, text: &str| {
        let file = temp.join(name);
        std::fs::write(&file, text).expect("script");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
        file
    };
    let good = script(
        "good",
        "#!/bin/sh\necho hello\nPATH=/mine/bin:/usr/bin\nexport PATH\neval \"$4\"\n",
    );
    let stuck = script("stuck", "#!/bin/sh\nexec sleep 30\n");
    // Another test starting a process may hold the script open for a moment.
    let said = (0..20).find_map(|_| {
        ask(&good, Duration::from_secs(5)).or_else(|| {
            std::thread::sleep(Duration::from_millis(50));
            None
        })
    });
    assert_eq!(said, Some("/mine/bin:/usr/bin".into()));
    let begun = std::time::Instant::now();
    assert_eq!(ask(&stuck, Duration::from_millis(300)), None);
    assert!(begun.elapsed() < Duration::from_secs(10));
    std::fs::remove_dir_all(&temp).expect("removed");
}

#[test]
fn a_placeholder_is_not_git() {
    let temp = std::env::temp_dir().join(format!("devforge-git-{}", std::process::id()));
    let (first, second) = (temp.join("first"), temp.join("second"));
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    for dir in [&first, &second] {
        std::fs::create_dir_all(dir).expect("folder");
        std::fs::write(dir.join(name), "").expect("git");
    }
    let path = std::env::join_paths([&first, &second]).expect("path");
    assert_eq!(git_on(Some(&path), |_| false), Some(first.join(name)));
    let found = git_on(Some(&path), |program| program.starts_with(&first));
    assert_eq!(found, Some(second.join(name)));
    assert_eq!(git_on(Some(&path), |_| true), None);
    std::fs::remove_dir_all(&temp).expect("removed");
}

#[cfg(target_os = "macos")]
#[test]
fn the_systems_java_placeholder_is_no_java_home() {
    assert!(!is_java_home(Path::new("/usr")));
}

#[test]
fn a_line_reaches_cmd_as_it_is_written() {
    let arguments = cmd_arguments("git commit -m \"a b\"\n\n  echo done\n");
    assert_eq!(
        line_of(OsStr::new("cmd"), &arguments),
        Some("git commit -m \"a b\" & echo done")
    );
    assert_eq!(line_of(OsStr::new("git"), &arguments), None);
    assert_eq!(line_of(OsStr::new("cmd"), &["/C".into()]), None);
    assert!(UTF_8.contains(&format!("\"!{LINE}!\"")));
}
