//! What runs in a new terminal.

use std::fs;
use std::path::Path;

/// A shell and its arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Set for it besides the environment of the IDE.
    pub env: Vec<(String, String)>,
}

impl ShellCommand {
    /// The user's shell: `$SHELL` (as a login shell) on Unix, `%COMSPEC%` on Windows.
    pub fn user_default() -> Self {
        if cfg!(windows) {
            return Self {
                program: std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()),
                ..Self::default()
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
            env: Vec::new(),
        }
    }

    /// The shell telling the panel where its prompts are, how commands ended and which folder
    /// it is in (OSC 133 and OSC 7), with scripts kept in `folder`. A shell that is not known,
    /// or whose script cannot be written, runs as it is.
    #[must_use]
    pub fn integrated(&self, folder: &Path) -> Self {
        let mut command = self.clone();
        let kept = |name: &str, script: &str| {
            fs::create_dir_all(folder).ok()?;
            let path = folder.join(name);
            // Another process may be reading it: written only when it differs.
            if fs::read_to_string(&path).ok().as_deref() != Some(script) {
                fs::write(&path, script).ok()?;
            }
            path.to_str().map(str::to_string)
        };
        match self.title().as_str() {
            "zsh" => {
                if kept(".zshenv", include_str!("scripts/zshenv.zsh")).is_some()
                    && let Some(folder) = folder.to_str()
                {
                    let own = std::env::var("ZDOTDIR").unwrap_or_default();
                    command.env.push(("DEVFORGE_USER_ZDOTDIR".into(), own));
                    command.env.push(("ZDOTDIR".into(), folder.into()));
                }
            }
            "bash" => {
                if let Some(script) = kept("bash.sh", include_str!("scripts/bash.sh")) {
                    command.args = vec!["--init-file".into(), script];
                }
            }
            "fish" => {
                if let Some(script) = kept("fish.fish", include_str!("scripts/fish.fish")) {
                    let quoted = script.replace('\\', "\\\\").replace('\'', "\\'");
                    command.args.push("-C".into());
                    command.args.push(format!("source '{quoted}'"));
                }
            }
            _ => {}
        }
        command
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

#[cfg(all(test, unix))]
#[path = "shell_test.rs"]
mod tests;
