//! Language services: a plugin's own code answering language capabilities for some files,
//! routed beside the language servers of the same language (see [`crate::capability_routes`]).
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.languageService"]]
//! id = "java"
//! language = "java"
//! extensions = [".java"]
//! impl = "java"
//! capabilities = ["definition", "implementation", "typeDefinition", "references", "hover",
//!                 "completion"]
//! triggers = ["."]
//! signatureTriggers = ["(", ","]
//! ```
//!
//! Its name among providers is `<plugin>/<id>`; unless a route says otherwise it comes after
//! the language servers of its language. One with `adds = true` knows a few places others know
//! nothing special of, such as a name a framework reads: it is asked before all others, and
//! its completions are shown above theirs rather than instead of them. One with
//! `injected = true` also answers for its language inside files of others (see
//! [`crate::injection`]), before the providers of those files: `completion`, `hover` and the
//! places such as `definition`. It then gets the injected text, `injected: true` and the path
//! `<host path>#<n>`, and answers in offsets of that text; places at that path are in it. For
//! a capability the
//! core calls the code's method of that name, every offset in UTF-8 bytes:
//!
//! - `definition` with `{path, version, text, offset}`: the declarations of what is at
//!   `offset`, `[{path, start, end}]` (`start` and `end` of the declaration's name in the file
//!   at `path`); `[]` when it knows none, which hands over to the next provider.
//! - `implementation`, asked the same way: what implements or overrides what is at `offset`.
//! - `typeDefinition`, asked the same way: the declaration of the type of what is at `offset`.
//! - `references`, asked the same way: where what is at `offset` is used, its declaration
//!   among them, in every file of the project.
//! - `typeHierarchy` and `callHierarchy`, asked the same way: the type or the method at
//!   `offset`, `[{name, kind, detail?, path?, start?, end?}]` (`kind` a symbol kind by name,
//!   `class`, `method`…; `path`, `start` and `end` its name where it is declared). What is under
//!   an item is asked with `{item, direction}`, `item` one it answered: for a type hierarchy
//!   `direction` is `supertypes` or `subtypes`, for a call hierarchy `incoming` (the callers)
//!   or `outgoing` (the callees), each item then with `calls`, `[{path, start, end}]`.
//! - `hover`, asked the same way: what to show about what is at `offset`, `{markdown, start?,
//!   end?}` (`start` and `end` of what it is about), or `null`.
//! - `completion` with `{path, version, text, offset, trigger}` (`trigger` the character
//!   typed that asked, one of `triggers`, or `null`): `{items, incomplete?}`, each item
//!   `{label, kind?, detail?, insert?, start?, end?, sort?, filter?, deprecated?,
//!   documentation?, snippet?, edits?}`. `edits` are more changes the item makes when picked,
//!   `[{start, end, insert}]` (bytes, outside the item's own range), such as an `import`. An item replaces `start..end` (by default the word before `offset`)
//!   with `insert` (by default its label); items keep the service's order unless they say
//!   `sort`. `kind` is a completion kind by name (`method`, `field`, `class`…). With `snippet`,
//!   `insert` is a template of fields to fill in (see [`CompletionItem::snippet`]).
//! - `signatureHelp` with `{path, version, text, offset, trigger}` (`trigger` one of
//!   `signatureTriggers`, or `null`): the parameters of the
//!   call whose arguments `offset` is in, `{signatures, active?}`, each signature `{label,
//!   documentation?, parameters, active?}` (`parameters` the `[start, end]` of each in
//!   `label`, in bytes; `active` the parameter the argument at `offset` goes to), or `null`.
//! - `inlayHints` with `{path, version, text, start, end}`: the hints of `start..end`,
//!   `[{offset, label, kind?, padLeft?, padRight?}]` (`kind` `parameter`, `type` or
//!   `other`).
//! - `rename`, two methods. `prepareRename` with `{path, version, text, offset}`: the name at
//!   `offset` that can be renamed, `{start, end, name, textOccurrences?}` (`textOccurrences`:
//!   whether its mentions in comments and strings are worth offering), `{problem}` (a message
//!   key of the plugin: why it cannot be renamed), or `null` when it knows nothing there.
//!   `rename` with `{path, version, text, offset, newName, textOccurrences}`: the change set
//!   that renames it (see `devforge_refactor::ChangeSet`: paths absolute, offsets in bytes of
//!   each file as the service read it, each edit with the `old` text it replaces), its
//!   `title` and conflicts message keys of the plugin; or `{problem}`, or `null`.
//! - `move`, two methods, for what language servers have no word for: moving a file's classes
//!   or a package elsewhere. `prepareMove` with `{path, version, text, offset}`: what a move
//!   there moves, `{kind, name, from, packages?}` (`kind` a word of the plugin such as `class`
//!   or `package`; `from` where it is; `packages` targets to offer), `{problem}` or `null`.
//!   `move` with `{path, version, text, offset}` and `target` (where to, as the plugin names it)
//!   or `folder` (a folder to move into): the change set that moves it there, `{problem}` or
//!   `null`. A third, `moveFolder` with `{path, version, text, from, to}`, tells what changes
//!   when the folder `from`, which `path` is in, becomes `to`; `null` when nothing does. The
//!   core moves the folder itself. The change sets of `rename` and `move` may have `names`,
//!   the full names that change (`[{from, to}]`), which the core changes in configurations and
//!   other files no service answers for, and `folders`, the folders that move as a whole
//!   (`[{from, to}]`) where the new one is not there yet.
//! - `extract`, two methods, for what language servers have no word for either: an expression
//!   into a declaration of its own. `prepareExtract` with `{path, version, text, start, end,
//!   kind}` (`start..end` the selection, `kind` what it becomes: `variable`, `constant`,
//!   `field`, `parameter` or `method`): the code taken, `{start, end, type, names,
//!   occurrences, parameters?}` (`names` to offer, the best first; `occurrences` how often
//!   the code writes it; `parameters` a method's as it declares them);
//!   `{choices: [{start, end, text}]}` when nothing is selected and several expressions are
//!   around the cursor, the innermost first; `{problem}` or `null`. `extract` with that and
//!   `name` and `all` (every occurrence): the change set, `{problem}` or `null`.
//! - `inline`, two methods: what a name stands for written out where it is used.
//!   `prepareInline` with `{path, version, text, offset}`: `{kind, name, occurrences, here}`
//!   (`kind` a word of the plugin such as `variable` or `method`; `here` whether the offset is
//!   at one use, which can be inlined alone), `{problem}` or `null`. `inline` with that and
//!   `all` (every use, the declaration removed; else the use at the offset): the change set,
//!   `{problem}` or `null`.
//! - `changeSignature`, two methods. `prepareChangeSignature` with `{path, version, text,
//!   offset}`: the signature of the method there, `{name, returnType, parameters: [{name,
//!   type}], methods}` (`methods` how many declarations change with it), `{problem}` or
//!   `null`. `changeSignature` with that and `signature`, `{name, returnType, parameters:
//!   [{name, type, from, default}]}` (`from` the index of the parameter it was, `null` for a
//!   new one; `default` what calls pass for a new one): the change set, `{problem}` or `null`.
//! - `safeDelete`, two methods. `prepareSafeDelete` with `{path, version, text, offset}`: what
//!   deleting the name there deletes, `{kind, name, usages}` (`usages` how many there are
//!   outside it), `{problem}` or `null`. `safeDelete` with the same: the change set, each usage
//!   a conflict of severity `warning`; `{problem}` or `null`.
//! - `moveMembers`, two methods. `prepareMoveMembers` with `{path, version, text, offset,
//!   direction}` (`up` or `down`): the class there, `{class, members: [{id, kind, name,
//!   canBeAbstract, selected}], targets: [{class, interface}]}` (up, the classes to choose
//!   from; down, every class they go to), `{problem}` or `null`. `moveMembers` with that and
//!   `members` (ids), `target` (up) and `abstract` (ids of methods that get an abstract
//!   declaration on the other side): the change set, `{problem}` or `null`.
//! - `quickFix`, two methods. `quickFixes` with `{path, version, text, offset}`: the fixes for
//!   the problems there, `{fixes: [{id, title, params}]}` (`title` a message of the plugin, in
//!   the order to offer them), or `null`. `quickFix` with that and `fix` (an id): the change
//!   set, titled as the fix; `{problem}` or `null`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::path::{Within, file_name_is};
use devforge_base::{Error, PluginId, Result};
use devforge_lsp_bridge::features::{
    self, CompletionItem, Completions, HierarchyItem, Hover, InlayHint, Signature, SignatureHelp,
    Target, TextEdit,
};
use devforge_lsp_bridge::lines::LineIndex;
use devforge_plugin_manifest::Manifest;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::injection::Fragment;

/// The platform's extension point for language services.
pub const SERVICE_POINT: &str = "org.devlive.devforge.platform.languageService";
/// The capabilities a service may answer.
pub const SERVED: &[&str] = &[
    "definition",
    "implementation",
    "typeDefinition",
    "references",
    "typeHierarchy",
    "callHierarchy",
    "hover",
    "completion",
    "signatureHelp",
    "inlayHints",
    "rename",
    "move",
    "extract",
    "inline",
    "changeSignature",
    "safeDelete",
    "moveMembers",
    "quickFix",
    // Its problems are the ones shown when it comes first; it gives them with the structure
    // of the file (see `crate::structure`), told to by `problems`.
    "diagnostics",
];
/// Larger files are not sent.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

/// One service, as its plugin's manifest contributes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceDef {
    pub plugin: PluginId,
    pub id: String,
    /// The language it serves, as its language servers name it (`java`).
    pub language: String,
    /// The name of the code to call.
    pub implementation: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    /// Where alone it serves them.
    pub within: Option<Within>,
    /// What it answers, among [`SERVED`].
    pub capabilities: Vec<String>,
    /// The characters that ask it for completions as they are typed.
    pub triggers: Vec<String>,
    /// The characters that ask it for signature help as they are typed.
    pub signature_triggers: Vec<String>,
    /// Whether it is asked first, its completions joining the others'.
    pub adds: bool,
    /// Whether it answers for its language inside files of others.
    pub injected: bool,
    /// Its plugin's name, a key of the plugin's messages.
    pub plugin_name: String,
}

impl ServiceDef {
    /// Its name among providers of capabilities: `<plugin>/<id>`.
    pub fn provider(&self) -> String {
        format!("{}/{}", self.plugin, self.id)
    }

    pub fn answers(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }

    /// Whether it serves the file at `path`: by its whole name or its ending, ignoring case.
    pub fn takes(&self, path: &Path) -> bool {
        let path = &*devforge_base::path::treated(path);
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return false;
        };
        let named = self.filenames.iter().any(|f| file_name_is(f, &name))
            || self.extensions.iter().any(|e| {
                let e = e.to_lowercase();
                name.ends_with(&e) && name.len() > e.len()
            });
        named && self.within.as_ref().is_none_or(|within| within.holds(path))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ServicePayload {
    id: String,
    language: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    within: Option<Within>,
    capabilities: Vec<String>,
    #[serde(default)]
    triggers: Vec<String>,
    #[serde(default, rename = "signatureTriggers")]
    signature_triggers: Vec<String>,
    #[serde(default)]
    adds: bool,
    #[serde(default)]
    injected: bool,
}

fn invalid(plugin: &PluginId, reason: impl Into<String>) -> Error {
    Error::new("plugin.contribution.invalid")
        .with("plugin", plugin.as_str())
        .with("contribution", SERVICE_POINT)
        .with("reason", reason.into())
}

/// A language service extension of `manifest`'s plugin.
pub fn service_def(manifest: &Manifest, payload: &Value) -> Result<ServiceDef> {
    let plugin = manifest.id();
    let parsed: ServicePayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(plugin, e.to_string()))?;
    if parsed.id.is_empty() || parsed.language.is_empty() || parsed.implementation.is_empty() {
        return Err(invalid(plugin, "id, language and impl must not be empty"));
    }
    if parsed.extensions.is_empty() && parsed.filenames.is_empty() {
        return Err(invalid(plugin, "no extensions or filenames"));
    }
    if parsed.capabilities.is_empty() {
        return Err(invalid(plugin, "no capabilities"));
    }
    if let Some(unknown) = parsed
        .capabilities
        .iter()
        .find(|c| !SERVED.contains(&c.as_str()))
    {
        return Err(invalid(plugin, format!("unknown capability {unknown}")));
    }
    Ok(ServiceDef {
        plugin: plugin.clone(),
        id: parsed.id,
        language: parsed.language,
        implementation: parsed.implementation,
        extensions: parsed.extensions,
        filenames: parsed.filenames,
        within: parsed.within,
        capabilities: parsed.capabilities,
        triggers: parsed.triggers,
        signature_triggers: parsed.signature_triggers,
        adds: parsed.adds,
        injected: parsed.injected,
        plugin_name: manifest.plugin.name.clone(),
    })
}

/// A document as a service is sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedDocument {
    pub path: PathBuf,
    pub version: u64,
    pub text: String,
    /// For text injected in another file: that file and how the text lies in it. Offsets of
    /// the page are the file's; the plugin is sent, and answers, the text's.
    pub host: Option<Arc<Host>>,
}

/// The file an injected text is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub document: ServedDocument,
    pub fragment: Fragment,
}

/// `[start, end]` of the bytes `value` names with these keys.
fn span_of(value: &Value) -> Option<(u32, u32)> {
    let at = |key: &str| u32::try_from(value.get(key)?.as_u64()?).ok();
    Some((at("start")?, at("end")?))
}

impl Host {
    /// Moves the range of `value` onto the file; `false` when it is not in one piece of it.
    fn place(&self, value: &mut Value) -> bool {
        let Some((start, end)) = span_of(value).and_then(|span| self.fragment.within(span)) else {
            return false;
        };
        value["start"] = json!(start);
        value["end"] = json!(end);
        true
    }

    /// The completions `answer` for `offset` of the injected `text`, on the file.
    fn completions(&self, text: &str, offset: usize, answer: &Value) -> Value {
        let mut answer = answer.clone();
        let word = word_before(text, offset);
        if let Some(items) = answer.get_mut("items").and_then(Value::as_array_mut) {
            items.retain_mut(|item| {
                for (key, default) in [("start", word), ("end", offset)] {
                    if item.get(key).is_none_or(Value::is_null) {
                        item[key] = json!(default);
                    }
                }
                let edits = item.get_mut("edits").and_then(Value::as_array_mut);
                let moved = edits.is_none_or(|edits| edits.iter_mut().all(|e| self.place(e)));
                moved && self.place(item)
            });
        }
        answer
    }

    /// The places `answer`, those in the injected text at `path` on the file.
    fn places(&self, path: &Path, answer: &Value) -> Value {
        let mut answer = answer.clone();
        if let Some(places) = answer.as_array_mut() {
            places.retain_mut(|place| {
                let here = place
                    .get("path")
                    .and_then(Value::as_str)
                    .is_some_and(|p| Path::new(p) == path);
                if !here {
                    return true;
                }
                place["path"] = json!(self.document.path);
                self.place(place)
            });
        }
        answer
    }
}

/// Where the word that ends at byte `at` of `text` starts.
fn word_before(text: &str, at: usize) -> usize {
    text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_' || *c == '$')
        .last()
        .map_or(at, |(start, _)| start)
}

/// The byte offset of the UTF-16 `offset` of `text`; past the end is the end, inside a
/// character its start.
pub fn byte_offset(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        if units + c.len_utf16() > offset {
            return at;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The UTF-16 offset of byte `offset` of `text`, `None` when it is past the end or inside a
/// character.
pub fn utf16_offset(text: &str, offset: usize) -> Option<usize> {
    let before = text.get(..offset)?;
    Some(before.encode_utf16().count())
}

/// What `prepareRename` answered, for the editor: offsets in UTF-16, the plugin that answered
/// named (its messages translate `problem`). `null` when it answered nothing.
pub fn prepared(plugin: &PluginId, document: &ServedDocument, answer: &Value) -> Result<Value> {
    if answer.is_null() {
        return Ok(Value::Null);
    }
    if let Some(problem) = answer.get("problem").and_then(Value::as_str) {
        return Ok(json!({ "problem": problem, "plugin": plugin.as_str() }));
    }
    let invalid = || Error::new("language.service.invalid").with("plugin", plugin.as_str());
    let at = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|byte| utf16_offset(&document.text, usize::try_from(byte).ok()?))
            .ok_or_else(invalid)
    };
    Ok(json!({
        "start": at("start")?,
        "end": at("end")?,
        "name": answer.get("name").and_then(Value::as_str).ok_or_else(invalid)?,
        "textOccurrences": answer.get("textOccurrences").and_then(Value::as_bool).unwrap_or(false),
        "plugin": plugin.as_str(),
    }))
}

/// A service's `prepareExtract` answer about `document` with its offsets in UTF-16 and the
/// plugin that answered: the expression taken, the choices around the cursor or a problem.
pub fn extract_prepared(
    plugin: &PluginId,
    document: &ServedDocument,
    answer: &Value,
) -> Result<Value> {
    if answer.is_null() {
        return Ok(Value::Null);
    }
    let invalid = || Error::new("language.service.invalid").with("plugin", plugin.as_str());
    let utf16 = |value: &Value| {
        value
            .as_u64()
            .and_then(|byte| utf16_offset(&document.text, usize::try_from(byte).ok()?))
            .ok_or_else(invalid)
    };
    let mut answer = answer.clone();
    if answer.get("problem").is_none() {
        let ranges: Vec<&mut Value> = match answer.get_mut("choices") {
            Some(Value::Array(choices)) => choices.iter_mut().collect(),
            Some(_) => return Err(invalid()),
            None => vec![&mut answer],
        };
        for range in ranges {
            for key in ["start", "end"] {
                let at = utf16(range.get(key).ok_or_else(invalid)?)?;
                range[key] = json!(at);
            }
        }
    }
    answer["plugin"] = json!(plugin.as_str());
    Ok(answer)
}

/// The byte offset of the text `document` is sent as, for the page's `offset`.
fn sent_offset(document: &ServedDocument, offset: usize) -> usize {
    let Some(host) = &document.host else {
        return byte_offset(&document.text, offset);
    };
    let at = byte_offset(&host.document.text, offset);
    u32::try_from(at)
        .ok()
        .and_then(|at| host.fragment.inside(at))
        .and_then(|at| usize::try_from(at).ok())
        .unwrap_or(document.text.len())
}

/// What `definition`, `implementation` and `typeDefinition` are sent for the UTF-16 `offset`
/// of `document`.
pub fn place_params(document: &ServedDocument, offset: usize) -> Value {
    if document.host.is_some() {
        return json!({
            "path": document.path,
            "version": document.version,
            "text": document.text,
            "offset": sent_offset(document, offset),
            "injected": true,
        });
    }
    json!({
        "path": document.path,
        "version": document.version,
        "text": document.text,
        "offset": byte_offset(&document.text, offset),
    })
}

#[derive(Debug, Deserialize)]
struct RawHover {
    markdown: String,
    start: Option<usize>,
    end: Option<usize>,
}

/// A service's `hover` answer about `document`, offsets in UTF-16; `None` for `null` or no
/// text. A range that is not in the text is left out.
pub fn hover(
    plugin: &PluginId,
    document: &ServedDocument,
    answer: &Value,
) -> Result<Option<Hover>> {
    if answer.is_null() {
        return Ok(None);
    }
    let raw: RawHover = serde_json::from_value(answer.clone()).map_err(|e| {
        Error::new("language.service.answer")
            .with("plugin", plugin.as_str())
            .with("reason", e.to_string())
    })?;
    if raw.markdown.trim().is_empty() {
        return Ok(None);
    }
    if let Some(host) = &document.host {
        let mut answer = answer.clone();
        if !host.place(&mut answer) {
            answer = json!({ "markdown": raw.markdown });
        }
        return hover(plugin, &host.document, &answer);
    }
    let text = &document.text;
    let (from, to) = match (raw.start, raw.end) {
        (Some(start), Some(end)) if start <= end => {
            match (utf16_offset(text, start), utf16_offset(text, end)) {
                (Some(from), Some(to)) => (Some(from), Some(to)),
                _ => (None, None),
            }
        }
        _ => (None, None),
    };
    Ok(Some(Hover {
        markdown: raw.markdown,
        from,
        to,
    }))
}

fn bad_answer(plugin: &PluginId, reason: impl ToString) -> Error {
    Error::new("language.service.answer")
        .with("plugin", plugin.as_str())
        .with("reason", reason.to_string())
}

#[derive(Debug, Deserialize)]
struct RawSignatureHelp {
    signatures: Vec<RawSignature>,
    #[serde(default)]
    active: usize,
}

#[derive(Debug, Deserialize)]
struct RawSignature {
    label: String,
    documentation: Option<String>,
    #[serde(default)]
    parameters: Vec<[usize; 2]>,
    active: Option<usize>,
}

/// A service's `signatureHelp` answer, ranges in UTF-16; `None` for `null` or no signature.
/// A parameter range that is not in its label is left out.
pub fn signature_help(plugin: &PluginId, answer: &Value) -> Result<Option<SignatureHelp>> {
    if answer.is_null() {
        return Ok(None);
    }
    let raw: RawSignatureHelp =
        serde_json::from_value(answer.clone()).map_err(|e| bad_answer(plugin, e))?;
    let signatures: Vec<Signature> = raw
        .signatures
        .into_iter()
        .map(|signature| {
            let label = signature.label;
            let parameters = signature
                .parameters
                .iter()
                .filter(|[start, end]| start <= end)
                .filter_map(|&[start, end]| {
                    Some([utf16_offset(&label, start)?, utf16_offset(&label, end)?])
                })
                .collect();
            Signature {
                documentation: signature.documentation.filter(|d| !d.trim().is_empty()),
                parameters,
                active_parameter: signature.active,
                label,
            }
        })
        .collect();
    if signatures.is_empty() {
        return Ok(None);
    }
    Ok(Some(SignatureHelp {
        active: raw.active.min(signatures.len() - 1),
        signatures,
    }))
}

/// What `inlayHints` is sent for the UTF-16 range `from..to` of `document`.
pub fn inlay_hint_params(document: &ServedDocument, from: usize, to: usize) -> Value {
    json!({
        "path": document.path,
        "version": document.version,
        "text": document.text,
        "start": byte_offset(&document.text, from),
        "end": byte_offset(&document.text, to),
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHint {
    offset: usize,
    label: String,
    kind: Option<String>,
    #[serde(default)]
    pad_left: bool,
    #[serde(default)]
    pad_right: bool,
}

/// A service's `inlayHints` answer, offsets in UTF-16; hints outside the text or without a
/// label are left out.
pub fn inlay_hints(
    plugin: &PluginId,
    document: &ServedDocument,
    answer: &Value,
) -> Result<Vec<InlayHint>> {
    let raw: Vec<RawHint> =
        serde_json::from_value(answer.clone()).map_err(|e| bad_answer(plugin, e))?;
    Ok(raw
        .into_iter()
        .filter(|hint| !hint.label.trim().is_empty())
        .filter_map(|hint| {
            Some(InlayHint {
                offset: utf16_offset(&document.text, hint.offset)?,
                kind: match hint.kind.as_deref() {
                    Some("parameter") => "parameter",
                    Some("type") => "type",
                    _ => "other",
                },
                label: hint.label,
                pad_left: hint.pad_left,
                pad_right: hint.pad_right,
            })
        })
        .collect())
}

/// What `completion` is sent for the UTF-16 `offset` of `document`, asked by typing
/// `trigger` or not.
pub fn completion_params(document: &ServedDocument, offset: usize, trigger: Option<&str>) -> Value {
    let mut params = place_params(document, offset);
    params["trigger"] = json!(trigger);
    params
}

#[derive(Debug, Deserialize)]
struct RawCompletions {
    items: Vec<RawItem>,
    #[serde(default)]
    incomplete: bool,
}

#[derive(Debug, Deserialize)]
struct RawItem {
    label: String,
    kind: Option<String>,
    detail: Option<String>,
    insert: Option<String>,
    start: Option<usize>,
    end: Option<usize>,
    sort: Option<String>,
    filter: Option<String>,
    #[serde(default)]
    deprecated: bool,
    documentation: Option<String>,
    #[serde(default)]
    snippet: bool,
    #[serde(default)]
    edits: Vec<RawEdit>,
}

#[derive(Debug, Deserialize)]
struct RawEdit {
    start: usize,
    end: usize,
    insert: String,
}

/// A service's `completion` answer for the UTF-16 `offset` of `document`, offsets in UTF-16.
/// An item whose range or one of whose edits is not in the text, or whose range does not reach
/// `offset`, is left out.
pub fn completions(
    plugin: &PluginId,
    document: &ServedDocument,
    offset: usize,
    answer: &Value,
) -> Result<Completions> {
    if let Some(host) = &document.host {
        let at = sent_offset(document, offset);
        let answer = host.completions(&document.text, at, answer);
        return completions(plugin, &host.document, offset, &answer);
    }
    let raw: RawCompletions = serde_json::from_value(answer.clone()).map_err(|e| {
        Error::new("language.service.answer")
            .with("plugin", plugin.as_str())
            .with("reason", e.to_string())
    })?;
    let text = &document.text;
    let at = byte_offset(text, offset);
    let word = word_before(text, at);
    let width = raw.items.len().to_string().len();
    let mut items = Vec::new();
    for (index, item) in raw.items.into_iter().enumerate() {
        let start = item.start.unwrap_or(word);
        let end = item.end.unwrap_or(at);
        if start > at || end < at {
            continue;
        }
        let (Some(from), Some(to)) = (utf16_offset(text, start), utf16_offset(text, end)) else {
            continue;
        };
        let additional_edits: Option<Vec<TextEdit>> = item
            .edits
            .into_iter()
            .map(|edit| {
                (edit.start <= edit.end).then_some(())?;
                Some(TextEdit {
                    from: utf16_offset(text, edit.start)?,
                    to: utf16_offset(text, edit.end)?,
                    insert: edit.insert,
                })
            })
            .collect();
        let Some(additional_edits) = additional_edits else {
            continue;
        };
        items.push(CompletionItem {
            detail: item.detail,
            kind: item.kind.as_deref().and_then(features::kind_named),
            from,
            to,
            insert: item.insert.unwrap_or_else(|| item.label.clone()),
            additional_edits,
            documentation: item.documentation,
            sort: item.sort.unwrap_or_else(|| format!("{index:0width$}")),
            filter: item.filter.unwrap_or_else(|| item.label.clone()),
            deprecated: item.deprecated,
            snippet: item.snippet,
            select: None,
            label: item.label,
        });
    }
    Ok(Completions {
        items,
        incomplete: raw.incomplete,
    })
}

#[derive(Debug, Deserialize)]
struct RawTarget {
    path: PathBuf,
    start: usize,
    end: usize,
}

/// The places `answer` names, those in a text injected in a file as places of that file.
pub fn on_host(document: &ServedDocument, answer: Value) -> Value {
    match &document.host {
        Some(host) => host.places(&document.path, &answer),
        None => answer,
    }
}

/// The places of a `definition` answer, each in the text `text_of` gives for its file (the
/// open document, else the file). Places in files without text, outside it or not on
/// character boundaries are left out.
pub fn targets(
    plugin: &PluginId,
    answer: &Value,
    text_of: impl Fn(&Path) -> Option<String>,
) -> Result<Vec<Target>> {
    let raw: Vec<RawTarget> = serde_json::from_value(answer.clone()).map_err(|e| {
        Error::new("language.service.answer")
            .with("plugin", plugin.as_str())
            .with("reason", e.to_string())
    })?;
    let mut targets = Vec::new();
    for target in raw {
        if !target.path.is_absolute() || target.end < target.start {
            continue;
        }
        let Some(text) = text_of(&target.path) else {
            continue;
        };
        let (Some(start), Some(end)) = (
            utf16_offset(&text, target.start),
            utf16_offset(&text, target.end),
        ) else {
            continue;
        };
        targets.push(Target {
            range: LineIndex::new(&text).range(start, end),
            path: target.path,
        });
    }
    Ok(targets)
}

#[derive(Debug, Deserialize)]
struct RawHierarchyItem {
    name: String,
    kind: String,
    detail: Option<String>,
    path: Option<PathBuf>,
    start: Option<usize>,
    end: Option<usize>,
    #[serde(default)]
    calls: Vec<RawTarget>,
}

/// The items of a `typeHierarchy` or `callHierarchy` answer of the service `provider`, places
/// in the text `text_of` gives for their files. An item keeps its place only when it is in the
/// text; a call outside it is left out.
pub fn hierarchy_items(
    plugin: &PluginId,
    provider: &str,
    answer: &Value,
    text_of: impl Fn(&Path) -> Option<String>,
) -> Result<Vec<HierarchyItem>> {
    let invalid = |e: serde_json::Error| {
        Error::new("language.service.answer")
            .with("plugin", plugin.as_str())
            .with("reason", e.to_string())
    };
    let items = answer.as_array().cloned().unwrap_or_default();
    let mut found = Vec::new();
    for item in items {
        let raw: RawHierarchyItem = serde_json::from_value(item.clone()).map_err(invalid)?;
        let target = match (raw.path, raw.start, raw.end) {
            (Some(path), Some(start), Some(end)) => {
                let places = json!([{ "path": path, "start": start, "end": end }]);
                targets(plugin, &places, &text_of)?.pop()
            }
            _ => None,
        };
        let calls = serde_json::to_value(
            raw.calls
                .iter()
                .map(|c| json!({ "path": c.path, "start": c.start, "end": c.end }))
                .collect::<Vec<_>>(),
        )
        .map_err(invalid)?;
        found.push(HierarchyItem {
            name: raw.name,
            kind: raw.kind,
            detail: raw.detail,
            target,
            calls: targets(plugin, &calls, &text_of)?,
            provider: provider.to_string(),
            data: item,
        });
    }
    Ok(found)
}

#[cfg(test)]
#[path = "language_services_test.rs"]
mod tests;
