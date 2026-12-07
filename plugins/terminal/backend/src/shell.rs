//! What runs in a new terminal.

use std::path::Path;

/// A shell and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl ShellCommand {
    /// The user's shell: `$SHELL` (as a login shell) on Unix, `%COMSPEC%` on Windows.
    pub fn user_default() -> Self {
        if cfg!(windows) {
            return Self {
                program: std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()),
                args: Vec::new(),
            };
        }
        let program = std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "/bin/zsh".into()
                } else {
                    "/bin/bash".into()
                }
            });
        let login = matches!(
            file_name(&program).as_str(),
            "bash" | "zsh" | "fish" | "ksh" | "sh"
        );
        Self {
            program,
            args: if login { vec!["-l".into()] } else { Vec::new() },
        }
    }

    /// The program's name, for the terminal's title.
    pub fn title(&self) -> String {
        file_name(&self.program)
    }
}

fn file_name(program: &str) -> String {
    Path::new(program)
        .file_stem()
        .map_or_else(|| program.to_string(), |n| n.to_string_lossy().into_owned())
}
