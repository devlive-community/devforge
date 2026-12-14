//! Differential tests of DevForge's Java semantics: the same Java sources are given to javac
//! and to DevForge, and their answers compared fact by fact.
//!
//! - javac's answers come from an exporter run with the JDK's source launcher
//!   (`java/JavacExport.java`, see [`javac_facts`]).
//! - DevForge's come from the item trees, the file scopes and the local names of the bodies
//!   ([`native_facts`]), with the classes of the same JDK and libraries ([`classes`]).
//! - [`compare`] counts by kind of fact where both agree, differ, or only one answers, and
//!   lists the differences.
//!
//! The facts compared so far: the resolved types of declarations (supertypes, bounds, fields,
//! record components, method signatures), the declared types of local variables, and which
//! local variable each simple name of an expression uses. More kinds (expression types, call
//! targets) join as DevForge answers them. Run it with `cargo xtask diff-javac`.

pub mod classes;
mod compare;
mod fact;
mod javac;
mod native;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use compare::{Difference, Report, Stats, compare, line_col};
pub use fact::{DECL, Fact, LTYPE, NAME, OUTSIDE, SKIP, parse, render};
pub use javac::{JavacOutput, javac_facts};
pub use native::{Source, native_facts};

use devforge_java_resolve::ClassSet;

/// What to compare.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The JDK both compile against; javac is its own.
    pub jdk: PathBuf,
    /// The libraries' jars.
    pub classpath: Vec<PathBuf>,
    /// Java files, and folders searched for them.
    pub inputs: Vec<PathBuf>,
}

/// What a comparison found.
#[derive(Debug, Default)]
pub struct Outcome {
    pub report: Report,
    /// The compared files' texts, by path.
    pub texts: HashMap<String, String>,
    /// How many errors javac reported: where it has errors its answers are partial.
    pub javac_errors: usize,
    pub javac_log: String,
}

/// Compares javac's answers with DevForge's for the Java files of `options`.
pub fn run(options: &Options) -> Result<Outcome, String> {
    let files = java_files(&options.inputs)?;
    if files.is_empty() {
        return Err("no Java files to compare".to_string());
    }
    let sources: Vec<Source> = files
        .iter()
        .map(|path| {
            std::fs::read_to_string(path)
                .map(|text| Source {
                    path: path.display().to_string(),
                    text,
                })
                .map_err(|e| format!("{}: {e}", path.display()))
        })
        .collect::<Result<_, _>>()?;
    let javac = javac_facts(&options.jdk, &files, &options.classpath)?;
    let mut classes = ClassSet::new();
    devforge_java_resolve::add_jdk(&mut classes, &options.jdk)?;
    for jar in &options.classpath {
        devforge_java_resolve::add_jar(&mut classes, jar)?;
    }
    let native = native_facts(&sources, &mut classes);
    Ok(Outcome {
        report: compare(&javac.facts, &native),
        texts: sources.into_iter().map(|s| (s.path, s.text)).collect(),
        javac_errors: javac.errors,
        javac_log: javac.log,
    })
}

/// The Java files of `inputs`, folders searched through, by absolute path in order.
pub fn java_files(inputs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for input in inputs {
        // Absolute as javac names them: not `canonicalize`, whose `\\?\` paths on Windows
        // javac writes otherwise, so the two sides would name the same file apart.
        let absolute = std::path::absolute(input)
            .ok()
            .filter(|path| path.exists())
            .ok_or_else(|| format!("{}: not found", input.display()))?;
        collect(&absolute, &mut files);
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn collect(path: &Path, files: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            collect(&entry.path(), files);
        }
    } else if path.extension().is_some_and(|e| e == "java") {
        files.push(path.to_path_buf());
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
