//! Words of the shells.

use std::path::Path;

/// Commands the shells bring themselves.
pub const BUILTINS: [&str; 45] = [
    "alias",
    "bg",
    "break",
    "cd",
    "command",
    "continue",
    "declare",
    "dirs",
    "disown",
    "echo",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fg",
    "getopts",
    "hash",
    "jobs",
    "kill",
    "let",
    "local",
    "mapfile",
    "popd",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readarray",
    "readonly",
    "return",
    "set",
    "shift",
    "shopt",
    "source",
    "test",
    "times",
    "trap",
    "true",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unset",
    "wait",
];

pub const KEYWORDS: [&str; 17] = [
    "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
    "select", "then", "time", "until", "while",
];

/// Variables the shells set or read.
pub const VARIABLES: [&str; 20] = [
    "BASH_SOURCE",
    "EDITOR",
    "FUNCNAME",
    "HOME",
    "HOSTNAME",
    "IFS",
    "LANG",
    "LINENO",
    "OLDPWD",
    "OPTARG",
    "OPTIND",
    "OSTYPE",
    "PATH",
    "PIPESTATUS",
    "PWD",
    "RANDOM",
    "SECONDS",
    "SHELL",
    "TMPDIR",
    "USER",
];

/// The program and its arguments the first line of a script names: `#!/bin/bash -e`, and
/// `#!/usr/bin/env -S bash -e` without `env`.
pub fn shebang(text: &str) -> Option<Vec<&str>> {
    let line = text.lines().next()?.strip_prefix("#!")?;
    let mut words: Vec<&str> = line.split_whitespace().collect();
    if words.first()?.ends_with("/env") {
        words.remove(0);
        if words.first() == Some(&"-S") {
            words.remove(0);
        }
    }
    (!words.is_empty()).then_some(words)
}

/// Whether a script is for zsh, which writes a few things differently.
pub fn is_zsh(path: &Path, text: &str) -> bool {
    if let Some(words) = shebang(text) {
        return words[0].ends_with("zsh");
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.ends_with(".zsh") || name.starts_with(".z")
}
