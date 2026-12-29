//! The coding agents installed on this computer that the Agent window can work with: where
//! their programs are, and how each is started and spoken to.

use std::path::{Path, PathBuf};

use crate::settings::SettingsService;

/// The way an agent's program talks over its standard input and output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaks {
    /// The Agent Client Protocol.
    Acp,
    /// Claude Code's lines of JSON (`ai_claude.rs`).
    Claude,
    /// The app server of Codex (`ai_codex.rs`).
    Codex,
}

#[derive(Debug)]
pub struct Program {
    pub id: &'static str,
    pub name: &'static str,
    /// The setting with the path the user gave.
    pub setting: &'static str,
    pub speaks: Speaks,
    pub args: &'static [&'static str],
    /// Where its installers put it, from the home folder.
    places: &'static [&'static str],
}

pub const PROGRAMS: [Program; 3] = [
    Program {
        id: "claude",
        name: "Claude Code",
        setting: "ai.claudeProgram",
        speaks: Speaks::Claude,
        args: crate::ai_claude::ARGUMENTS,
        places: &[".local/bin", ".claude/local", ".npm-global/bin"],
    },
    Program {
        id: "codex",
        name: "Codex",
        setting: "ai.codexProgram",
        speaks: Speaks::Codex,
        args: &["app-server"],
        places: &[
            "Library/pnpm",
            ".local/share/pnpm",
            ".local/bin",
            ".npm-global/bin",
        ],
    },
    Program {
        id: "opencode",
        name: "OpenCode",
        setting: "ai.opencodeProgram",
        speaks: Speaks::Acp,
        args: &["acp"],
        places: &[".opencode/bin", ".local/bin", ".npm-global/bin"],
    },
];

/// The file to run for program `name` in `folder`.
fn program_in(folder: &Path, name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    endings
        .iter()
        .map(|ending| folder.join(format!("{name}{ending}")))
        .find(|file| file.is_file())
}

impl Program {
    /// Every place the program is found at, the one the user's shell runs first.
    pub fn found(&self) -> Vec<PathBuf> {
        let path = devforge_base::programs::search_path();
        let on_path = path.into_iter().flat_map(std::env::split_paths);
        let home = std::env::home_dir().unwrap_or_default();
        let roaming = std::env::var_os("APPDATA").map(|data| PathBuf::from(data).join("npm"));
        let usual = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from);
        let mut found: Vec<PathBuf> = Vec::new();
        for folder in on_path
            .chain(self.places.iter().map(|place| home.join(place)))
            .chain(roaming)
            .chain(usual)
            .filter(|folder| folder.is_absolute())
        {
            if let Some(file) = program_in(&folder, self.id)
                && !found.contains(&file)
            {
                found.push(file);
            }
        }
        found
    }

    /// The path the user gave: the program, or the folder it is in.
    pub fn asked(&self, settings: &SettingsService) -> Option<PathBuf> {
        let value = settings.settings().get(self.setting)?;
        let path = PathBuf::from(
            value
                .as_str()
                .filter(|path| !path.trim().is_empty())?
                .trim(),
        );
        Some(if path.is_dir() {
            program_in(&path, self.id).unwrap_or(path)
        } else {
            path
        })
    }

    /// The program to run: the user's, or the first one found.
    pub fn file(&self, settings: &SettingsService) -> Option<PathBuf> {
        match self.asked(settings) {
            Some(path) => path.is_file().then_some(path),
            None => self.found().into_iter().next(),
        }
    }
}

#[cfg(test)]
#[path = "ai_installed_test.rs"]
mod tests;
