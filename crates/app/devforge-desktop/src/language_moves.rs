//! Files and folders moved or renamed with the code that names them: what plugins' services
//! (`moveFolder`) and language servers (`workspace/willRenameFiles`) say changes with it, as
//! one change set with the move itself.
//!
//! `language/moveFiles` (`{path, to, mentions}`) → `{changeSet, plugin}`, `{problem, plugin}`,
//! or `null` when no code changes with it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use devforge_plugin_manager::glob_matches;
use serde_json::{Value, json};

use super::{LanguageServers, REFERENCES_TIMEOUT, Running, file_uri};
use crate::{full_names, own_files};
use devforge_lsp_bridge::features;

/// How long a server may take to start before the move goes on without it.
const READY: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(50);
/// How many files of a folder a server is told of one by one.
const MOST_FILES: usize = 5000;

/// `glob` with its groups (`*.{a,b}`) written out.
fn written_out(glob: &str) -> Vec<String> {
    let Some(open) = glob.find('{') else {
        return vec![glob.to_string()];
    };
    let Some(close) = glob[open..].find('}').map(|at| open + at) else {
        return vec![glob.to_string()];
    };
    glob[open + 1..close]
        .split(',')
        .flat_map(|one| written_out(&format!("{}{one}{}", &glob[..open], &glob[close + 1..])))
        .collect()
}

/// Whether a server with `capabilities` wants to hear before `path`, a folder or not, moves.
fn asks_about(capabilities: &Value, path: &Path, folder: bool) -> bool {
    let filters = &capabilities["workspace"]["fileOperations"]["willRename"]["filters"];
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.trim_start_matches('/');
    filters.as_array().into_iter().flatten().any(|filter| {
        let pattern = &filter["pattern"];
        let kind = pattern["matches"].as_str();
        let file_scheme = filter["scheme"]
            .as_str()
            .is_none_or(|scheme| scheme == "file");
        file_scheme
            && kind.is_none_or(|kind| kind == if folder { "folder" } else { "file" })
            && pattern["glob"].as_str().is_some_and(|glob| {
                written_out(glob)
                    .iter()
                    .any(|glob| glob_matches(glob.trim_start_matches('/'), path))
            })
    })
}

/// The changes of several providers as one: their edits by file, those that overlap left out,
/// and the rest of what they do.
#[derive(Default)]
struct Merged {
    edits: BTreeMap<PathBuf, Vec<Value>>,
    others: Vec<Value>,
    folders: Vec<(PathBuf, PathBuf)>,
    names: Vec<Value>,
    conflicts: Vec<Value>,
}

impl Merged {
    fn add(&mut self, set: &Value) {
        for change in set["changes"].as_array().into_iter().flatten() {
            let Some(path) = change["path"].as_str() else {
                continue;
            };
            if change["kind"] != "edit" {
                self.others.push(change.clone());
                continue;
            }
            let known = self.edits.entry(PathBuf::from(path)).or_default();
            for edit in change["edits"].as_array().into_iter().flatten() {
                let at = |edit: &Value| (edit["start"].as_u64(), edit["end"].as_u64());
                let (start, end) = at(edit);
                let clash = known.iter().any(|other| {
                    let (from, to) = at(other);
                    (start, end) == (from, to) || (start < to && from < end)
                });
                if !clash {
                    known.push(edit.clone());
                }
            }
        }
        let list = |key: &str| set[key].as_array().cloned().unwrap_or_default();
        self.names.extend(list("names"));
        self.conflicts.extend(list("conflicts"));
        self.folders.extend(folders(&set["folders"]));
    }

    fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.others.is_empty() && self.names.is_empty()
    }
}

fn folders(list: &Value) -> Vec<(PathBuf, PathBuf)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|pair| Some((pair["from"].as_str()?.into(), pair["to"].as_str()?.into())))
        .collect()
}

/// Moves `folders` as they are, with everything in them, in place of the files of `changes`
/// that move out of them one by one; one whose new place is there already is left to those.
fn whole_folders(changes: &mut Vec<Value>, folders: &[(PathBuf, PathBuf)]) {
    let mut whole: Vec<&(PathBuf, PathBuf)> = Vec::new();
    for pair in folders {
        let inside = whole.iter().any(|(from, _)| pair.0.starts_with(from));
        // Into itself (`a.b` to `a.b.c`) a folder cannot go.
        if !inside && !pair.1.exists() && !pair.1.starts_with(&pair.0) {
            whole.push(pair);
        }
    }
    changes.retain(|change| {
        change["kind"] != "move"
            || !change["path"].as_str().is_some_and(|path| {
                whole
                    .iter()
                    .any(|(from, _)| Path::new(path).starts_with(from))
            })
    });
    for (from, to) in whole {
        changes.push(json!({ "path": from, "kind": "move", "to": to }));
    }
}

impl LanguageServers {
    /// Completes the change set of `answer` (`{changeSet, …}`) for the project of `window`:
    /// packages move as whole folders, and the names that change do so in the files no
    /// language changes; in text for people too with `mentions`.
    pub(super) fn completed(&self, window: &str, mut answer: Value, mentions: bool) -> Value {
        let Some(root) = self.shell.project_of(window) else {
            return answer;
        };
        if answer["changeSet"].is_object() {
            let set = &mut answer["changeSet"];
            let pairs = folders(&set["folders"]);
            if let Some(changes) = set["changes"].as_array_mut() {
                whole_folders(changes, &pairs);
            }
            self.name_elsewhere(&root, set, mentions);
        }
        answer
    }

    /// Adds to the change set `set` the names it changes in the files of the project at `root`
    /// that no language changes.
    pub fn name_elsewhere(&self, root: &Path, set: &mut Value, mentions: bool) {
        if let Some(set) = set.as_object_mut() {
            set.remove("folders");
        }
        full_names::complete(
            root,
            &self
                .declared
                .get()
                .map(|all| all.name_files())
                .unwrap_or_default(),
            set,
            mentions,
            &|path| self.documents.text_of(path),
            &|path| self.documents.disk_text(path),
        );
    }

    /// What changes when the file or folder `from` becomes `to`, see the module.
    pub fn move_files(
        &self,
        window: &str,
        from: &Path,
        to: &Path,
        mentions: bool,
    ) -> Result<Value> {
        let root = self
            .shell
            .project_of(window)
            .ok_or_else(|| Error::new("files.no-project"))?;
        let folder = from.is_dir();
        let mut files = Vec::new();
        if folder {
            own_files::walk(
                from,
                |_| true,
                |path, _| {
                    files.push(path);
                    files.len() < MOST_FILES
                },
            );
            files.sort();
        } else {
            files.push(from.to_path_buf());
        }
        // One file of each kind stands for the others: it is opened, which starts its server.
        let mut kinds = BTreeSet::new();
        let mut merged = Merged::default();
        let mut plugin = None;
        let mut asked: Vec<Arc<Running>> = Vec::new();
        for sample in &files {
            if !kinds.insert(sample.extension().map(ToOwned::to_owned)) {
                continue;
            }
            let service = self.moving_service(sample).filter(|_| folder);
            if service.is_none() && self.defs_for(sample).is_empty() {
                continue;
            }
            let Ok(snapshot) = self.documents.borrow_file(sample) else {
                continue;
            };
            let answered = (|| -> Result<Option<Value>> {
                self.opened(window, &snapshot);
                if let Some(def) = &service {
                    let args = json!({
                        "path": sample,
                        "version": snapshot.version,
                        "text": snapshot.text.to_string(),
                        "from": from,
                        "to": to,
                    });
                    let answer = match self.call_code(def, "moveFolder", &args) {
                        // One made before there was such a question.
                        Err(error) if error.code() == "plugin.extension.unsupported" => {
                            return Ok(None);
                        }
                        answer => answer?,
                    };
                    if let Some(problem) = answer.get("problem") {
                        let plugin = def.plugin.as_str();
                        return Ok(Some(json!({ "problem": problem, "plugin": plugin })));
                    }
                    if !answer.is_null() {
                        plugin.get_or_insert_with(|| def.plugin.to_string());
                        merged.add(&answer);
                    }
                    return Ok(None);
                }
                let until = Instant::now() + READY;
                while self.starting(&root, sample) && Instant::now() < until {
                    std::thread::sleep(TICK);
                }
                for running in self.running() {
                    let known = super::lock(&running.documents).contains_key(&snapshot.id);
                    if !known || asked.iter().any(|other| Arc::ptr_eq(other, &running)) {
                        continue;
                    }
                    if let Some(changes) = self.server_moves(&running, from, to, folder, &files) {
                        merged.add(&json!({ "changes": changes }));
                    }
                    asked.push(running);
                }
                Ok(None)
            })();
            let _ = self.documents.give_back(snapshot.id);
            if let Some(problem) = answered? {
                return Ok(problem);
            }
        }
        if merged.is_empty() {
            return Ok(Value::Null);
        }
        let mut changes: Vec<Value> = merged
            .edits
            .iter()
            .filter(|(_, edits)| !edits.is_empty())
            .map(|(path, edits)| json!({ "path": path, "kind": "edit", "edits": edits }))
            .collect();
        // What is moved goes as asked, wherever a provider would have put it.
        changes.extend(merged.others.into_iter().filter(|change| {
            change["kind"] != "move"
                || !change["path"]
                    .as_str()
                    .is_some_and(|path| Path::new(path).starts_with(from))
        }));
        let pairs: Vec<_> = merged
            .folders
            .into_iter()
            .filter(|(gone, _)| !gone.starts_with(from))
            .collect();
        whole_folders(&mut changes, &pairs);
        changes.push(json!({ "path": from, "kind": "move", "to": to }));
        let name = |path: &Path| {
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let renamed = from.parent() == to.parent();
        let place = if renamed { Some(to) } else { to.parent() };
        let mut set = json!({
            "title": if renamed { "refactor.files.renames" } else { "refactor.files.moves" },
            "titleParams": { "name": name(from), "to": place.map(name) },
            "changes": changes,
            "conflicts": merged.conflicts,
            "names": merged.names,
        });
        self.name_elsewhere(&root, &mut set, mentions);
        Ok(json!({ "changeSet": set, "plugin": plugin }))
    }

    /// The service that moves folders of files like `path`.
    fn moving_service(&self, path: &Path) -> Option<Arc<super::ServiceDef>> {
        self.services
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|def| def.answers("move") && def.takes(path))
            .cloned()
    }

    /// What the server `running` changes when `from` becomes `to`. A server that fails is left
    /// out: the files still move.
    fn server_moves(
        &self,
        running: &Running,
        from: &Path,
        to: &Path,
        folder: bool,
        files: &[PathBuf],
    ) -> Option<Vec<Value>> {
        let capabilities = running.server.capabilities();
        let pairs: Vec<(PathBuf, PathBuf)> = if asks_about(capabilities, from, folder) {
            vec![(from.to_path_buf(), to.to_path_buf())]
        } else if folder {
            files
                .iter()
                .filter(|file| asks_about(capabilities, file, false))
                .filter_map(|file| {
                    let rest = file.strip_prefix(from).ok()?;
                    Some((file.clone(), to.join(rest)))
                })
                .collect()
        } else {
            Vec::new()
        };
        if pairs.is_empty() {
            return None;
        }
        let files: Vec<Value> = pairs
            .iter()
            .map(|(from, to)| json!({ "oldUri": file_uri(from), "newUri": file_uri(to) }))
            .collect();
        let answer = running.server.request(
            "workspace/willRenameFiles",
            json!({ "files": files }),
            REFERENCES_TIMEOUT,
        );
        match answer {
            Ok(answer) => {
                let mut edits = features::workspace_edit(&answer);
                // Some name the files where they will be.
                for edit in &mut edits {
                    if let features::FileEdit::Edit { path, .. } = edit
                        && !path.exists()
                        && let Ok(rest) = path.strip_prefix(to)
                    {
                        *path = if rest.as_os_str().is_empty() {
                            from.to_path_buf()
                        } else {
                            from.join(rest)
                        };
                    }
                }
                Some(self.server_changes(&edits))
            }
            Err(error) => {
                tracing::warn!(code = error.code(), %error, "a language server did not say what a move changes");
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "language_moves_test.rs"]
mod tests;
