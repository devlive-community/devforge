//! Going to declarations, implementations and types: the plugin's language service `java`
//! answers `definition`, `implementation` and `typeDefinition` (`{path, version, text,
//! offset}`, `offset` in bytes) with places in the project's sources, `[{path, start, end}]`:
//! the declarations of what the name there stands for, what implements or overrides it, and
//! the declaration of its type (see [`devforge_java_ide::Project`]).
//!
//! Each open project has a model: its Java sources (the main and test source roots the
//! project model gives, or the whole project folder without build output when it gives none)
//! and the classes they compile against (the JDK's and the libraries' jars). The model is
//! made when the project opens, its sources read again when they change on disk, and it is
//! made anew when the project model changes. The file asked about is read from the text the
//! editor sends.
//!
//! The model, once made, also colors names by what they stand for ([`Navigation::ready`]);
//! when it is made or made anew the IDE is told ([`Sources::made`]) so open files are
//! colored again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use devforge_base::{Error, Result};
use devforge_java_ide::{
    Deleting, ExtractKind, Extracting, HierarchyNode, Inlining, MemberMove, Moving, MovingMembers,
    NewParameter, NewSignature, Project, Rename, Renaming, Signing, SourceFile,
};
use devforge_java_resolve::ClassSet;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::libraries::Libraries;

/// Folders of a project folder that hold no sources of it.
const SKIPPED: &[&str] = &["target", "build", "out", "bin", "node_modules"];

/// What a model is made from, as the IDE knows it.
pub trait Sources: Sync {
    /// `workspace/get`'s answer for the project at `root`.
    fn workspace(&self, root: &Path) -> Result<Value>;
    /// The JDK the project compiles against.
    fn jdk(&self, root: &Path) -> Option<PathBuf>;
    /// The model of the project at `root` was made.
    fn made(&self, _root: &Path) {}
}

/// What gives the classes of a source file members its text does not declare.
pub trait Augmenter: Send + Sync + std::fmt::Debug {
    fn augment(&self, file: SourceFile) -> SourceFile;
}

/// `file` augmented by `augmenter`, if any.
fn augmented(augmenter: Option<&Arc<dyn Augmenter>>, file: SourceFile) -> SourceFile {
    match augmenter {
        Some(augmenter) => augmenter.augment(file),
        None => file,
    }
}

/// The models of the open projects.
#[derive(Debug, Default)]
pub struct Navigation {
    /// The open projects' folders.
    opened: Mutex<Vec<PathBuf>>,
    models: Mutex<HashMap<PathBuf, Arc<Mutex<Option<Model>>>>>,
    augmenter: std::sync::OnceLock<Arc<dyn Augmenter>>,
    libraries: Libraries,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// What a question asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Declaration,
    Implementations,
    TypeDeclaration,
    /// Where what is at the offset is used, its declarations first.
    Usages,
}

#[derive(Debug, Deserialize)]
struct PlaceArgs {
    path: PathBuf,
    text: String,
    offset: usize,
}

#[derive(Debug, Deserialize)]
struct GenerateArgs {
    path: PathBuf,
    text: String,
    offset: usize,
    action: String,
    #[serde(default)]
    members: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RangeArgs {
    path: PathBuf,
    text: String,
    start: usize,
    end: usize,
}

impl Navigation {
    /// Source files are augmented by what `make` gives, from the first time it is called on.
    pub fn augment_with(&self, make: impl FnOnce() -> Arc<dyn Augmenter>) {
        self.augmenter.get_or_init(make);
    }

    /// The source file `path` with `text`, its classes augmented.
    pub fn parse(&self, path: PathBuf, text: String) -> SourceFile {
        augmented(self.augmenter.get(), SourceFile::parse(path, text))
    }

    /// A project was opened: its model is made now, before it is asked for.
    pub fn opened(self: &Arc<Self>, root: PathBuf, sources: Arc<dyn Sources + Send>) {
        {
            let mut opened = lock(&self.opened);
            if !opened.contains(&root) {
                opened.push(root.clone());
            }
        }
        self.make(root, sources);
    }

    /// The model of the project at `root` changed: its model is made anew.
    pub fn changed(self: &Arc<Self>, root: &Path, sources: Arc<dyn Sources + Send>) {
        lock(&self.models).remove(root);
        if lock(&self.opened).iter().any(|r| r == root) {
            self.make(root.to_path_buf(), sources);
        }
    }

    /// Makes the model of the project at `root` in the background.
    fn make(self: &Arc<Self>, root: PathBuf, sources: Arc<dyn Sources + Send>) {
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            // Of one that changed meanwhile, who makes the next model tells.
            if let Ok(Some(_)) = this.attempt(&root, sources.as_ref()) {
                sources.made(&root);
            }
        });
    }

    /// The model of the project `path` is in, as last made; none while it is being made, so
    /// a question that must not wait goes without.
    pub fn ready(&self, path: &Path) -> Option<Arc<Project>> {
        let root = self.root_of(path)?;
        let slot = Arc::clone(lock(&self.models).get(&root)?);
        let model = slot.try_lock().ok()?;
        model.as_ref()?.project.clone()
    }

    /// Makes the model of the project the file `path` is in, unless it is [`Self::ready`].
    pub fn prepare(&self, path: &Value, sources: &dyn Sources) -> Result<()> {
        let Some(path) = path.as_str().map(Path::new) else {
            return Ok(());
        };
        if self.ready(path).is_none()
            && let Some(root) = self.root_of(path)
        {
            self.project(&root, sources)?;
        }
        Ok(())
    }

    /// `definition`, `implementation` or `typeDefinition` of the language service.
    pub fn places(&self, asked: Asked, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Array(Vec::new()));
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let places = match asked {
            Asked::Declaration => project.declaration(&file, offset),
            Asked::Implementations => project.implementations(&file, offset),
            Asked::TypeDeclaration => project.type_declaration(&file, offset),
            Asked::Usages => project.usages(&file, offset),
        };
        serde_json::to_value(places)
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
    }

    /// `prepareRename` of the language service: the name at `offset` that can be renamed,
    /// `{start, end, name, textOccurrences}`; `{problem}` when it cannot be; `null` when
    /// there is no name.
    pub fn prepare_rename(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.prepare_rename(&file, offset) {
            Renaming::Target(target) => json!({
                "start": target.start,
                "end": target.end,
                "name": target.name,
                "textOccurrences": target.text_occurrences,
            }),
            Renaming::Problem(problem) => json!({ "problem": problem }),
            Renaming::Nothing => Value::Null,
        })
    }

    /// `rename` of the language service (`{path, text, offset, newName, textOccurrences}`):
    /// the change set that renames the name at `offset`, or `{problem}`.
    pub fn rename(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RenameArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            new_name: String,
            #[serde(default)]
            text_occurrences: bool,
        }
        let RenameArgs {
            path,
            text,
            offset,
            new_name,
            text_occurrences,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let old = match rename_name(&text, offset) {
            Some(old) => old.to_string(),
            None => return Ok(Value::Null),
        };
        let file = self.parse(path, text);
        Ok(
            match project.rename(&file, offset, &new_name, text_occurrences) {
                Ok(rename) => change_set(
                    &rename,
                    "java.rename.title",
                    json!({ "from": old, "to": new_name }),
                ),
                Err(problem) => json!({ "problem": problem }),
            },
        )
    }

    /// `prepareExtract` of the language service (`{path, text, start, end, kind}`, `kind`
    /// `variable`, `constant`, `field`, `parameter` or `method`): the expression (or, for a
    /// method, the statements) extracted, `{start, end, type, names, occurrences, parameters}`
    /// (`parameters` a method's, as it declares them); `{choices: [{start, end, text}]}` when nothing is
    /// selected and several expressions are around the cursor; `{problem}`; `null` when none.
    pub fn prepare_extract(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let ExtractArgs {
            path,
            text,
            start,
            end,
            kind,
            ..
        } = extract_args(args)?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.prepare_extract(&file, kind, start, end) {
            Extracting::Choose(choices) => json!({
                "choices": choices
                    .iter()
                    .map(|c| json!({ "start": c.start, "end": c.end, "text": c.text }))
                    .collect::<Vec<_>>(),
            }),
            Extracting::Target(target) => json!({
                "start": target.start,
                "end": target.end,
                "type": target.type_name,
                "names": target.names,
                "occurrences": target.occurrences,
                "parameters": target.parameters,
            }),
            Extracting::Problem(problem) => json!({ "problem": problem }),
            Extracting::Nothing => Value::Null,
        })
    }

    /// `extract` of the language service (`{path, text, start, end, kind, name, all}`): the
    /// change set that extracts the expression at `start..end`, every occurrence of it when
    /// `all`, or `{problem}`.
    pub fn extract(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let ExtractArgs {
            path,
            text,
            start,
            end,
            kind,
            name,
            all,
        } = extract_args(args)?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let title = match kind {
            ExtractKind::Variable => "java.extract.variable.title",
            ExtractKind::Constant => "java.extract.constant.title",
            ExtractKind::Field => "java.extract.field.title",
            ExtractKind::Parameter => "java.extract.parameter.title",
            ExtractKind::Method => "java.extract.method.title",
        };
        Ok(
            match project.extract(&file, kind, start, end, name.trim(), all) {
                Ok(extracted) => change_set(&extracted, title, json!({ "name": name.trim() })),
                Err(problem) => json!({ "problem": problem }),
            },
        )
    }

    /// `prepareSafeDelete` of the language service (`{path, text, offset}`): what a safe
    /// delete at `offset` deletes, `{kind, name, usages}` (`kind` `class`, `method`, `field`,
    /// `variable` or `parameter`; `usages` how many there are outside it); `{problem}`; `null`.
    pub fn prepare_safe_delete(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.prepare_safe_delete(&file, offset) {
            Deleting::Target { kind, name, usages } => {
                json!({ "kind": kind, "name": name, "usages": usages })
            }
            Deleting::Problem(problem) => json!({ "problem": problem }),
            Deleting::Nothing => Value::Null,
        })
    }

    /// `safeDelete` of the language service (`{path, text, offset}`): the change set that
    /// deletes what the name at `offset` declares, each usage a warning; or `{problem}`.
    pub fn safe_delete(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let name = file
            .text
            .get(offset..)
            .map(|rest| {
                rest.chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                    .collect::<String>()
            })
            .unwrap_or_default();
        Ok(match project.safe_delete(&file, offset) {
            Ok(deleted) => change_set(&deleted, "java.safeDelete.title", json!({ "name": name })),
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `quickFixes` of the language service (`{path, text, offset}`): the fixes for the problems
    /// at `offset`, `{fixes: [{id, title, params}]}` (`title` a message of the plugin); `null`
    /// when the file is in no open project.
    pub fn quick_fixes(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let fixes: Vec<Value> = project
            .quick_fixes(&file, offset)
            .iter()
            .map(|fix| json!({ "id": fix.id, "title": fix.title, "params": params(&fix.params) }))
            .collect();
        Ok(json!({ "fixes": fixes }))
    }

    /// `quickFix` of the language service (`{path, text, offset, fix}`): the change set of the
    /// fix `fix` for the problems at `offset`, titled as the fix; or `{problem}`.
    pub fn quick_fix(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct FixArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            fix: String,
        }
        let FixArgs {
            path,
            text,
            offset,
            fix,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.quick_fix(&file, offset, &fix) {
            Ok((fix, edits)) => change_set(&edits, fix.title, params(&fix.params)),
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `prepareMoveMembers` of the language service (`{path, text, offset, direction}`,
    /// `direction` `up` or `down`): the class at `offset`, its members and where they can go,
    /// `{class, members: [{id, kind, name, canBeAbstract, selected}], targets: [{class,
    /// interface}]}`; `{problem}`; `null`.
    pub fn prepare_move_members(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct PrepareArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            direction: String,
        }
        let PrepareArgs {
            path,
            text,
            offset,
            direction,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(
            match project.prepare_members(&file, offset, direction == "up") {
                MovingMembers::Target {
                    class,
                    members,
                    targets,
                } => json!({
                    "class": class,
                    "members": members
                        .iter()
                        .map(|m| json!({
                            "id": m.id,
                            "kind": m.kind,
                            "name": m.name,
                            "canBeAbstract": m.can_be_abstract,
                            "selected": m.selected,
                        }))
                        .collect::<Vec<_>>(),
                    "targets": targets
                        .iter()
                        .map(|t| json!({ "class": t.binary, "interface": t.interface }))
                        .collect::<Vec<_>>(),
                }),
                MovingMembers::Problem(problem) => json!({ "problem": problem }),
                MovingMembers::Nothing => Value::Null,
            },
        )
    }

    /// `moveMembers` of the language service (`{path, text, offset, direction, members,
    /// target, abstract}`: the ids of the members to move, the class pulled into, the ids of
    /// the methods that get an abstract declaration): the change set, or `{problem}`.
    pub fn move_members(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct MoveArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            direction: String,
            members: Vec<usize>,
            #[serde(default)]
            target: Option<String>,
            #[serde(default, rename = "abstract")]
            abstract_members: Vec<usize>,
        }
        let asked: MoveArgs = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&asked.path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(asked.path, asked.text);
        let up = asked.direction == "up";
        let how = MemberMove {
            up,
            members: asked.members,
            target: asked.target.clone(),
            abstract_members: asked.abstract_members,
        };
        let count = how.members.len();
        let (title, params) = match &asked.target {
            Some(target) if up => (
                "java.members.up.title",
                json!({ "count": count, "class": target.rsplit('.').next().unwrap_or(target) }),
            ),
            _ => ("java.members.down.title", json!({ "count": count })),
        };
        Ok(match project.move_members(&file, asked.offset, &how) {
            Ok(moved) => change_set(&moved, title, params),
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `prepareInline` of the language service (`{path, text, offset}`): what an inline at
    /// `offset` writes out, `{kind, name, occurrences, here}` (`kind` `variable`, `constant`,
    /// `field` or `method`; `here` whether the offset is at one use); `{problem}`; `null`.
    pub fn prepare_inline(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.prepare_inline(&file, offset) {
            Inlining::Target {
                kind,
                name,
                occurrences,
                here,
            } => json!({ "kind": kind, "name": name, "occurrences": occurrences, "here": here }),
            Inlining::Problem(problem) => json!({ "problem": problem }),
            Inlining::Nothing => Value::Null,
        })
    }

    /// `inline` of the language service (`{path, text, offset, all}`): the change set that
    /// writes out what the name at `offset` stands for, at every use removing its declaration
    /// when `all`, else at that use alone; or `{problem}`.
    pub fn inline(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct InlineArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            #[serde(default)]
            all: bool,
        }
        let InlineArgs {
            path,
            text,
            offset,
            all,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let name = match project.prepare_inline(&file, offset) {
            Inlining::Target { name, .. } => name,
            Inlining::Problem(problem) => return Ok(json!({ "problem": problem })),
            Inlining::Nothing => return Ok(Value::Null),
        };
        Ok(match project.inline(&file, offset, all) {
            Ok(inlined) => change_set(&inlined, "java.inline.title", json!({ "name": name })),
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `prepareChangeSignature` of the language service (`{path, text, offset}`): the
    /// signature of the method named at `offset`, `{name, returnType, parameters: [{name,
    /// type}], methods}` (`methods` how many declarations change with it); `{problem}`; `null`.
    pub fn prepare_signature(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.prepare_signature(&file, offset) {
            Signing::Method(signature) => json!({
                "name": signature.name,
                "returnType": signature.return_type,
                "parameters": signature
                    .parameters
                    .iter()
                    .map(|p| json!({ "name": p.name, "type": p.type_name }))
                    .collect::<Vec<_>>(),
                "methods": signature.methods,
            }),
            Signing::Problem(problem) => json!({ "problem": problem }),
            Signing::Nothing => Value::Null,
        })
    }

    /// `changeSignature` of the language service (`{path, text, offset, signature: {name,
    /// returnType, parameters: [{name, type, from, default}]}}`, `from` the index of the
    /// parameter it was or `null` for a new one, `default` what calls pass for it): the change
    /// set, or `{problem}`.
    pub fn change_signature(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct Parameter {
            name: String,
            #[serde(rename = "type")]
            type_name: String,
            #[serde(default)]
            from: Option<usize>,
            #[serde(default)]
            default: String,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Asked {
            name: String,
            return_type: String,
            parameters: Vec<Parameter>,
        }
        #[derive(Deserialize)]
        struct ChangeArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            signature: Asked,
        }
        let ChangeArgs {
            path,
            text,
            offset,
            signature,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let new = NewSignature {
            name: signature.name.trim().to_string(),
            return_type: signature.return_type.trim().to_string(),
            parameters: signature
                .parameters
                .into_iter()
                .map(|p| NewParameter {
                    name: p.name.trim().to_string(),
                    type_name: p.type_name.trim().to_string(),
                    from: p.from,
                    default: p.default,
                })
                .collect(),
        };
        let name = new.name.clone();
        Ok(match project.change_signature(&file, offset, &new) {
            Ok(changed) => change_set(&changed, "java.signature.title", json!({ "name": name })),
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `prepareMove` of the language service: what a move at `offset` moves, `{kind, name,
    /// from, packages}` (`kind` `class` or `package`; `packages` those of the project, to
    /// choose from); `{problem}`; `null` when nothing.
    pub fn prepare_move(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        Ok(match project.prepare_move(&file, offset) {
            Moving::Subject {
                kind,
                name,
                from,
                packages,
            } => {
                json!({ "kind": kind, "name": name, "from": from, "packages": packages })
            }
            Moving::Problem(problem) => json!({ "problem": problem }),
            Moving::Nothing => Value::Null,
        })
    }

    /// `move` of the language service (`{path, text, offset, target}` or, instead of the
    /// package `target`, `folder`: the folder to move to): the change set that moves what
    /// `prepareMove` names there, or `{problem}`.
    pub fn move_to(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct MoveArgs {
            path: PathBuf,
            text: String,
            offset: usize,
            #[serde(default)]
            target: Option<String>,
            #[serde(default)]
            folder: Option<PathBuf>,
        }
        let MoveArgs {
            path,
            text,
            offset,
            target,
            folder,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(path, text);
        let (title, name) = match project.prepare_move(&file, offset) {
            Moving::Subject {
                kind: "package",
                name,
                ..
            } => ("java.move.package.title", name),
            Moving::Subject { name, .. } => ("java.move.class.title", name),
            Moving::Problem(problem) => return Ok(json!({ "problem": problem })),
            Moving::Nothing => return Ok(Value::Null),
        };
        let target = match (target, folder) {
            (Some(target), _) => target.trim().to_string(),
            (None, Some(folder)) => match project.package_in(&file, &folder) {
                Ok(package) => package,
                Err(problem) => return Ok(json!({ "problem": problem })),
            },
            (None, None) => return Ok(json!({ "problem": "java.move.invalid-package" })),
        };
        Ok(match project.move_to(&file, offset, &target) {
            Ok(moved) => change_set(&moved, title, json!({ "name": name, "to": target })),
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `moveFolder` of the language service (`{path, text, from, to}`, `path` a file in the
    /// folder `from`): the change set of the packages in it, `{problem}`, or `null` when none
    /// changes its name.
    pub fn move_folder(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct FolderArgs {
            path: PathBuf,
            text: String,
            from: PathBuf,
            to: PathBuf,
        }
        let args: FolderArgs = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&args.path) else {
            return Ok(Value::Null);
        };
        let project = self.project(&root, sources)?;
        let file = self.parse(args.path, args.text);
        Ok(match project.move_folder(&file, &args.from, &args.to) {
            Ok(Some(moved)) => {
                let names = moved.names.first().cloned().unwrap_or_default();
                let params = json!({ "name": names.0, "to": names.1 });
                change_set(&moved, "java.move.package.title", params)
            }
            Ok(None) => Value::Null,
            Err(problem) => json!({ "problem": problem }),
        })
    }

    /// `typeHierarchy` or `callHierarchy` (`{path, text, offset}`): the top of the hierarchy at
    /// `offset`; or, with `{item, direction}`, what is in `direction` of an item it answered.
    /// Each item keeps the file first asked about as `origin`, which names its project.
    pub fn hierarchy(&self, calls: bool, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct Children {
            item: Value,
            direction: String,
        }
        let invalid = |e: serde_json::Error| {
            Error::new("plugin.params.invalid").with("reason", e.to_string())
        };
        let (origin, nodes) = if args.get("item").is_some() {
            let Children { item, direction } = serde_json::from_value(args).map_err(invalid)?;
            let origin: PathBuf =
                serde_json::from_value(item["origin"].clone()).map_err(invalid)?;
            let node: HierarchyNode = serde_json::from_value(item).map_err(invalid)?;
            let Some(root) = self.root_of(&origin) else {
                return Ok(Value::Array(Vec::new()));
            };
            let project = self.project(&root, sources)?;
            (origin, project.hierarchy_children(&node, &direction))
        } else {
            let PlaceArgs { path, text, offset } = serde_json::from_value(args).map_err(invalid)?;
            let Some(root) = self.root_of(&path) else {
                return Ok(Value::Array(Vec::new()));
            };
            let project = self.project(&root, sources)?;
            let file = self.parse(path.clone(), text);
            let nodes = if calls {
                project.call_hierarchy(&file, offset)
            } else {
                project.type_hierarchy(&file, offset)
            };
            (path, nodes)
        };
        let mut answer = serde_json::to_value(nodes)
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?;
        for node in answer.as_array_mut().into_iter().flatten() {
            node["origin"] = Value::from(origin.to_string_lossy().into_owned());
        }
        Ok(answer)
    }

    /// `hover` (`{path, text, offset}`): what to show about the name at `offset`, from the
    /// project's model as last made; `null` while it is being made, or for a name the sources
    /// do not declare.
    pub fn hover(&self, args: Value) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(project) = self.ready(&path) else {
            return Ok(Value::Null);
        };
        let file = self.parse(path, text);
        serde_json::to_value(project.hover(&file, offset))
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
    }

    /// `completion` (`{path, text, offset, trigger}`): the names that can be written at
    /// `offset`, `{items}`, from the project's model as last made; none while it is being made.
    pub fn complete(&self, args: Value) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let found = match self.ready(&path) {
            Some(project) => project.completions(&self.parse(path, text), offset),
            None => Default::default(),
        };
        Ok(serde_json::to_value(found).unwrap_or_default())
    }

    /// `signatureHelp` (`{path, text, offset, trigger}`): what the call whose argument list
    /// holds `offset` may mean, `{signatures, active}`; `null` outside one, while the model is
    /// being made, or where what it calls is not known.
    pub fn signature_help(&self, args: Value) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(project) = self.ready(&path) else {
            return Ok(Value::Null);
        };
        let file = self.parse(path, text);
        serde_json::to_value(project.signature_help(&file, offset))
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
    }

    /// `inlayHints` (`{path, text, start, end}`): the parameter names shown before the
    /// literal arguments in `start..end`; none while the model is being made.
    pub fn inlay_hints(&self, args: Value) -> Result<Value> {
        let RangeArgs {
            path,
            text,
            start,
            end,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let hints = match self.ready(&path) {
            Some(project) => project.inlay_hints(&self.parse(path, text), start, end),
            None => Vec::new(),
        };
        serde_json::to_value(hints)
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
    }

    /// `generateActions` (`{path, text, offset}`): what Edit > Generate can generate at
    /// `offset`; none while the model is being made.
    pub fn generate_actions(&self, args: Value) -> Result<Value> {
        let PlaceArgs { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let actions = match self.ready(&path) {
            Some(project) => project.generate_actions(&self.parse(path, text), offset),
            None => Vec::new(),
        };
        serde_json::to_value(actions)
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
    }

    /// `generate` (`{path, text, offset, action, members}`): the edits that generate `action`
    /// for `members`, `{edits, cursor}`, or `{reason}`.
    pub fn generate(&self, args: Value) -> Result<Value> {
        let GenerateArgs {
            path,
            text,
            offset,
            action,
            members,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(project) = self.ready(&path) else {
            return Ok(serde_json::json!({ "reason": "java.generate.not-ready" }));
        };
        let file = self.parse(path, text);
        serde_json::to_value(project.generate(&file, offset, &action, &members))
            .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
    }

    /// The model service's `annotated` (`{path, annotations, text?}`): the annotated types of
    /// the sources of the project `path` is in (see [`Project::annotated`]), `{types}`, with the
    /// file at `path` read from `text` when given (the editor's copy); none when `path` is in
    /// no open project.
    ///
    /// [`Project::annotated`]: devforge_java_ide::Project::annotated
    pub fn annotated(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            path: PathBuf,
            annotations: Vec<String>,
            text: Option<String>,
        }
        let Args {
            path,
            annotations,
            text,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(serde_json::json!({ "types": [] }));
        };
        let project = self.project(&root, sources)?;
        let wanted = |name: &str| annotations.iter().any(|a| a == name);
        let types = match text {
            Some(text) => project.annotated_as_of(&self.parse(path, text), &wanted),
            None => project.annotated(&wanted),
        };
        Ok(serde_json::json!({ "types": types }))
    }

    /// The model service's `types` (`{path, names, text?}`): the types of the sources of the
    /// project `path` is in with binary names among `names` (see [`Project::named`]), `{types}`,
    /// the file at `path` read from `text` when given; none when `path` is in no open project.
    ///
    /// [`Project::named`]: devforge_java_ide::Project::named
    pub fn types(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            path: PathBuf,
            names: Vec<String>,
            text: Option<String>,
        }
        let Args { path, names, text } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(serde_json::json!({ "types": [] }));
        };
        let project = self.project(&root, sources)?;
        let types = match text {
            Some(text) => project.named_as_of(&self.parse(path, text), &names),
            None => project.named(&names),
        };
        Ok(serde_json::json!({ "types": types }))
    }

    /// The model service's `packages` (`{path}`): the types of the sources of the project `path`
    /// is in that are no members of others, `{packages: [{name, types: [{name, path}]}]}`;
    /// none when `path` is in no open project.
    pub fn packages(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            path: PathBuf,
        }
        let Args { path } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(serde_json::json!({ "packages": [] }));
        };
        let packages: Vec<Value> = self
            .project(&root, sources)?
            .packages()
            .into_iter()
            .map(|(name, types)| {
                let types: Vec<Value> = types
                    .into_iter()
                    .map(|(name, path)| serde_json::json!({ "name": name, "path": path }))
                    .collect();
                serde_json::json!({ "name": name, "types": types })
            })
            .collect();
        Ok(serde_json::json!({ "packages": packages }))
    }

    /// The model service's `extending` (`{path, classes, text?}`): the types of the sources of
    /// the project `path` is in below one of `classes` (see [`Project::extending`]), `{types}`,
    /// the file at `path` read from `text` when given; none when `path` is in no open project.
    ///
    /// [`Project::extending`]: devforge_java_ide::Project::extending
    pub fn extending(&self, args: Value, sources: &dyn Sources) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            path: PathBuf,
            classes: Vec<String>,
            text: Option<String>,
        }
        let Args {
            path,
            classes,
            text,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let Some(root) = self.root_of(&path) else {
            return Ok(serde_json::json!({ "types": [] }));
        };
        let project = self.project(&root, sources)?;
        let types = match text {
            Some(text) => project.extending_as_of(&self.parse(path, text), &classes),
            None => project.extending(&classes),
        };
        Ok(serde_json::json!({ "types": types }))
    }

    /// The open project `path` is in: the innermost.
    fn root_of(&self, path: &Path) -> Option<PathBuf> {
        lock(&self.opened)
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
            .cloned()
    }

    /// The project at `root`, made or brought up to date with its sources.
    pub(crate) fn project(&self, root: &Path, sources: &dyn Sources) -> Result<Arc<Project>> {
        loop {
            if let Some(project) = self.attempt(root, sources)? {
                return Ok(project);
            }
        }
    }

    /// [`Self::project`]; `None` when the project's model changed before it was made, which
    /// is then given up: reading a large build changes it several times in a row.
    fn attempt(&self, root: &Path, sources: &dyn Sources) -> Result<Option<Arc<Project>>> {
        let slot = Arc::clone(lock(&self.models).entry(root.to_path_buf()).or_default());
        let current = || {
            lock(&self.models)
                .get(root)
                .is_some_and(|now| Arc::ptr_eq(now, &slot))
        };
        let mut model = lock(&slot);
        if model.is_none() {
            if !current() {
                return Ok(None);
            }
            let augmenter = self.augmenter.get().cloned();
            *model = Model::new(root, sources, augmenter, &self.libraries, &current)?;
            self.libraries.prune();
        }
        Ok(model.as_mut().and_then(|model| model.refresh(&current)))
    }
}

/// A project's sources, and the classes they compile against.
struct Model {
    /// The folders its sources are in, and whether build output is to be skipped in them.
    roots: Vec<(PathBuf, bool)>,
    /// The JDK's and the libraries' classes.
    base: ClassSet,
    /// What `base` was put together from, kept for the next model.
    _libraries: Vec<Arc<ClassSet>>,
    /// Each source file, as last read, by when it changed.
    files: HashMap<PathBuf, (Option<SystemTime>, Arc<SourceFile>)>,
    project: Option<Arc<Project>>,
    augmenter: Option<Arc<dyn Augmenter>>,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Model")
            .field("roots", &self.roots)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

/// The local path of a model path (`file:///…`); `None` for other schemes.
fn local(path: &str) -> Option<PathBuf> {
    let rest = path.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    if cfg!(windows) && bytes.len() > 2 && bytes[0] == b'/' && bytes[2] == b':' {
        return Some(PathBuf::from(&rest[1..]));
    }
    Some(PathBuf::from(rest))
}

/// The Java source roots and the jars of the Java modules of `workspace`'s project.
fn read_model(project: &Value) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut roots, mut jars) = (Vec::new(), Vec::new());
    let empty = serde_json::Map::new();
    let modules = project["modules"].as_object().unwrap_or(&empty);
    let libraries = project["libraries"].as_object().unwrap_or(&empty);
    for module in modules
        .values()
        .filter(|m| m["kind"].as_str() == Some("java"))
    {
        for content in module["contentRoots"].as_array().into_iter().flatten() {
            for source in content["sourceRoots"].as_array().into_iter().flatten() {
                let java = matches!(source["kind"].as_str(), Some("main" | "test"));
                if let (true, Some(path)) = (java, source["path"].as_str().and_then(local))
                    && !roots.contains(&path)
                {
                    roots.push(path);
                }
            }
        }
        for dependency in module["dependencies"].as_array().into_iter().flatten() {
            if dependency["target"]["kind"].as_str() != Some("library") {
                continue;
            }
            let library = dependency["target"]["name"]
                .as_str()
                .and_then(|name| libraries.get(name));
            for jar in library
                .and_then(|l| l["classes"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|jar| jar.as_str().and_then(local))
            {
                if !jars.contains(&jar) {
                    jars.push(jar);
                }
            }
        }
    }
    (roots, jars)
}

impl Model {
    /// `None` when `current` says it is no longer wanted.
    fn new(
        root: &Path,
        sources: &dyn Sources,
        augmenter: Option<Arc<dyn Augmenter>>,
        libraries: &Libraries,
        current: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Self>> {
        let workspace = sources.workspace(root)?;
        let (source_roots, jars) = read_model(&workspace["project"]);
        let roots = if source_roots.is_empty() {
            vec![(root.to_path_buf(), true)]
        } else {
            source_roots.into_iter().map(|r| (r, false)).collect()
        };
        let jdk = sources.jdk(root);
        let Some((base, parts)) = libraries.classes(jdk.as_deref(), &jars, current) else {
            return Ok(None);
        };
        Ok(Some(Self {
            roots,
            base,
            _libraries: parts,
            files: HashMap::new(),
            project: None,
            augmenter,
        }))
    }

    /// The project with its sources as they are on disk now: files changed since they were
    /// read are read again, and the project made anew when any changed. `None` when `current`
    /// says it is no longer wanted.
    fn refresh(&mut self, current: &dyn Fn() -> bool) -> Option<Arc<Project>> {
        let mut found: HashMap<PathBuf, Option<SystemTime>> = HashMap::new();
        for (root, skip) in &self.roots {
            java_files(root, *skip, &mut found);
        }
        let mut changed = self.files.len() != found.len()
            || self.files.keys().any(|path| !found.contains_key(path));
        self.files.retain(|path, _| found.contains_key(path));
        for (path, modified) in found {
            if self
                .files
                .get(&path)
                .is_some_and(|(known, _)| known.is_some() && *known == modified)
            {
                continue;
            }
            if !current() {
                // What was read so far is not in the project.
                self.project = None;
                return None;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            changed = true;
            let file = Arc::new(augmented(
                self.augmenter.as_ref(),
                SourceFile::parse(path.clone(), text),
            ));
            self.files.insert(path, (modified, file));
        }
        match &self.project {
            Some(project) if !changed => Some(Arc::clone(project)),
            _ => {
                let mut files: Vec<Arc<SourceFile>> =
                    self.files.values().map(|(_, f)| Arc::clone(f)).collect();
                files.sort_by(|a, b| a.path.cmp(&b.path));
                let project = Arc::new(Project::new(self.base.clone(), files));
                self.project = Some(Arc::clone(&project));
                Some(project)
            }
        }
    }
}

/// The Java files under `dir`, with when they changed; hidden folders are left out, and
/// build output too when `skip`.
fn java_files(dir: &Path, skip: bool, found: &mut HashMap<PathBuf, Option<SystemTime>>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if name.starts_with('.') || (skip && SKIPPED.contains(&name.as_ref())) {
                continue;
            }
            java_files(&entry.path(), skip, found);
        } else if kind.is_file() && name.ends_with(".java") {
            let modified = entry.metadata().ok().and_then(|m| m.modified().ok());
            found.insert(entry.path(), modified);
        }
    }
}

#[cfg(test)]
#[path = "navigation_test.rs"]
mod tests;

/// The identifier at byte `offset` of `text`, or just before it.
fn rename_name(text: &str, offset: usize) -> Option<&str> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let offset = offset.min(text.len());
    if !text.is_char_boundary(offset) {
        return None;
    }
    let start = text[..offset].rfind(|c| !part(c)).map_or(0, |at| at + 1);
    let end = text[offset..]
        .find(|c| !part(c))
        .map_or(text.len(), |at| offset + at);
    (start < end).then(|| &text[start..end])
}

/// A rename or a move as a change set (see `devforge_refactor::ChangeSet`): the edits of each file, then
/// the file named after a renamed class moved.
/// What `prepareExtract` and `extract` are asked with.
struct ExtractArgs {
    path: PathBuf,
    text: String,
    start: usize,
    end: usize,
    kind: ExtractKind,
    name: String,
    all: bool,
}

fn extract_args(args: Value) -> Result<ExtractArgs> {
    #[derive(Deserialize)]
    struct Raw {
        path: PathBuf,
        text: String,
        start: usize,
        end: usize,
        kind: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        all: bool,
    }
    let raw: Raw = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    let kind = ExtractKind::parse(&raw.kind)
        .ok_or_else(|| Error::new("plugin.params.invalid").with("reason", raw.kind.as_str()))?;
    Ok(ExtractArgs {
        path: raw.path,
        text: raw.text,
        start: raw.start,
        end: raw.end,
        kind,
        name: raw.name,
        all: raw.all,
    })
}

/// Message parameters as an object.
fn params(params: &[(&'static str, String)]) -> Value {
    Value::Object(
        params
            .iter()
            .map(|(key, value)| ((*key).to_string(), json!(value)))
            .collect(),
    )
}

fn change_set(rename: &Rename, title: &str, title_params: Value) -> Value {
    let mut changes: Vec<Value> = Vec::new();
    let mut at = 0;
    while at < rename.edits.len() {
        let path = &rename.edits[at].path;
        let mut edits = Vec::new();
        while at < rename.edits.len() && &rename.edits[at].path == path {
            let edit = &rename.edits[at];
            edits.push(json!({
                "start": edit.start,
                "end": edit.end,
                "old": edit.old,
                "text": edit.text,
                "category": edit.category,
            }));
            at += 1;
        }
        changes.push(json!({ "path": path, "kind": "edit", "edits": edits }));
    }
    for (from, to) in &rename.moved {
        changes.push(json!({ "path": from, "kind": "move", "to": to }));
    }
    for path in &rename.deleted {
        changes.push(json!({ "path": path, "kind": "delete" }));
    }
    let conflicts: Vec<Value> = rename
        .conflicts
        .iter()
        .map(|conflict| {
            let params: serde_json::Map<String, Value> = conflict
                .params
                .iter()
                .map(|(key, value)| ((*key).to_string(), json!(value)))
                .collect();
            let mut found = json!({
                "severity": conflict.severity,
                "key": conflict.key,
                "params": params,
            });
            if let Some(place) = &conflict.at {
                found["path"] = json!(place.path);
                found["start"] = json!(place.start);
                found["end"] = json!(place.end);
            }
            found
        })
        .collect();
    json!({
        "title": title,
        "titleParams": title_params,
        "changes": changes,
        "conflicts": conflicts,
        "names": pairs(rename.names.iter(), |name| json!(name)),
        "folders": pairs(rename.folders.iter(), |folder| json!(folder)),
    })
}

/// Each of `list` as `{from, to}`.
fn pairs<'a, T: 'a>(
    list: impl Iterator<Item = &'a (T, T)>,
    shown: impl Fn(&T) -> Value,
) -> Vec<Value> {
    list.map(|(from, to)| json!({ "from": shown(from), "to": shown(to) }))
        .collect()
}
