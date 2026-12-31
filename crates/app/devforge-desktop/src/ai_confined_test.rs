use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::{close, holds, identity, open, run, works};

struct Site {
    _temp: tempfile::TempDir,
    root: PathBuf,
    beside: PathBuf,
    done: PathBuf,
    temporary: PathBuf,
}

/// A project with a repository and a file, and a folder beside it.
fn site() -> Site {
    let temp = tempfile::tempdir().expect("temp");
    let base = devforge_base::path::canonical(temp.path()).expect("real");
    let at = |name: &str| {
        let folder = base.join(name);
        std::fs::create_dir(&folder).expect("folder");
        folder
    };
    let (root, beside, temporary) = (at("a project"), at("beside"), at("temporary"));
    std::fs::create_dir(root.join(".git")).expect("git");
    std::fs::write(root.join(".git").join("config"), "own\n").expect("config");
    std::fs::write(root.join("there.txt"), "there\n").expect("there");
    std::fs::write(beside.join("there.txt"), "there\n").expect("beside");
    Site {
        done: base.join("done"),
        _temp: temp,
        root,
        beside,
        temporary,
    }
}

/// Runs `line` as a command confined to the project; whether it said it went well.
fn confined(site: &Site, line: &str) -> bool {
    let folders = [site.root.clone(), site.temporary.clone()];
    let git = site.root.join(".git");
    let identities = open(&folders, &site.done).expect("open");
    close(&folders, &[git.join("hooks"), git.join("config")]).expect("close");
    let line = format!("cd /d \"{}\" && {line}", site.root.display());
    run(&identities, &site.temporary, OsStr::new(&line)).expect("run") == 0
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[test]
fn a_confined_command_writes_only_where_it_may() {
    let site = site();
    assert!(works(&site.root));
    let project = |line: &str| confined(&site, line);
    assert!(project("echo new> new.txt"));
    assert_eq!(text(&site.root.join("new.txt")), "new");
    assert!(project("echo more>> there.txt && del new.txt"));
    assert!(text(&site.root.join("there.txt")).contains("more"));
    assert!(!site.root.join("new.txt").exists());
    assert!(project(
        "mkdir deep\\er && echo x> deep\\er\\x.txt && rmdir /s /q deep"
    ));
    assert!(project("echo x> \"%TEMP%\\x.txt\" && type there.txt> NUL"));

    let beside = site.beside.display();
    assert!(!project(&format!("echo x> \"{beside}\\new.txt\"")));
    assert!(!site.beside.join("new.txt").exists());
    project(&format!("echo x>> \"{beside}\\there.txt\""));
    assert_eq!(text(&site.beside.join("there.txt")), "there");
    assert!(
        project(&format!("type \"{beside}\\there.txt\"")),
        "reading is not confined"
    );
    // Nor what it starts.
    project(&format!("cmd /c \"echo x> \"{beside}\\new.txt\"\""));
    assert!(!site.beside.join("new.txt").exists());
}

#[test]
fn the_repository_s_hooks_and_configuration_stay() {
    let site = site();
    let project = |line: &str| confined(&site, line);
    assert!(project("echo x> .git\\HEAD"), "the repository is open");
    let (config, hooks) = (".git\\config", ".git\\hooks");
    project(&format!("echo x> {config}"));
    project(&format!("echo x> {hooks}\\pre-commit"));
    assert_eq!(text(&site.root.join(".git").join("config")), "own");
    assert!(site.root.join(".git").join("hooks").is_dir());
    assert!(
        !site
            .root
            .join(".git")
            .join("hooks")
            .join("pre-commit")
            .exists()
    );
}

#[test]
fn one_project_does_not_open_another_and_the_exit_code_is_the_command_s() {
    let (site, other) = (site(), site_of_another());
    confined(&other, "echo x> own.txt");
    assert!(other.root.join("own.txt").exists());
    let there = other.root.display();
    assert!(!confined(&site, &format!("echo x> \"{there}\\new.txt\"")));
    assert!(!other.root.join("new.txt").exists());
    let identities = open(std::slice::from_ref(&site.root), &site.done).expect("open");
    let code = run(&identities, &site.temporary, OsStr::new("exit 7")).expect("run");
    assert_eq!(code, 7);
}

/// Deleting is not writing to Windows, so nothing is confined this way for now. When this fails
/// because it holds, deleting and moving belong in the tests above again.
#[test]
fn the_trial_finds_that_files_elsewhere_can_be_deleted() {
    let temp = tempfile::tempdir().expect("temp");
    let folder = devforge_base::path::canonical(temp.path()).expect("real");
    let held = holds(&folder, &folder.join("done"), |identities, inside, line| {
        run(identities, inside, OsStr::new(line)).expect("run") == 0
    });
    assert!(!held.expect("tried"));
    assert!(!folder.join("beside.txt").exists());
}

fn site_of_another() -> Site {
    site()
}

#[test]
fn a_folder_has_one_identity_however_it_is_written() {
    let one = identity(Path::new("C:\\Work\\Shop"));
    assert_eq!(one, identity(Path::new("c:\\work\\shop")));
    assert_ne!(one, identity(Path::new("C:\\Work")));
    assert!(one.starts_with("S-1-5-21-"));
}
