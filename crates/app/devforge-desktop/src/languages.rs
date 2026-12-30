//! The languages plugins declare without code, by contributing to [`LANGUAGE_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.language"]]
//! id = "java"
//! extensions = [".java"]
//! lineComments = ["//"]
//! blockComments = [["/*", "*/"]]
//! strings = ['"""', '"', "'"]
//! escape = "\\"
//! wordChars = "_$"
//! tabs = true
//! product = "Java"
//! sourceFolders = ["java"]
//! namedIn = [".java", ".xml"]
//! importedIn = [".scala"]
//! artifactsIn = ["pom.xml", ".gradle"]
//! nameFolders = ["META-INF"]
//! dependencyFolders = ["deps"]
//! outputFolders = ["_build"]
//! generatedFolders = ["generated-sources"]
//! ```
//!
//! A language names the files that are of it (`extensions`, `filenames`, matched ignoring
//! case) and how its comments and strings are written, and which characters besides letters
//! and digits its names hold (`_` when it does not say). The id index reads files with it, so
//! that a search for the uses of a name knows a name in code from one in a comment or a string.
//! `tabs` is for languages whose lines are indented with tabs whatever the user's editor
//! settings say, as a makefile's have to be; an editor asks with `language/indentation {path}`
//! (`{tabs, comments: {line, block}}`: also how comments are written there, or null).
//!
//! `product` is shown to the user, as it is. The folders below one called as in `sourceFolders` name
//! packages. When something of the language with a full name (`a.b.C`) is renamed, the files that
//! end as in `namedIn` are searched for that name, and those of `importedIn`, which import it, for
//! the simple one too. Files that end as in `artifactsIn` also name published artifacts, which
//! look the same and stay; files in `nameFolders`, at most one folder deeper, may be called by full
//! names. What is in `dependencyFolders` is never taken for the project's own files, what is in
//! `outputFolders` not when Git ignores them, except for `generatedFolders` in them
//! (see [`crate::own_files`]). `languages/list` answers `{languages: [{id, name, extensions}]}`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId, Result};
use devforge_index::{IdLanguage, IdSyntax};
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::file_styles::FileStyles;
use crate::own_files::Folders;
use crate::sessions::{from_value, lock};

pub const LANGUAGE_POINT: &str = "org.devlive.devforge.platform.language";

/// A language a plugin declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageDef {
    pub plugin: PluginId,
    pub id: String,
    pub language: IdLanguage,
    /// Whether its files are indented with tabs.
    pub tabs: bool,
    /// What the user reads.
    pub name: String,
    pub source_folders: Vec<String>,
    /// The endings of files with full names of it, and of those that import them.
    pub named_in: Vec<String>,
    pub imported_in: Vec<String>,
    pub artifacts_in: Vec<String>,
    pub name_folders: Vec<String>,
    pub folders: Folders,
}

/// The endings of files, without dots, that write full names of any language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameFiles {
    pub full: BTreeSet<String>,
    /// Those of `full` that also write the simple name, after an import.
    pub short: BTreeSet<String>,
    /// How the names of files end, in lower case, that name artifacts too.
    pub artifacts: BTreeSet<String>,
    /// Folders whose files are called by full names.
    pub folders: BTreeSet<String>,
}

/// `id` as a name: with a capital letter.
fn capital(id: &str) -> String {
    let mut chars = id.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LanguagePayload {
    id: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    line_comments: Vec<String>,
    #[serde(default)]
    block_comments: Vec<(String, String)>,
    #[serde(default)]
    strings: Vec<String>,
    escape: Option<String>,
    word_chars: Option<String>,
    #[serde(default)]
    tabs: bool,
    product: Option<String>,
    #[serde(default)]
    source_folders: Vec<String>,
    #[serde(default)]
    named_in: Vec<String>,
    #[serde(default)]
    imported_in: Vec<String>,
    #[serde(default)]
    artifacts_in: Vec<String>,
    #[serde(default)]
    name_folders: Vec<String>,
    #[serde(default)]
    dependency_folders: BTreeSet<String>,
    #[serde(default)]
    output_folders: BTreeSet<String>,
    #[serde(default)]
    generated_folders: BTreeSet<String>,
}

/// The language `plugin` declares in `payload`.
pub fn language_def(plugin: &PluginId, payload: &Value) -> Result<LanguageDef> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", LANGUAGE_POINT)
            .with("reason", reason)
    };
    let parsed: LanguagePayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    if parsed.id.trim().is_empty() {
        return Err(invalid("id is empty".into()));
    }
    if parsed.extensions.is_empty() && parsed.filenames.is_empty() {
        return Err(invalid("no extensions or filenames".into()));
    }
    let endings = [&parsed.extensions, &parsed.named_in, &parsed.imported_in];
    if let Some(extension) = endings.into_iter().flatten().find(|e| !e.starts_with('.')) {
        return Err(invalid(format!(
            "extension {extension} does not start with a dot"
        )));
    }
    let delimiters = parsed
        .line_comments
        .iter()
        .chain(parsed.strings.iter())
        .chain(parsed.block_comments.iter().flat_map(|(o, c)| [o, c]));
    for delimiter in delimiters {
        if delimiter.is_empty() || delimiter.chars().any(char::is_whitespace) {
            return Err(invalid(format!(
                "delimiter {delimiter:?} is empty or has spaces"
            )));
        }
    }
    let escape = match parsed.escape.as_deref() {
        None => None,
        Some(text) => match text.as_bytes() {
            [byte] if byte.is_ascii_punctuation() => Some(*byte),
            _ => return Err(invalid(format!("escape {text:?} is not one ASCII sign"))),
        },
    };
    let word_chars = match parsed.word_chars {
        None => Vec::new(),
        Some(chars) => {
            if chars.is_empty() || !chars.bytes().all(|b| b.is_ascii_punctuation()) {
                return Err(invalid(format!("wordChars {chars:?} are not ASCII signs")));
            }
            chars.into_bytes()
        }
    };
    Ok(LanguageDef {
        plugin: plugin.clone(),
        name: parsed.product.unwrap_or_else(|| capital(&parsed.id)),
        id: parsed.id,
        tabs: parsed.tabs,
        source_folders: parsed.source_folders,
        named_in: parsed.named_in,
        imported_in: parsed.imported_in,
        artifacts_in: parsed.artifacts_in,
        name_folders: parsed.name_folders,
        folders: Folders {
            dependencies: parsed.dependency_folders,
            output: parsed.output_folders,
            generated: parsed.generated_folders,
        },
        language: IdLanguage {
            extensions: parsed.extensions,
            filenames: parsed.filenames,
            syntax: IdSyntax {
                line_comments: parsed.line_comments,
                block_comments: parsed.block_comments,
                strings: parsed.strings,
                escape,
                word_chars,
            },
        },
    })
}

type Listener = Arc<dyn Fn() + Send + Sync>;

/// The languages plugins declare; what listens hears when they change.
#[derive(Default)]
pub struct Languages {
    defs: Mutex<Vec<LanguageDef>>,
    listeners: Mutex<Vec<Listener>>,
}

impl std::fmt::Debug for Languages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Languages")
            .field("defs", &lock(&self.defs).len())
            .finish_non_exhaustive()
    }
}

impl Languages {
    pub fn add(&self, def: LanguageDef) {
        lock(&self.defs).push(def);
        self.changed();
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let removed = {
            let mut defs = lock(&self.defs);
            let before = defs.len();
            defs.retain(|def| def.plugin != *plugin);
            defs.len() != before
        };
        if removed {
            self.changed();
        }
    }

    /// Calls `listener` whenever the languages change.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        lock(&self.listeners).push(Arc::new(listener));
    }

    /// The languages, in an order that does not depend on the order plugins started in: by
    /// plugin, then id.
    pub fn languages(&self) -> Vec<IdLanguage> {
        self.sorted().into_iter().map(|def| def.language).collect()
    }

    /// What users call the language `id`, when it is declared.
    pub fn product(&self, id: &str) -> Option<String> {
        self.sorted()
            .into_iter()
            .find(|def| def.id == id)
            .map(|def| def.name)
    }

    fn sorted(&self) -> Vec<LanguageDef> {
        let mut defs = lock(&self.defs).clone();
        defs.sort_by(|a, b| (a.plugin.as_str(), &a.id).cmp(&(b.plugin.as_str(), &b.id)));
        defs
    }

    /// The names of folders below which folders name packages.
    pub fn source_folders(&self) -> BTreeSet<String> {
        let defs = lock(&self.defs);
        let folders = defs.iter().flat_map(|def| def.source_folders.iter());
        folders.cloned().collect()
    }

    /// The files that write full names.
    pub fn name_files(&self) -> NameFiles {
        let ending = |e: &String| e.trim_start_matches('.').to_lowercase();
        let mut files = NameFiles::default();
        for def in lock(&self.defs).iter() {
            files.full.extend(def.named_in.iter().map(ending));
            files.short.extend(def.imported_in.iter().map(ending));
            let lower = def.artifacts_in.iter().map(|end| end.to_lowercase());
            files.artifacts.extend(lower);
            files.folders.extend(def.name_folders.iter().cloned());
        }
        files.full.extend(files.short.iter().cloned());
        files
    }

    /// The folders that hold no files of a project's own.
    pub fn folders(&self) -> Folders {
        let mut all = Folders::default();
        for def in lock(&self.defs).iter() {
            all.extend(&def.folders);
        }
        all
    }

    /// `text` as a comment of the language of `path`.
    pub fn comment(&self, path: &Path, text: &str) -> String {
        match self.comments_at(path) {
            (Some(line), _) => format!("{line} {text}"),
            (None, Some((open, close))) => format!("{open} {text} {close}"),
            (None, None) => format!("// {text}"),
        }
    }

    /// Each language once, by name, as `languages/list` answers.
    fn listed(&self) -> Value {
        let mut listed: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
        for def in self.sorted() {
            let (_, extensions) = listed.entry(def.id).or_insert((def.name, Vec::new()));
            for extension in def.language.extensions {
                if !extensions.contains(&extension) {
                    extensions.push(extension);
                }
            }
        }
        let mut listed: Vec<_> = listed.into_iter().collect();
        listed.sort_by_key(|(_, (name, _))| name.to_lowercase());
        let listed = listed.into_iter().map(
            |(id, (name, extensions))| json!({ "id": id, "name": name, "extensions": extensions }),
        );
        json!({ "languages": listed.collect::<Vec<_>>() })
    }

    /// Whether the file at `path` is of a language indented with tabs.
    pub fn tabs_at(&self, path: &Path) -> bool {
        let path = &*devforge_base::path::treated(path);
        let defs = lock(&self.defs);
        defs.iter().any(|def| def.tabs && def.language.is_of(path))
    }

    /// How comments are written in the file at `path`: before a line, and around text.
    pub fn comments_at(&self, path: &Path) -> (Option<String>, Option<(String, String)>) {
        let path = &*devforge_base::path::treated(path);
        for language in self.languages().iter().filter(|l| l.is_of(path)) {
            let line = language.syntax.line_comments.first().cloned();
            let block = language.syntax.block_comments.first().cloned();
            if line.is_some() || block.is_some() {
                return (line, block);
            }
        }
        (None, None)
    }

    /// Adds `languages/list` and `language/indentation` to `router`: for the latter what the project's rules say, else the
    /// language, else nothing, which leaves it to the user's settings.
    pub fn serve(self: &Arc<Self>, styles: &Arc<FileStyles>, router: &mut Router) -> Result<()> {
        #[derive(Deserialize)]
        struct Args {
            path: PathBuf,
        }
        let list = Arc::clone(self);
        router.request("languages/list", move |_params, _context| Ok(list.listed()))?;
        let (this, styles) = (Arc::clone(self), Arc::clone(styles));
        router.request("language/indentation", move |params, _context| {
            let Args { path } = from_value(params)?;
            let (line, block) = this.comments_at(&path);
            let comments = json!({ "line": line, "block": block });
            let mut indentation = styles.of(&path).indentation;
            if indentation.tabs.is_none() && this.tabs_at(&path) {
                indentation.tabs = Some(true);
            }
            Ok(json!({ "indentation": indentation, "comments": comments }))
        })?;
        Ok(())
    }

    fn changed(&self) {
        let listeners = lock(&self.listeners).clone();
        for listener in listeners {
            listener();
        }
    }
}

#[cfg(test)]
#[path = "languages_test.rs"]
mod tests;
