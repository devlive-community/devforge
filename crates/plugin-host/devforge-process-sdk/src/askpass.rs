//! Answering git's questions for a user name and password with an account's credential: the
//! plugin's own program, run by git as `GIT_ASKPASS`, says what [`env`] gave it, so no
//! credential is written to a file or passed on a command line.
//!
//! A plugin calls [`answer_if_asked`] first thing in `main`, and runs git with [`env`] and
//! [`ARGS`] when it has a credential for the remote's host.

use std::ffi::OsString;
use std::io::Write;

/// Set for the program when git runs it to ask.
const ASKING: &str = "DEVFORGE_ASKPASS";
const USERNAME: &str = "DEVFORGE_ASKPASS_USERNAME";
const PASSWORD: &str = "DEVFORGE_ASKPASS_PASSWORD";

/// Git's options putting aside the user's own credential helpers, so the account given is the
/// one used.
pub const ARGS: [&str; 2] = ["-c", "credential.helper="];

/// The environment for a git run answering with `username` and `password`; `None` when this
/// program cannot be found to answer.
pub fn env(username: &str, password: &str) -> Option<Vec<(String, OsString)>> {
    let program = std::env::current_exe().ok()?;
    Some(vec![
        ("GIT_ASKPASS".into(), program.into_os_string()),
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        (ASKING.into(), "1".into()),
        (USERNAME.into(), username.into()),
        (PASSWORD.into(), password.into()),
    ])
}

/// What to answer git's `prompt` with, given the environment's `username` and `password`: a
/// prompt for a user name gets the user name, any other the password.
pub fn answer<'a>(prompt: &str, username: &'a str, password: &'a str) -> &'a str {
    if prompt
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("username")
    {
        username
    } else {
        password
    }
}

/// When git runs this program to ask, answers on the standard output and ends the program;
/// otherwise does nothing.
pub fn answer_if_asked() {
    if std::env::var_os(ASKING).is_none() {
        return;
    }
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let username = std::env::var(USERNAME).unwrap_or_default();
    let password = std::env::var(PASSWORD).unwrap_or_default();
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", answer(&prompt, &username, &password));
    let _ = out.flush();
    std::process::exit(0);
}

#[cfg(test)]
#[path = "askpass_test.rs"]
mod tests;
