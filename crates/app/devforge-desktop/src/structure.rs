//! Language structure: the shape of a file as a plugin reads it, without a full language
//! service. Where the text folds, its outline, which tags pair up, the ranges a selection grows
//! through, and the problems a quick parse finds.
//!
//! A plugin offers it for some files by contributing to [`STRUCTURE_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.languageStructure"]]
//! id = "sample"
//! extensions = [".sample"]
//! filenames = ["sample.conf"]
//! impl = "structure"
//! ```
//!
//! For a document the page asks `structure/get` (`{id}`); the core picks the provider for the
//! document's file (a whole-name match first, then the longest ending), calls its `analyze`
//! method with `{path, version, text}` and converts the byte offsets of the answer to the
//! UTF-16 offsets of the page. Provider answer, every range a `[start, end]` of bytes:
//!
//! - `folds`: ranges that fold, from the end of their first line to their `end`;
//! - `outline`: `[{name, detail?, kind, start, end, children}]`, `start` and `end` in bytes;
//! - `pairs`: `[{open, close}]`, the names of tags or keywords that belong together;
//! - `ranges`: the ranges selection expands through, any order;
//! - `diagnostics`: `[{start, end, severity, key, params}]`, `key` a message of the provider,
//!   `start` and `end` in bytes;
//! - `highlights` (optional): `[{style, spans}]`, the colors of the text's tokens, `spans` a
//!   flat `[start, end, start, end, …]` of bytes and `style` a highlight style (`keyword`,
//!   `string`…). A provider that sends them colors its files itself; the page then puts aside
//!   its own coloring (a TextMate grammar), which it shows until the first answer.
//!
//! A provider whose answers change without the text changing (it has loaded something the
//! answers depend on) sends [`REFRESH`]; every page then hears [`STALE`] (`{plugin}`) and asks
//! again for the documents whose structure that plugin gave.
//!
//! A provider may also mark pieces of other languages in its file (`injections`), which the
//! providers of those languages then read; see [`crate::injection`].
//!
//! When problems of the file's language are routed to the provider's plugin (its language
//! service comes first for `diagnostics`, see [`crate::capability_routes`]), the core adds
//! `"problems": true` to the arguments: the provider then gives the problems a full language
//! service finds as well, which a language server gives otherwise.
//!
//! When the whole project is inspected (see [`crate::inspection`]) the core adds `"wait": true`
//! too: the provider then waits for what it still loads instead of leaving problems out.
//!
//! The answer is for the version it names; the page drops it if it has moved past that. Items
//! with offsets outside the text are left out. Files larger than [`MAX_BYTES`] get no
//! structure.

use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use devforge_base::path::{Within, file_name_is};
use devforge_base::{Error, PluginId, Result};
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_protocol::Router;
use devforge_text::{TextBuffer, TextSize};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::decorations::Severity;
use crate::documents::Documents;
use crate::injection::{Fragment, InjectorDef, MAX_INJECTIONS, RawInjection, merge};
use crate::sessions::{from_value, to_value};

/// The platform's extension point for structure providers.
pub const STRUCTURE_POINT: &str = "org.devlive.devforge.platform.languageStructure";
/// The method a provider answers.
pub const ANALYZE: &str = "analyze";
/// What a provider sends when its answers are out of date.
pub const REFRESH: &str = "structure/refresh";
/// What the pages hear then: `{plugin}`.
pub const STALE: &str = "structure/stale";
/// Larger files are not analyzed.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

/// One provider, as its plugin's manifest contributes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDef {
    pub plugin: PluginId,
    /// The language it serves, which injections name: the contribution's `language`, else its
    /// `id`.
    pub language: String,
    /// The name of the code to call.
    pub implementation: String,
    /// File name endings, such as `.xml`, matched ignoring case.
    pub extensions: Vec<String>,
    /// Whole file names, matched ignoring case.
    pub filenames: Vec<String>,
    /// Where alone it serves them; there it goes before those that serve them anywhere.
    pub within: Option<Within>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderPayload {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    within: Option<Within>,
}

/// A structure extension of `plugin`.
pub fn provider_def(plugin: &PluginId, payload: &Value) -> Result<ProviderDef> {
    file_provider(STRUCTURE_POINT, plugin, payload)
}

/// An extension of `plugin` to `point` that serves files by their names with code
/// (`{impl, extensions, filenames}`), such as a structure provider or a formatter.
pub fn file_provider(point: &str, plugin: &PluginId, payload: &Value) -> Result<ProviderDef> {
    let parsed: ProviderPayload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", point)
            .with("reason", e.to_string())
    })?;
    Ok(ProviderDef {
        plugin: plugin.clone(),
        language: parsed.language.or(parsed.id).unwrap_or_default(),
        implementation: parsed.implementation,
        extensions: parsed.extensions,
        filenames: parsed.filenames,
        within: parsed.within,
    })
}

/// A range in UTF-16 offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineNode {
    pub name: String,
    pub detail: Option<String>,
    /// What it is, such as `element`; the page picks an icon by it.
    pub kind: String,
    pub from: usize,
    pub to: usize,
    pub children: Vec<OutlineNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub open: Span,
    pub close: Span,
}

/// A problem, its message still to translate: `key` in the messages of the provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureDiagnostic {
    pub from: usize,
    pub to: usize,
    pub severity: Severity,
    pub key: String,
    pub params: Map<String, Value>,
    /// The plugin whose messages `key` names, when it is not the structure's: the provider of
    /// an injected language.
    pub plugin: Option<PluginId>,
}

/// The ranges of one highlight style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Highlight {
    pub style: String,
    /// `[from, to, from, to, …]` in UTF-16 offsets.
    pub spans: Vec<usize>,
}

/// What `structure/get` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Structure {
    pub id: DocumentId,
    /// The document version the offsets refer to.
    pub version: u64,
    /// The provider, whose messages the diagnostics name; `None` when no plugin offers one.
    pub plugin: Option<PluginId>,
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub pairs: Vec<Pair>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<StructureDiagnostic>,
    /// The colors of the text, when the provider gives them.
    pub highlights: Option<Vec<Highlight>>,
    /// The providers of injected languages whose answers are part of it.
    pub injected: Vec<PluginId>,
}

impl Structure {
    fn empty(snapshot: &DocumentSnapshot) -> Self {
        Self {
            id: snapshot.id,
            version: snapshot.version,
            plugin: None,
            folds: Vec::new(),
            outline: Vec::new(),
            pairs: Vec::new(),
            ranges: Vec::new(),
            diagnostics: Vec::new(),
            highlights: None,
            injected: Vec::new(),
        }
    }
}

/// Of `defs`, the one for the file at `path`: one for the place it is in first, then a
/// whole-name match, then the longest ending, both ignoring case.
pub fn pick(defs: &[ProviderDef], path: &Path) -> Option<ProviderDef> {
    let path = &*devforge_base::path::treated(path);
    let (placed, anywhere): (Vec<&ProviderDef>, Vec<&ProviderDef>) =
        defs.iter().partition(|d| d.within.is_some());
    // Only of those that take the name the folders are looked at.
    let placed: Vec<&ProviderDef> = placed
        .into_iter()
        .filter(|d| by_name(&[d], path).is_some())
        .filter(|d| d.within.as_ref().is_some_and(|within| within.holds(path)))
        .collect();
    by_name(&placed, path).or_else(|| by_name(&anywhere, path))
}

fn by_name(defs: &[&ProviderDef], path: &Path) -> Option<ProviderDef> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if let Some(def) = defs
        .iter()
        .find(|d| d.filenames.iter().any(|f| file_name_is(f, &name)))
    {
        return Some((*def).clone());
    }
    defs.iter()
        .filter_map(|d| {
            d.extensions
                .iter()
                .map(|e| e.to_lowercase())
                .filter(|e| name.ends_with(e.as_str()) && name.len() > e.len())
                .map(|e| e.len())
                .max()
                .map(|len| (len, d))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, d)| (*d).clone())
}

/// Calls `method` of the code `implementation` of a plugin with `args`.
pub type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;
/// A [`Caller`] that may borrow, for the time of one request.
pub type Call<'a> = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + 'a;

#[derive(Default)]
pub struct Structures {
    providers: RwLock<Vec<ProviderDef>>,
    injectors: RwLock<Vec<InjectorDef>>,
    caller: OnceLock<Box<Caller>>,
    problems_from: OnceLock<Box<ProblemsFrom>>,
    injected: Mutex<Vec<KeptInjected>>,
}

/// Whether a plugin gives the problems of a file (see [`Structures::set_problems_from`]).
type ProblemsFrom = dyn Fn(&PluginId, &Path) -> bool + Send + Sync;

/// How many files' injected texts are kept.
const KEPT_INJECTED: usize = 8;

/// A piece of another language in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectedText {
    pub language: String,
    /// `<host path>#<n>`.
    pub path: String,
    pub fragment: Fragment,
}

/// The injected texts of a file, by its path and what its text hashes to.
type KeptInjected = (String, u64, Arc<Vec<InjectedText>>);

fn hash_of(text: &str) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl std::fmt::Debug for Structures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Structures")
            .field("providers", &self.providers)
            .field("injectors", &self.injectors)
            .finish_non_exhaustive()
    }
}

impl Structures {
    pub fn new() -> Self {
        Self::default()
    }

    /// How providers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// The plugins that give structure.
    pub fn plugins(&self) -> Vec<PluginId> {
        let mut plugins: Vec<PluginId> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|def| def.plugin.clone())
            .collect();
        plugins.sort();
        plugins.dedup();
        plugins
    }

    /// Tells whether problems of a file are routed to a plugin, which then gives them with its
    /// structure; set once.
    pub fn set_problems_from(
        &self,
        routed: impl Fn(&PluginId, &Path) -> bool + Send + Sync + 'static,
    ) {
        let _ = self.problems_from.set(Box::new(routed));
    }

    pub fn add(&self, def: ProviderDef) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    pub fn add_injector(&self, def: InjectorDef) {
        self.injectors
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
        self.forget_injected();
    }

    fn kept_injected(&self) -> std::sync::MutexGuard<'_, Vec<KeptInjected>> {
        self.injected.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn forget_injected(&self) {
        self.kept_injected().clear();
    }

    /// Keeps the injected texts `injections` mark in the file at `path` of `text`.
    fn keep_injected(
        &self,
        path: &str,
        text: &str,
        injections: &[RawInjection],
    ) -> Arc<Vec<InjectedText>> {
        let texts = Arc::new(injected_texts(path, text, injections));
        let mut kept = self.kept_injected();
        kept.retain(|(known, _, _)| known != path);
        if kept.len() >= KEPT_INJECTED {
            kept.remove(0);
        }
        kept.push((path.to_string(), hash_of(text), Arc::clone(&texts)));
        texts
    }

    /// The languages injectors put in the file at `path`.
    pub fn injected_languages(&self, path: &Path) -> Vec<String> {
        let Some(provider) = self.provider_for(path) else {
            return Vec::new();
        };
        let mut languages: Vec<String> = self
            .injectors
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|d| !provider.language.is_empty() && d.host == provider.language)
            .map(|d| d.language.clone())
            .collect();
        languages.sort();
        languages.dedup();
        languages
    }

    /// The pieces of other languages in the file at `path` of `text`: those its structure was
    /// last read with, else as its provider marks them now.
    pub fn injected(
        &self,
        path: &Path,
        version: u64,
        text: &str,
    ) -> Result<Arc<Vec<InjectedText>>> {
        let Some(provider) = self.provider_for(path) else {
            return Ok(Arc::default());
        };
        let injectors = self.injectors_for(&provider.language);
        if injectors.is_empty() || text.len() > MAX_BYTES {
            return Ok(Arc::default());
        }
        let path = path.display().to_string();
        let hash = hash_of(text);
        if let Some((_, _, texts)) = self
            .kept_injected()
            .iter()
            .find(|(known, of, _)| *known == path && *of == hash)
        {
            return Ok(Arc::clone(texts));
        }
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("structure.unavailable"))?;
        let args = json!({
            "path": path,
            "version": version,
            "text": text,
            "injectors": injectors,
        });
        let answer = caller(&provider.plugin, &provider.implementation, ANALYZE, &args)?;
        let raw = parse_answer(&provider.plugin, answer)?;
        Ok(self.keep_injected(&path, text, &raw.injections))
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
        self.injectors
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
        self.forget_injected();
    }

    /// The provider of `language`, the first added.
    fn provider_of(&self, language: &str) -> Option<ProviderDef> {
        self.providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|d| !d.language.is_empty() && d.language == language)
            .cloned()
    }

    /// The injectors meant for providers of `language`, as the host hears them.
    fn injectors_for(&self, language: &str) -> Vec<Value> {
        if language.is_empty() {
            return Vec::new();
        }
        self.injectors
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|d| d.host == language)
            .map(|d| json!({"language": d.language, "place": d.place, "pattern": d.pattern}))
            .collect()
    }

    /// The provider for the file at `path`: a whole-name match first, then the longest ending.
    pub fn provider_for(&self, path: &Path) -> Option<ProviderDef> {
        pick(
            &self.providers.read().unwrap_or_else(|p| p.into_inner()),
            path,
        )
    }

    /// The structure of `snapshot`, empty when no provider takes its file.
    pub fn analyze(&self, snapshot: &DocumentSnapshot) -> Result<Structure> {
        let path = snapshot
            .path
            .to_local()
            .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf());
        let Some(provider) = self.provider_for(&path) else {
            return Ok(Structure::empty(snapshot));
        };
        let text = snapshot.text.to_string();
        if text.len() > MAX_BYTES {
            return Ok(Structure::empty(snapshot));
        }
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("structure.unavailable"))?;
        let path = path.display().to_string();
        let mut args = json!({
            "path": path,
            "version": snapshot.version,
            "text": &text,
        });
        let injectors = self.injectors_for(&provider.language);
        if !injectors.is_empty() {
            args["injectors"] = Value::Array(injectors);
        }
        if self
            .problems_from
            .get()
            .is_some_and(|routed| routed(&provider.plugin, Path::new(&path)))
        {
            args["problems"] = Value::Bool(true);
        }
        let answer = caller(&provider.plugin, &provider.implementation, ANALYZE, &args)?;
        let mut raw = parse_answer(&provider.plugin, answer)?;
        let mut injected = Vec::new();
        let injections = std::mem::take(&mut raw.injections);
        for InjectedText {
            language,
            path,
            fragment,
        } in self.keep_injected(&path, &text, &injections).iter()
        {
            let Some(target) = self.provider_of(language) else {
                continue;
            };
            let args = json!({
                "path": path,
                "version": snapshot.version,
                "text": fragment.text,
                "injected": true,
            });
            // A piece its provider cannot read keeps the host's colors.
            let Ok(answer) = caller(&target.plugin, &target.implementation, ANALYZE, &args) else {
                continue;
            };
            let Ok(answer) = parse_answer(&target.plugin, answer) else {
                continue;
            };
            merge(&mut raw, fragment, &target.plugin, answer);
            if !injected.contains(&target.plugin) {
                injected.push(target.plugin);
            }
        }
        let mut structure = convert(snapshot, provider.plugin, raw);
        structure.injected = injected;
        Ok(structure)
    }

    /// Every problem of the file at `path` of `text`, of its injected pieces too, each with the
    /// plugin whose messages it names. Providers are reached through `call` and wait for what
    /// they still load (`"wait": true`), as nobody asks again.
    pub(crate) fn problems(
        &self,
        path: &Path,
        text: &str,
        call: &Call<'_>,
    ) -> Result<Vec<RawDiagnostic>> {
        let Some(provider) = self.provider_for(path) else {
            return Ok(Vec::new());
        };
        if text.len() > MAX_BYTES {
            return Ok(Vec::new());
        }
        let path = path.display().to_string();
        let args = json!({
            "path": path,
            "version": 0,
            "text": text,
            "injectors": self.injectors_for(&provider.language),
            "problems": true,
            "wait": true,
        });
        let answer = call(&provider.plugin, &provider.implementation, ANALYZE, &args)?;
        let mut raw = parse_answer(&provider.plugin, answer)?;
        let injections = std::mem::take(&mut raw.injections);
        for piece in injected_texts(&path, text, &injections) {
            let Some(target) = self.provider_of(&piece.language) else {
                continue;
            };
            let args = json!({
                "path": piece.path,
                "version": 0,
                "text": piece.fragment.text,
                "injected": true,
            });
            let answer = call(&target.plugin, &target.implementation, ANALYZE, &args)?;
            let answer = parse_answer(&target.plugin, answer)?;
            merge(&mut raw, &piece.fragment, &target.plugin, answer);
        }
        let mut found = raw.diagnostics;
        for problem in &mut found {
            problem
                .plugin
                .get_or_insert_with(|| provider.plugin.clone());
        }
        Ok(found)
    }

    /// Adds the `structure/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, documents) = (Arc::clone(self), Arc::clone(documents));
        router.request("structure/get", move |params, _context| {
            let params: IdParams = from_value(params)?;
            let snapshot = documents
                .manager()
                .snapshot(params.id)
                .ok_or_else(|| Error::new("structure.document-unknown").with("id", params.id.0))?;
            to_value(&this.analyze(&snapshot)?)
        })?;
        Ok(())
    }
}

/// The pieces `injections` mark in the file at `path` of `text`.
fn injected_texts(path: &str, text: &str, injections: &[RawInjection]) -> Vec<InjectedText> {
    injections
        .iter()
        .take(MAX_INJECTIONS)
        .enumerate()
        .filter_map(|(n, injection)| {
            Some(InjectedText {
                language: injection.language.clone(),
                path: format!("{path}#{n}"),
                fragment: Fragment::new(text, injection)?,
            })
        })
        .collect()
}

/// The answer of `plugin`'s provider.
fn parse_answer(plugin: &PluginId, answer: Value) -> Result<RawStructure> {
    serde_json::from_value(answer).map_err(|e| {
        Error::new("structure.answer-invalid")
            .with("plugin", plugin.as_str())
            .with("reason", e.to_string())
    })
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: DocumentId,
}

/// `[start, end]` of bytes.
pub(crate) type RawSpan = (u32, u32);

#[derive(Debug, Deserialize)]
pub(crate) struct RawNode {
    name: String,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    kind: String,
    start: u32,
    end: u32,
    #[serde(default)]
    children: Vec<RawNode>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawPair {
    pub open: RawSpan,
    pub close: RawSpan,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawDiagnostic {
    pub start: u32,
    pub end: u32,
    pub severity: Severity,
    pub key: String,
    #[serde(default)]
    pub params: Map<String, Value>,
    /// Whose messages `key` names, when not the structure's plugin; set by the core.
    #[serde(skip)]
    pub plugin: Option<PluginId>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawHighlight {
    pub style: String,
    pub spans: Vec<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct RawStructure {
    pub folds: Vec<RawSpan>,
    pub(crate) outline: Vec<RawNode>,
    pub pairs: Vec<RawPair>,
    pub ranges: Vec<RawSpan>,
    pub diagnostics: Vec<RawDiagnostic>,
    pub highlights: Option<Vec<RawHighlight>>,
    pub injections: Vec<RawInjection>,
}

/// Converts byte offsets of one text to UTF-16 offsets; for ASCII text they are the same.
struct Offsets<'a> {
    text: &'a TextBuffer,
    ascii: bool,
}

impl<'a> Offsets<'a> {
    fn new(text: &'a TextBuffer) -> Self {
        Self {
            text,
            ascii: text.len_utf16() == text.len().to_usize(),
        }
    }

    fn utf16(&self, offset: u32) -> Option<usize> {
        if self.ascii {
            return usize::try_from(offset).ok();
        }
        self.text.utf16_of_offset(TextSize::new(offset)).ok()
    }

    /// `[start, end)` of bytes in UTF-16 offsets, if it is a range of the text on character
    /// boundaries.
    fn span(&self, start: u32, end: u32) -> Option<Span> {
        if start > end || end > self.text.len().raw() {
            return None;
        }
        Some(Span {
            from: self.utf16(start)?,
            to: self.utf16(end)?,
        })
    }
}

fn node(text: &Offsets<'_>, raw: RawNode) -> Option<OutlineNode> {
    let Span { from, to } = text.span(raw.start, raw.end)?;
    Some(OutlineNode {
        name: raw.name,
        detail: raw.detail,
        kind: raw.kind,
        from,
        to,
        children: raw
            .children
            .into_iter()
            .filter_map(|child| node(text, child))
            .collect(),
    })
}

fn convert(snapshot: &DocumentSnapshot, plugin: PluginId, raw: RawStructure) -> Structure {
    let text = &Offsets::new(&snapshot.text);
    let spans = |list: Vec<RawSpan>| -> Vec<Span> {
        list.into_iter()
            .filter_map(|(start, end)| text.span(start, end))
            .collect()
    };
    Structure {
        id: snapshot.id,
        version: snapshot.version,
        plugin: Some(plugin),
        folds: spans(raw.folds),
        outline: raw
            .outline
            .into_iter()
            .filter_map(|n| node(text, n))
            .collect(),
        pairs: raw
            .pairs
            .into_iter()
            .filter_map(|p| {
                Some(Pair {
                    open: text.span(p.open.0, p.open.1)?,
                    close: text.span(p.close.0, p.close.1)?,
                })
            })
            .collect(),
        ranges: spans(raw.ranges),
        diagnostics: raw
            .diagnostics
            .into_iter()
            .filter_map(|d| {
                let Span { from, to } = text.span(d.start, d.end)?;
                Some(StructureDiagnostic {
                    from,
                    to,
                    severity: d.severity,
                    key: d.key,
                    params: d.params,
                    plugin: d.plugin,
                })
            })
            .collect(),
        highlights: raw.highlights.map(|list| {
            list.into_iter()
                .map(|h| Highlight {
                    style: h.style,
                    spans: h
                        .spans
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .filter_map(|&[from, to]| text.span(from, to))
                        .flat_map(|Span { from, to }| [from, to])
                        .collect(),
                })
                .collect()
        }),
        injected: Vec::new(),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
