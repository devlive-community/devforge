use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::terminals::Terminals;

/// What `shell` writes when `typed` line by line, each once the prompt before is there, with the
/// files of `home`. `None` without that shell here.
fn session(shell: &str, home: &Path, typed: &[&str]) -> Option<String> {
    let program = ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"]
        .iter()
        .map(|folder| Path::new(folder).join(shell))
        .find(|path| path.is_file())?;
    let command = ShellCommand {
        program: program.to_string_lossy().into_owned(),
        args: vec!["-l".into()],
        env: vec![("HOME".into(), home.to_string_lossy().into_owned())],
    };
    let output = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&output);
    let terminals = Terminals::with_emit(
        command,
        Arc::new(move |_, topic, data| {
            if topic == "output" {
                let bytes = STANDARD.decode(data["data"].as_str().unwrap_or(""));
                sink.lock().expect("output").extend(bytes.expect("base64"));
            }
        }),
    );
    let scripts = home.join("scripts");
    let id = terminals
        .create("w", Some(home.to_path_buf()), 80, 24, Some(&scripts))
        .expect("create")
        .id;
    let text = || String::from_utf8_lossy(&output.lock().expect("output")).into_owned();
    let prompts = |count: usize| {
        let end = Instant::now() + Duration::from_secs(20);
        while text().matches("\x1b]133;A\x07").count() < count {
            assert!(Instant::now() < end, "{shell}: {:?}", text());
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    prompts(1);
    for (i, line) in typed.iter().enumerate() {
        terminals
            .write("w", id, &format!("{line}\n"))
            .expect("write");
        prompts(i + 2);
    }
    Some(text())
}

fn home(files: &[(&str, &str)]) -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("home");
    std::fs::create_dir(home.path().join("50% off")).expect("folder");
    for (name, text) in files {
        std::fs::write(home.path().join(name), text).expect("write");
    }
    home
}

/// The marks of commands and folders in `text`.
fn marks(text: &str) -> Vec<String> {
    text.split("\x1b]")
        .skip(1)
        .filter_map(|part| part.split_once('\x07'))
        .map(|(mark, _)| mark.to_string())
        .filter(|mark| mark.starts_with("133;") || mark.starts_with("7;"))
        .collect()
}

fn says_what_it_does(shell: &str, home: &tempfile::TempDir) {
    let typed = ["echo mine=$MINE", "cd '50% off'", "false", ""];
    let Some(text) = session(shell, home.path(), &typed) else {
        return;
    };
    // The user's own files are read.
    assert!(text.contains("mine=1"), "{shell}: {text:?}");
    let marks = marks(&text);
    let ended: Vec<&str> = marks
        .iter()
        .filter_map(|mark| mark.strip_prefix("133;D;"))
        .collect();
    // An empty line is no command.
    assert_eq!(ended, ["0", "0", "1"], "{shell}: {marks:?}");
    let last = marks.iter().rfind(|mark| mark.starts_with("7;"));
    let folder = last.expect("a folder");
    assert!(folder.starts_with("7;file:///"), "{shell}: {folder}");
    assert!(folder.ends_with("/50%25 off"), "{shell}: {folder}");
}

#[test]
fn zsh_says_what_it_does() {
    says_what_it_does(
        "zsh",
        &home(&[(".zshenv", "export MINE=0\n"), (".zshrc", "MINE=1\n")]),
    );
}

#[test]
fn zsh_reads_a_folder_of_its_own_and_keeps_its_history_there() {
    let home = home(&[(".zshenv", "export ZDOTDIR=$HOME/own\n")]);
    std::fs::create_dir(home.path().join("own")).expect("folder");
    std::fs::write(home.path().join("own/.zshrc"), "MINE=2\n").expect("write");
    let typed = [
        "echo mine=$MINE at=$ZDOTDIR=",
        "echo left=$DEVFORGE_USER_ZDOTDIR=",
    ];
    let Some(text) = session("zsh", home.path(), &typed) else {
        return;
    };
    assert!(
        text.contains("mine=2 at=") && text.contains("/own="),
        "{text:?}"
    );
    assert!(text.contains("left=="), "{text:?}");
}

#[test]
fn bash_says_what_it_does() {
    let profile = "export MINE=1\nPROMPT_COMMAND='printf own'\n";
    says_what_it_does("bash", &home(&[(".bash_profile", profile)]));
}

#[test]
fn fish_says_what_it_does() {
    let home = home(&[]);
    std::fs::create_dir_all(home.path().join(".config/fish")).expect("folder");
    let config = home.path().join(".config/fish/config.fish");
    std::fs::write(config, "set -gx MINE 1\n").expect("write");
    says_what_it_does("fish", &home);
}

#[test]
fn another_shell_runs_as_it_is() {
    let folder = tempfile::tempdir().expect("folder");
    let command = ShellCommand {
        program: "/bin/ksh".into(),
        ..ShellCommand::default()
    };
    assert_eq!(command.integrated(folder.path()), command);
}
