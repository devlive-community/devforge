//! Context for AI requests: what mentions bring (`@file`, `@folder`, `@symbol` and those plugins
//! add through `aiContextProvider`), with what the editor sends itself (`@selection`,
//! `@run`), kept home by the ignore rules and cut to the budget.
//!
//! A plugin's provider declares `{id, mention, title, impl, argument?, network?}`; its code
//! answers `provide {mention, argument, workspace}` (the argument is the rest of the line when
//! the mention was written without a colon) with pieces of context
//! ([`devforge_ai::ContextItem`]). A provider reaching the network (as `@web`) works only where
//! the AI policy lets AI fetch pages.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use devforge_ai::{ContextItem, Origin, Priority, budget};
use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_egress::Egress;
use crate::ai_paths::kept_home;
use crate::sessions::{from_value, to_value};

pub const AI_CONTEXT_POINT: &str = "org.devlive.devforge.platform.aiContextProvider";
/// The method of a context provider's code.
const PROVIDE: &str = "provide";
const PROVIDE_TIMEOUT: Duration = Duration::from_secs(30);
/// The largest file a mention reads.
const FILE_LIMIT: u64 = 1 << 20;
/// What `@folder` lists at most.
const FOLDER_ENTRIES: usize = 400;
const FOLDER_DEPTH: usize = 4;
/// The lines `@symbol` shows from a declaration on, and its matches at most.
const SYMBOL_LINES: usize = 40;
const SYMBOL_MATCHES: usize = 3;

/// The mentions the platform answers, and those the editor fills in itself.
const CORE_MENTIONS: [&str; 5] = ["file", "folder", "symbol", "problems", "resource"];
const CLIENT_MENTIONS: [&str; 2] = ["selection", "run"];

/// A context provider a plugin declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextProviderDef {
    pub plugin: PluginId,
    pub id: String,
    /// The word after `@`.
    pub mention: String,
    pub title: String,
    pub implementation: String,
    /// The text key of what the mention takes after it, if it takes something.
    pub argument: Option<String>,
    pub network: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    id: String,
    mention: String,
    title: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    argument: Option<String>,
    #[serde(default)]
    network: bool,
}

fn word(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// An `aiContextProvider` extension of `manifest`.
pub fn provider_def(manifest: &Manifest, payload: &Value) -> Result<ContextProviderDef> {
    let plugin = manifest.id();
    let invalid = |reason: &str| {
        Error::new("plugin.extension.invalid")
            .with("plugin", plugin.as_str())
            .with("point", AI_CONTEXT_POINT)
            .with("reason", reason)
    };
    let payload: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(&e.to_string()))?;
    if !word(&payload.mention) {
        return Err(invalid("a mention of lowercase letters, digits and dashes"));
    }
    if CORE_MENTIONS
        .iter()
        .chain(CLIENT_MENTIONS.iter())
        .any(|m| *m == payload.mention)
    {
        return Err(invalid("a mention the platform does not answer itself"));
    }
    Ok(ContextProviderDef {
        id: format!("{plugin}.{}", payload.id),
        plugin: plugin.clone(),
        mention: payload.mention,
        title: payload.title,
        implementation: payload.implementation,
        argument: payload.argument,
        network: payload.network,
    })
}

/// A mention the chat can offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionKind {
    pub mention: String,
    /// A text key, the plugin's for plugin mentions.
    pub title: String,
    /// The plugin answering it; none for the platform's and the editor's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginId>,
    /// Whether the editor fills it in rather than the platform.
    pub client: bool,
    /// The text key of what it takes after it, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub argument: Option<String>,
    pub network: bool,
}

/// A mention to resolve.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    pub mention: String,
    #[serde(default)]
    pub argument: Option<String>,
    /// The rest of the line after a mention written without an argument: people write
    /// `@file a.yml` too, and only what names something is taken for one.
    #[serde(default)]
    pub after: Option<String>,
}

impl Mention {
    /// The first word after it, without the punctuation closing a sentence.
    fn next_word(&self) -> Option<&str> {
        let word = self
            .after
            .as_deref()?
            .split(|c: char| c.is_whitespace() || "，。、；：！？（）【】「」『』".contains(c))
            .next()?
            .trim_end_matches([',', '.', ';', ':', '!', '?', ')', ']']);
        (!word.is_empty()).then_some(word)
    }
}

/// Whether `path` stays below the folder it is taken from.
fn stays_inside(path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync;
type Reader = dyn Fn(&Path) -> Option<String> + Send + Sync;
/// A declaration's file (absolute) and byte offset, for a name.
pub type SymbolFinder = dyn Fn(&Path, &str, usize) -> Vec<(String, PathBuf, u32)> + Send + Sync;
/// The problems of a project's open files as text, those of ignored files left out.
type ProblemTeller = dyn Fn(&Path, &devforge_ai::Ignore) -> String + Send + Sync;

/// The context providers, and the resolving of mentions.
#[derive(Default)]
pub struct AiContext {
    providers: RwLock<Vec<ContextProviderDef>>,
    caller: OnceLock<Box<Caller>>,
    /// The text of a file open in an editor, unsaved changes included.
    open_text: OnceLock<Box<Reader>>,
    /// The text of documents.
    texts: OnceLock<Arc<crate::file_texts::FileTexts>>,
    symbols: OnceLock<Box<SymbolFinder>>,
    problems: OnceLock<Box<ProblemTeller>>,
    /// The MCP servers, whose resources can be mentioned.
    servers: OnceLock<Arc<crate::ai_mcp::McpServers>>,
}

impl std::fmt::Debug for AiContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiContext").finish_non_exhaustive()
    }
}

/// What a request carries, and what was kept out.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gathered {
    #[serde(flatten)]
    pub budgeted: devforge_ai::Budgeted,
    /// Files the ignore rules kept home.
    pub blocked: Vec<String>,
}

fn read_write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// `path` or `path:first-last` of a mention's argument.
fn file_argument(argument: &str) -> (&str, Option<(u32, u32)>) {
    if let Some((path, range)) = argument.rsplit_once(':')
        && let Some((first, last)) = range.split_once('-')
        && let (Ok(first), Ok(last)) = (first.parse::<u32>(), last.parse::<u32>())
        && first >= 1
        && first <= last
    {
        return (path, Some((first, last)));
    }
    (argument, None)
}

fn lines_of(text: &str, first: u32, last: u32) -> String {
    text.lines()
        .skip(first as usize - 1)
        .take((last - first + 1) as usize)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Lists `dir` into `lines`, depth first, a directory before what it holds.
fn list_folder(
    root: &Path,
    dir: &Path,
    depth: usize,
    ignore: &devforge_ai::Ignore,
    lines: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(std::result::Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        if lines.len() >= FOLDER_ENTRIES {
            if lines.last().is_none_or(|l| l != "…") {
                lines.push("…".to_string());
            }
            return;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || ignore.ignores(&relative(root, &path)) {
            continue;
        }
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        lines.push(format!(
            "{}{name}{}",
            "  ".repeat(depth),
            if is_dir { "/" } else { "" }
        ));
        if is_dir && depth + 1 < FOLDER_DEPTH {
            list_folder(root, &path, depth + 1, ignore, lines);
        }
    }
}

impl AiContext {
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn set_open_text(&self, reader: impl Fn(&Path) -> Option<String> + Send + Sync + 'static) {
        let _ = self.open_text.set(Box::new(reader));
    }

    /// How documents are read as text.
    pub fn set_file_texts(&self, texts: Arc<crate::file_texts::FileTexts>) {
        let _ = self.texts.set(texts);
    }

    pub fn set_symbols(
        &self,
        finder: impl Fn(&Path, &str, usize) -> Vec<(String, PathBuf, u32)> + Send + Sync + 'static,
    ) {
        let _ = self.symbols.set(Box::new(finder));
    }

    pub fn set_problems(
        &self,
        teller: impl Fn(&Path, &devforge_ai::Ignore) -> String + Send + Sync + 'static,
    ) {
        let _ = self.problems.set(Box::new(teller));
    }

    pub fn set_servers(&self, servers: Arc<crate::ai_mcp::McpServers>) {
        let _ = self.servers.set(servers);
    }

    pub fn add(&self, def: ContextProviderDef) {
        read_write(&self.providers).push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        read_write(&self.providers).retain(|p| p.plugin != *plugin);
    }

    /// Every mention there is: the platform's, the editor's, then the plugins'.
    pub fn mentions(&self) -> Vec<MentionKind> {
        let own = |mention: &str, client: bool, argument: Option<&str>| MentionKind {
            mention: mention.to_string(),
            title: format!("ai.mentions.{mention}"),
            plugin: None,
            client,
            argument: argument.map(str::to_string),
            network: false,
        };
        let mut kinds = vec![
            own("file", false, Some("ai.mentions.fileArgument")),
            own("folder", false, Some("ai.mentions.folderArgument")),
            own("symbol", false, Some("ai.mentions.symbolArgument")),
            own("problems", false, None),
        ];
        if self.servers.get().is_some_and(|servers| servers.any()) {
            kinds.push(own("resource", false, Some("ai.mentions.resourceArgument")));
        }
        kinds.extend(CLIENT_MENTIONS.iter().map(|m| own(m, true, None)));
        let providers = self
            .providers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        kinds.extend(providers.iter().map(|p| MentionKind {
            mention: p.mention.clone(),
            title: p.title.clone(),
            plugin: Some(p.plugin.clone()),
            client: false,
            argument: p.argument.clone(),
            network: p.network,
        }));
        kinds
    }

    fn read(&self, path: &Path) -> Result<String> {
        if let Some(text) = self.texts.get().and_then(|t| t.of(path, &|| false)) {
            return text.map(|text| text.to_string());
        }
        if let Some(text) = self.open_text.get().and_then(|read| read(path)) {
            return Ok(text);
        }
        let unreadable = |reason: String| {
            Error::new("ai.context-unreadable")
                .with("path", path.to_string_lossy().as_ref())
                .with("reason", reason)
        };
        let meta = std::fs::metadata(path).map_err(|e| unreadable(e.to_string()))?;
        if meta.is_dir() {
            return Err(
                Error::new("ai.context-is-folder").with("path", path.to_string_lossy().as_ref())
            );
        }
        let size = meta.len();
        if size > FILE_LIMIT {
            return Err(Error::new("ai.context-too-large")
                .with("path", path.to_string_lossy().as_ref())
                .with("size", size as i64));
        }
        std::fs::read_to_string(path).map_err(|e| unreadable(e.to_string()))
    }

    fn file(
        &self,
        root: &Path,
        egress_ignore: &devforge_ai::Ignore,
        argument: &str,
    ) -> Result<ContextItem> {
        let (path, lines) = file_argument(argument);
        let absolute = root.join(path);
        let name = relative(root, &absolute);
        if kept_home(egress_ignore, root, &name) {
            return Err(Error::new("ai.policy-blocked").with("path", name));
        }
        let text = self.read(&absolute)?;
        let text = match lines {
            Some((first, last)) => lines_of(&text, first, last),
            None => text,
        };
        Ok(ContextItem {
            kind: "file".into(),
            title: name.clone(),
            text,
            origin: Some(Origin { path: name, lines }),
            priority: Priority::Mentioned,
            weight: 1.0,
            truncated: false,
        })
    }

    fn folder(root: &Path, ignore: &devforge_ai::Ignore, argument: &str) -> Result<ContextItem> {
        let start = root.join(argument.trim_matches('/'));
        let name = relative(root, &start);
        if !name.is_empty() && kept_home(ignore, root, &name) {
            return Err(Error::new("ai.policy-blocked").with("path", name));
        }
        let mut lines = Vec::new();
        list_folder(root, &start, 0, ignore, &mut lines);
        Ok(ContextItem {
            kind: "folder".into(),
            title: if name.is_empty() {
                "/".into()
            } else {
                name.clone()
            },
            text: lines.join("\n"),
            origin: Some(Origin {
                path: name,
                lines: None,
            }),
            priority: Priority::Mentioned,
            weight: 0.8,
            truncated: false,
        })
    }

    fn symbol(
        &self,
        root: &Path,
        ignore: &devforge_ai::Ignore,
        query: &str,
    ) -> Result<Vec<ContextItem>> {
        let Some(find) = self.symbols.get() else {
            return Ok(Vec::new());
        };
        let mut items = Vec::new();
        for (rank, (name, path, offset)) in
            find(root, query, SYMBOL_MATCHES).into_iter().enumerate()
        {
            let shown = relative(root, &path);
            if kept_home(ignore, root, &shown) {
                continue;
            }
            let Ok(text) = self.read(&path) else {
                continue;
            };
            let offset = (offset as usize).min(text.len());
            let first = text
                .get(..offset)
                .map_or(0, |before| before.matches('\n').count()) as u32
                + 1;
            let last = first + SYMBOL_LINES as u32 - 1;
            let shown_lines = lines_of(&text, first, last);
            let last = first + shown_lines.lines().count().max(1) as u32 - 1;
            items.push(ContextItem {
                kind: "symbol".into(),
                title: name,
                text: shown_lines,
                origin: Some(Origin {
                    path: shown,
                    lines: Some((first, last)),
                }),
                priority: Priority::Mentioned,
                weight: 1.0 - rank as f32 * 0.1,
                truncated: false,
            });
        }
        Ok(items)
    }

    fn plugin(
        &self,
        provider: &ContextProviderDef,
        workspace: Option<&Path>,
        argument: Option<&str>,
    ) -> Result<Vec<ContextItem>> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("ai.context-unavailable"))?;
        let answer = caller(
            &provider.plugin,
            &provider.implementation,
            PROVIDE,
            &json!({ "mention": provider.mention, "argument": argument, "workspace": workspace }),
            PROVIDE_TIMEOUT,
        )
        // Whose words the page shows for it.
        .map_err(|error| error.with("plugin", provider.plugin.as_str()))?;
        let mut items: Vec<ContextItem> = serde_json::from_value(answer).map_err(|e| {
            Error::new("ai.context-invalid")
                .with("plugin", provider.plugin.as_str())
                .with("reason", e.to_string())
        })?;
        for item in &mut items {
            item.priority = Priority::Mentioned;
        }
        Ok(items)
    }

    /// The pieces `mentions` bring, with the editor's `items`, cut to `limit` tokens. Errors:
    /// `ai.policy-blocked` for a mentioned file kept home, `ai.mention-argument` (`example`) for
    /// one that does not say what it means, `ai.context-is-folder` (`path`), `ai.mention-unknown`,
    /// `ai.workspace-required`, `ai.web-disabled`, and the providers' own.
    pub fn gather(
        &self,
        egress: &Egress,
        workspace: Option<&Path>,
        mentions: &[Mention],
        items: Vec<ContextItem>,
        limit: u64,
    ) -> Result<Gathered> {
        let policy = egress.policy(workspace)?;
        if !policy.enabled {
            return Err(Error::new("ai.disabled"));
        }
        let ignore = workspace.map(Egress::ignore).unwrap_or_default();
        let needs_root = || workspace.ok_or_else(|| Error::new("ai.workspace-required"));
        let mut all = Vec::new();
        for mention in mentions {
            let argument = mention
                .argument
                .as_deref()
                .map(str::trim)
                .filter(|argument| !argument.is_empty());
            let missing =
                |example: &str| Error::new("ai.mention-argument").with("example", example);
            // What follows names a file or folder only when the project has it.
            let named = |root: &Path, is: fn(&Path) -> bool| {
                mention.next_word().filter(|word| {
                    let path = file_argument(word).0;
                    stays_inside(path) && is(&root.join(path))
                })
            };
            match mention.mention.as_str() {
                "file" => {
                    let root = needs_root()?;
                    let argument = argument
                        .or_else(|| named(root, Path::is_file))
                        .ok_or_else(|| missing("@file:src/main.rs"))?;
                    all.push(self.file(root, &ignore, argument)?);
                }
                "folder" => {
                    let root = needs_root()?;
                    let argument = argument.or_else(|| named(root, Path::is_dir));
                    all.push(Self::folder(root, &ignore, argument.unwrap_or_default())?);
                }
                "symbol" => {
                    let argument = argument
                        .or_else(|| mention.next_word())
                        .ok_or_else(|| missing("@symbol:Main"))?;
                    all.extend(self.symbol(needs_root()?, &ignore, argument)?);
                }
                "problems" => {
                    let root = needs_root()?;
                    all.push(ContextItem {
                        kind: "problems".into(),
                        title: "problems".into(),
                        text: self
                            .problems
                            .get()
                            .map(|tell| tell(root, &ignore))
                            .unwrap_or_default(),
                        origin: None,
                        priority: Priority::Mentioned,
                        weight: 1.0,
                        truncated: false,
                    });
                }
                "resource" => {
                    let root = needs_root()?;
                    let argument = argument
                        .or_else(|| mention.next_word())
                        .ok_or_else(|| missing("@resource:docs:file:///readme.md"))?;
                    let servers = self.servers.get();
                    let servers = servers.ok_or_else(|| Error::new("ai.context-unavailable"))?;
                    all.push(servers.resource(root, argument)?);
                }
                other => {
                    let provider = self
                        .providers
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .iter()
                        .find(|p| p.mention == other)
                        .cloned()
                        .ok_or_else(|| Error::new("ai.mention-unknown").with("mention", other))?;
                    if provider.network && !policy.web {
                        return Err(Error::new("ai.web-disabled").with("mention", other));
                    }
                    let after = || {
                        mention
                            .after
                            .as_deref()
                            .filter(|_| provider.argument.is_some())
                    };
                    all.extend(self.plugin(&provider, workspace, argument.or_else(after))?);
                }
            }
        }
        let mut blocked = Vec::new();
        for item in items {
            match &item.origin {
                Some(origin) if ignore.ignores(&origin.path) => blocked.push(origin.path.clone()),
                _ => all.push(item),
            }
        }
        Ok(Gathered {
            budgeted: budget(all, limit),
            blocked,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GatherParams {
    #[serde(default)]
    workspace: Option<PathBuf>,
    #[serde(default)]
    mentions: Vec<Mention>,
    #[serde(default)]
    items: Vec<ContextItem>,
    budget: u64,
}

/// The routes of context: `ai/mentions` and `ai/context`.
pub fn serve(context: &Arc<AiContext>, egress: &Arc<Egress>, router: &mut Router) -> Result<()> {
    let listed = Arc::clone(context);
    router.request("ai/mentions", move |_params, _context| {
        to_value(&listed.mentions())
    })?;
    let (context, egress) = (Arc::clone(context), Arc::clone(egress));
    router.request("ai/context", move |params, _context| {
        let params: GatherParams = from_value(params)?;
        to_value(&context.gather(
            &egress,
            params.workspace.as_deref(),
            &params.mentions,
            params.items,
            params.budget,
        )?)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_context_test.rs"]
mod tests;
