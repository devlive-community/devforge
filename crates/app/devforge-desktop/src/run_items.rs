//! What a file or folder of the project view can run: `run/items {path}` → `[{name, type,
//! title, plugin, tests, debuggable, coverable, line}]`, the programs first. `run/startHere`
//! starts one: `{path, line, type}` without `text`, which is then read here.
//!
//! In a file these are the programs its lines start (see [`crate::run_configurations`]'
//! `places`), each once; its tests as a whole; and the file itself, for types that run a file
//! but mark none of its lines, or none of this one. Of a folder, types that run tests say what is in it, those with
//! `folders = true`: their code is asked `folder` with `{project, path, files}`, the files below
//! `path` with the endings of `places` (at most [`MOST_FILES`]; no dependencies or build output),
//! and answers a configuration like `produce`, or null.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Value, json};

use crate::executions::{Executions, Place};
use crate::run_configurations::{Configuration, FOLDER_TESTS, TypeDef};

/// How many files of a folder its types are told.
pub const MOST_FILES: usize = 2000;

/// Something a file or folder can run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunItem {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// The title of its type, a message of `plugin`.
    pub title: String,
    pub plugin: String,
    pub tests: bool,
    pub debuggable: bool,
    pub coverable: bool,
    /// The line, counted from 0, that `run/startHere` is told.
    pub line: usize,
}

impl Executions {
    fn item(&self, def: &TypeDef, name: String, line: usize) -> RunItem {
        RunItem {
            name,
            kind: def.id.clone(),
            title: def.title.clone(),
            plugin: def.plugin.to_string(),
            tests: def.tests,
            debuggable: self.debuggable(def),
            coverable: self.types().measurer_of(&def.id).is_some(),
            line,
        }
    }

    /// What the file or folder at `path` can run.
    pub fn items(&self, window: &str, path: &Path) -> Result<Vec<RunItem>> {
        let root = self.root(window)?;
        if !path.starts_with(&root) {
            return Ok(Vec::new());
        }
        if path.is_dir() {
            let defs = self.types().producers();
            return Ok(defs
                .iter()
                .filter(|def| def.folders)
                .filter_map(|def| {
                    let made = self.folder_tests(window, &root, path, def)?;
                    Some(self.item(def, made.name, 0))
                })
                .collect());
        }
        let defs = self.types().producers_for(path);
        if defs.is_empty() {
            return Ok(Vec::new());
        }
        // A picture or a program has no text, and nothing to run here.
        let Ok(text) = self.text_of(path) else {
            return Ok(Vec::new());
        };
        let places = self.places(window, path, &text)?;
        let (mut programs, mut tests) = (Vec::new(), Vec::new());
        let mut covered: HashSet<&str> = HashSet::new();
        for def in &defs {
            if covered.contains(def.id.as_str()) {
                continue;
            }
            let own: Vec<&Place> = places.iter().filter(|p| p.kind == def.id).collect();
            if def.tests && !own.is_empty() || def.places.is_empty() {
                // Where none of its lines is, it takes the whole file.
                let line = (0..)
                    .find(|line| own.iter().all(|place| place.line != *line))
                    .unwrap_or_default();
                let made = self.produce(&root, path, &text, line, Some(&def.id))?;
                if let Some(made) = made {
                    covered.extend(def.instead_of.iter().map(String::as_str));
                    let item = self.item(def, made.name, line);
                    if def.tests { &mut tests } else { &mut programs }.push(item);
                }
                continue;
            }
            let mut names = HashSet::new();
            for place in own {
                if names.insert(&place.name) {
                    programs.push(self.item(def, place.name.clone(), place.line));
                }
            }
        }
        // A script that marks no line still runs, unless it is there for its tests.
        if programs.is_empty() && tests.is_empty() {
            for def in defs
                .iter()
                .filter(|def| !def.tests && !def.places.is_empty())
            {
                if let Some(made) = self.produce(&root, path, &text, 0, Some(&def.id))? {
                    programs.push(self.item(def, made.name, 0));
                    break;
                }
            }
        }
        programs.append(&mut tests);
        Ok(programs)
    }

    /// The configuration of the tests in the folder at `path` of type `def`.
    fn folder_tests(
        &self,
        window: &str,
        root: &Path,
        path: &Path,
        def: &TypeDef,
    ) -> Option<Configuration> {
        let ends = |file: &PathBuf| {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let name = name.to_lowercase();
            def.places.iter().any(|e| name.ends_with(&e.to_lowercase()))
        };
        let files: Vec<PathBuf> = self
            .files_of(window)
            .into_iter()
            .filter(|file| file.starts_with(path) && ends(file))
            .take(MOST_FILES)
            .collect();
        // Its code is not started for nothing.
        if files.is_empty() {
            return None;
        }
        let params = json!({ "project": root, "path": path, "files": files });
        self.made_by(def, FOLDER_TESTS, &params)
    }

    /// The configuration of the tests in the folder at `path`, of the type `kind` or the first.
    pub(crate) fn produce_folder(
        &self,
        window: &str,
        path: &Path,
        kind: Option<&str>,
    ) -> Result<Option<Configuration>> {
        let root = self.root(window)?;
        if !path.starts_with(&root) {
            return Err(Error::new("run.here.nothing"));
        }
        let mut defs = self.types().producers();
        defs.retain(|def| def.folders && kind.is_none_or(|kind| kind == def.id));
        Ok(defs
            .iter()
            .find_map(|def| self.folder_tests(window, &root, path, def)))
    }
}

/// The parameters of `run/items`.
#[derive(Debug, serde::Deserialize)]
pub struct ItemsParams {
    pub path: PathBuf,
}

/// Answers `run/items`.
pub fn serve(executions: &Executions, window: &str, params: Value) -> Result<Value> {
    let params: ItemsParams = crate::sessions::from_value(params)?;
    crate::sessions::to_value(&executions.items(window, &params.path)?)
}

#[cfg(all(test, unix))]
#[path = "run_items_test.rs"]
mod tests;
