//! What the IDE asks a language server about a document, and its answers turned into the
//! editor's terms: UTF-16 offsets in the document, plain text to insert, Markdown to show.

use std::path::PathBuf;

use serde::Serialize;
use serde_json::{Value, json};

use crate::lines::{LineIndex, Position, Range};
use crate::sync::SyncedDocument;
use crate::uri::location_path;

/// The params of a request at `offset` in `document`: `{textDocument, position}`.
pub fn position_params(document: &SyncedDocument, offset: usize) -> Value {
    json!({
        "textDocument": { "uri": document.uri() },
        "position": document.lines().position(offset),
    })
}

/// `textDocument/completion`'s params, invoked by the user or by typing `trigger`.
pub fn completion_params(document: &SyncedDocument, offset: usize, trigger: Option<&str>) -> Value {
    let mut params = position_params(document, offset);
    params["context"] = match trigger {
        Some(character) => json!({ "triggerKind": 2, "triggerCharacter": character }),
        None => json!({ "triggerKind": 1 }),
    };
    params
}

/// The characters that make the server offer completions on its own.
pub fn trigger_characters(capabilities: &Value) -> Vec<String> {
    capabilities["completionProvider"]["triggerCharacters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// A replacement in the document, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextEdit {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// A completion, ready to insert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionItem {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The item's kind by name: `method`, `class`, `keyword`…
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// What replaces `from..to`.
    pub from: usize,
    pub to: usize,
    pub insert: String,
    /// Other edits that come with it, such as an import.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub additional_edits: Vec<TextEdit>,
    /// Markdown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// What the item is ordered by, and filtered by.
    pub sort: String,
    pub filter: String,
    pub deprecated: bool,
    /// `insert` is a template with fields to fill in: `${name}` (its text the field's), `${1}`
    /// or `${1:name}` in that order, `${0}` the last stop; `\{` and `\}` are braces.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub snippet: bool,
    /// What to select in `insert` once it is in, in UTF-16 from its start; its end without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<(usize, usize)>,
}

/// The server's completions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Completions {
    pub items: Vec<CompletionItem>,
    /// More typing should ask again rather than filter these.
    pub incomplete: bool,
}

/// The protocol's completion kinds, by number.
const KINDS: &[&str] = &[
    "text",
    "method",
    "function",
    "constructor",
    "field",
    "variable",
    "class",
    "interface",
    "module",
    "property",
    "unit",
    "value",
    "enum",
    "keyword",
    "snippet",
    "color",
    "file",
    "reference",
    "folder",
    "enumMember",
    "constant",
    "struct",
    "event",
    "operator",
    "typeParameter",
];

/// A completion kind by name, as [`CompletionItem::kind`] holds it; `None` for one unknown.
pub fn kind_named(name: &str) -> Option<&'static str> {
    KINDS.iter().copied().find(|k| *k == name)
}

fn kind(value: &Value) -> Option<&'static str> {
    let number = usize::try_from(value.as_u64()?).ok()?;
    KINDS.get(number.checked_sub(1)?).copied()
}

/// Where the word before `offset` starts: completions without a range of their own replace it.
fn word_start(text: &str, lines: &LineIndex, offset: usize) -> usize {
    let line_start = lines.offset(Position {
        line: lines.position(offset).line,
        character: 0,
    });
    let units: Vec<u16> = text.encode_utf16().collect();
    let before = &units[line_start.min(units.len())..offset.min(units.len())];
    let chars: Vec<char> = char::decode_utf16(before.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    let word: usize = chars
        .iter()
        .rev()
        .take_while(|c| c.is_alphanumeric() || **c == '_' || **c == '$')
        .map(|c| c.len_utf16())
        .sum();
    offset - word
}

/// The text a snippet inserts: placeholders keep their default text, tab stops go. With it,
/// what its first stop covers in UTF-16 of the text (`$0` when there is no other), or `None`
/// without a stop.
pub fn plain_snippet(snippet: &str) -> (String, Option<(usize, usize)>) {
    let mut out = String::with_capacity(snippet.len());
    let mut stops = Vec::new();
    expand(snippet, &mut out, &mut stops);
    // `$0` is where the cursor goes last.
    let first = stops
        .into_iter()
        .min_by_key(|(number, ..)| number.checked_sub(1).unwrap_or(u32::MAX));
    let units = |text: &str| text.encode_utf16().count();
    let covers = first.map(|(_, from, to)| (units(&out[..from]), units(&out[..to])));
    (out, covers)
}

/// Writes the text of `snippet` to `out` and its stops, by number and bytes of `out`.
fn expand(snippet: &str, out: &mut String, stops: &mut Vec<(u32, usize, usize)>) {
    let mut chars = snippet.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '$' if chars.peek() == Some(&'{') => {
                chars.next();
                // `${1:text}` or `${1|a,b|}`: keep the text, or the first choice.
                let mut inner = String::new();
                let mut depth = 1;
                for next in chars.by_ref() {
                    match next {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    inner.push(next);
                }
                let rest = inner.trim_start_matches(|c: char| c.is_ascii_digit());
                let from = out.len();
                if let Some(text) = rest.strip_prefix(':') {
                    expand(text, out, stops);
                } else if let Some(choices) = rest.strip_prefix('|') {
                    out.push_str(choices.split([',', '|']).next().unwrap_or_default());
                }
                if let Ok(number) = inner[..inner.len() - rest.len()].parse() {
                    stops.push((number, from, out.len()));
                }
            }
            '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                let mut number = String::new();
                while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                    number.push(digit);
                }
                if let Ok(number) = number.parse() {
                    stops.push((number, out.len(), out.len()));
                }
            }
            _ => out.push(c),
        }
    }
}

fn text_edit(lines: &LineIndex, value: &Value) -> Option<TextEdit> {
    // A plain edit has `range`; an insert-or-replace edit has `insert` (the range we take).
    let range = value.get("range").or_else(|| value.get("insert"))?;
    let range: Range = serde_json::from_value(range.clone()).ok()?;
    let (from, to) = lines.offsets(range);
    Some(TextEdit {
        from,
        to,
        insert: value["newText"].as_str()?.to_string(),
    })
}

/// Markdown of the protocol's `MarkupContent`, `MarkedString` or a list of them.
pub fn markdown(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(markdown).collect();
            parts.join("\n\n---\n\n")
        }
        Value::Object(object) => {
            let value = object.get("value")?.as_str()?;
            match (object.get("kind"), object.get("language")) {
                (_, Some(language)) => {
                    format!("```{}\n{value}\n```", language.as_str().unwrap_or_default())
                }
                (Some(kind), _) if kind == "plaintext" => {
                    format!("```\n{value}\n```")
                }
                _ => value.to_string(),
            }
        }
        _ => return None,
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The completions of `answer` (`CompletionItem[]`, `CompletionList` or null) asked at
/// `offset`.
pub fn completions(document: &SyncedDocument, offset: usize, answer: &Value) -> Completions {
    let (items, incomplete) = match answer {
        Value::Array(items) => (items.as_slice(), false),
        Value::Object(list) => (
            list.get("items")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice),
            list.get("isIncomplete")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
        _ => (&[][..], false),
    };
    let defaults = &answer["itemDefaults"];
    let lines = document.lines();
    let start = word_start(document.text(), lines, offset);
    let items = items
        .iter()
        .filter_map(|item| {
            let label = item["label"].as_str()?.to_string();
            let snippet = item["insertTextFormat"]
                .as_u64()
                .or_else(|| defaults["insertTextFormat"].as_u64())
                == Some(2);
            let edit = item
                .get("textEdit")
                .and_then(|e| text_edit(lines, e))
                .or_else(|| {
                    let range = defaults.get("editRange")?;
                    let range = range.get("insert").unwrap_or(range);
                    let range: Range = serde_json::from_value(range.clone()).ok()?;
                    let (from, to) = lines.offsets(range);
                    let text = item["textEditText"]
                        .as_str()
                        .or_else(|| item["insertText"].as_str())
                        .unwrap_or(&label);
                    Some(TextEdit {
                        from,
                        to,
                        insert: text.to_string(),
                    })
                });
            let TextEdit { from, to, insert } = edit.unwrap_or_else(|| TextEdit {
                from: start,
                to: offset,
                insert: item["insertText"].as_str().unwrap_or(&label).to_string(),
            });
            let (insert, select) = if snippet {
                plain_snippet(&insert)
            } else {
                (insert, None)
            };
            let mut detail = item["detail"].as_str().map(str::to_string);
            if let Some(more) = item["labelDetails"]["description"].as_str()
                && detail.is_none()
            {
                detail = Some(more.to_string());
            }
            let deprecated = item["deprecated"].as_bool().unwrap_or(false)
                || item["tags"]
                    .as_array()
                    .is_some_and(|tags| tags.contains(&json!(1)));
            Some(CompletionItem {
                snippet: false,
                select,
                sort: item["sortText"].as_str().unwrap_or(&label).to_string(),
                filter: item["filterText"].as_str().unwrap_or(&label).to_string(),
                kind: kind(&item["kind"]),
                additional_edits: item["additionalTextEdits"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| text_edit(lines, e))
                    .collect(),
                documentation: markdown(&item["documentation"]),
                label,
                detail,
                from,
                to,
                insert,
                deprecated,
            })
        })
        .collect();
    Completions { items, incomplete }
}

/// What a hover shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hover {
    pub markdown: String,
    /// The range it is about, if the server said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<usize>,
}

/// The hover of `answer`; none for an empty one.
pub fn hover(document: &SyncedDocument, answer: &Value) -> Option<Hover> {
    let markdown = markdown(&answer["contents"])?;
    let range: Option<Range> = answer
        .get("range")
        .and_then(|r| serde_json::from_value(r.clone()).ok());
    let range = range.map(|r| document.lines().offsets(r));
    Some(Hover {
        markdown,
        from: range.map(|r| r.0),
        to: range.map(|r| r.1),
    })
}

/// `textDocument/signatureHelp`'s params at `offset`, asked by typing `trigger` or not.
pub fn signature_help_params(
    document: &SyncedDocument,
    offset: usize,
    trigger: Option<&str>,
) -> Value {
    let mut params = position_params(document, offset);
    params["context"] = match trigger {
        Some(character) => {
            json!({ "triggerKind": 2, "triggerCharacter": character, "isRetrigger": false })
        }
        None => json!({ "triggerKind": 1, "isRetrigger": false }),
    };
    params
}

/// The characters typed that ask a server with `capabilities` for signature help.
pub fn signature_triggers(capabilities: &Value) -> Vec<String> {
    let provider = &capabilities["signatureHelpProvider"];
    ["triggerCharacters", "retriggerCharacters"]
        .iter()
        .filter_map(|key| provider[key].as_array())
        .flatten()
        .filter_map(|c| c.as_str().map(str::to_string))
        .collect()
}

/// The parameters of a call: what each signature it may mean takes, and which is being
/// typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureHelp {
    pub signatures: Vec<Signature>,
    /// The signature that fits best.
    pub active: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Signature {
    /// Such as `substring(int beginIndex, int endIndex)`.
    pub label: String,
    /// Markdown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// Where each parameter is in the label: UTF-16 `[start, end]`.
    pub parameters: Vec<[usize; 2]>,
    /// The parameter the argument at the cursor goes to, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_parameter: Option<usize>,
}

/// The signature help of `answer`; none for an empty one.
pub fn signature_help(answer: &Value) -> Option<SignatureHelp> {
    let shared = answer["activeParameter"].as_u64().map(|n| n as usize);
    let signatures: Vec<Signature> = answer["signatures"]
        .as_array()?
        .iter()
        .filter_map(|signature| {
            let label = signature["label"].as_str()?.to_string();
            let units: Vec<u16> = label.encode_utf16().collect();
            let mut searched = 0;
            let parameters = signature["parameters"]
                .as_array()
                .map(|parameters| {
                    parameters
                        .iter()
                        .filter_map(|parameter| match &parameter["label"] {
                            Value::Array(pair) => {
                                let start = pair.first()?.as_u64()? as usize;
                                let end = pair.get(1)?.as_u64()? as usize;
                                (start <= end && end <= units.len()).then_some([start, end])
                            }
                            Value::String(text) => {
                                // The first place after the previous parameter.
                                let wanted: Vec<u16> = text.encode_utf16().collect();
                                let at = (searched..=units.len().checked_sub(wanted.len())?)
                                    .find(|&i| units[i..i + wanted.len()] == wanted[..])?;
                                searched = at + wanted.len();
                                Some([at, at + wanted.len()])
                            }
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let active_parameter = signature["activeParameter"]
                .as_u64()
                .map(|n| n as usize)
                .or(shared);
            Some(Signature {
                label,
                documentation: markdown(&signature["documentation"]),
                parameters,
                active_parameter,
            })
        })
        .collect();
    if signatures.is_empty() {
        return None;
    }
    let active = answer["activeSignature"]
        .as_u64()
        .map_or(0, |n| n as usize)
        .min(signatures.len() - 1);
    Some(SignatureHelp { signatures, active })
}

/// `textDocument/inlayHint`'s params for the UTF-16 range `from..to`.
pub fn inlay_hint_params(document: &SyncedDocument, from: usize, to: usize) -> Value {
    json!({
        "textDocument": { "uri": document.uri() },
        "range": document.lines().range(from, to),
    })
}

/// A short label shown in the text, which is not part of it: a parameter's name before an
/// argument, a type after a variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlayHint {
    /// UTF-16, where the label goes.
    pub offset: usize,
    pub label: String,
    /// `parameter`, `type` or `other`.
    pub kind: &'static str,
    /// Whether a space goes before or after it.
    pub pad_left: bool,
    pub pad_right: bool,
}

/// The inlay hints of `answer`.
pub fn inlay_hints(document: &SyncedDocument, answer: &Value) -> Vec<InlayHint> {
    let Some(hints) = answer.as_array() else {
        return Vec::new();
    };
    hints
        .iter()
        .filter_map(|hint| {
            let position: Position = serde_json::from_value(hint["position"].clone()).ok()?;
            let label = match &hint["label"] {
                Value::String(text) => text.clone(),
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(|part| part["value"].as_str())
                    .collect(),
                _ => return None,
            };
            if label.trim().is_empty() {
                return None;
            }
            Some(InlayHint {
                offset: document.lines().offset(position),
                label,
                kind: match hint["kind"].as_u64() {
                    Some(1) => "type",
                    Some(2) => "parameter",
                    _ => "other",
                },
                pad_left: hint["paddingLeft"].as_bool().unwrap_or(false),
                pad_right: hint["paddingRight"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// A place in a file, in the server's lines and characters: the editor maps them on the text
/// it opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub path: PathBuf,
    pub range: Range,
}

/// The places of `answer` (`Location`, `Location[]`, `LocationLink[]` or null) in files.
pub fn targets(answer: &Value) -> Vec<Target> {
    let items = match answer {
        Value::Array(items) => items.clone(),
        Value::Object(_) => vec![answer.clone()],
        _ => Vec::new(),
    };
    items
        .iter()
        .filter_map(|item| {
            let (uri, range) = match item.get("targetUri") {
                Some(uri) => (
                    uri,
                    item.get("targetSelectionRange")
                        .or_else(|| item.get("targetRange"))?,
                ),
                None => (item.get("uri")?, item.get("range")?),
            };
            Some(Target {
                path: PathBuf::from(location_path(uri.as_str()?)?),
                range: serde_json::from_value(range.clone()).ok()?,
            })
        })
        .collect()
}

/// One node of a type or call hierarchy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HierarchyItem {
    pub name: String,
    /// A symbol kind by name: `class`, `interface`, `method`…
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Its name where it is declared, when the file is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// For a caller or a callee: the calls that make it one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<Target>,
    /// What answered, to be asked again for what is under it.
    pub provider: String,
    /// The provider's own item.
    pub data: Value,
}

/// The name of an LSP `SymbolKind`.
pub fn symbol_kind(kind: &Value) -> &'static str {
    const NAMES: [&str; 26] = [
        "file",
        "module",
        "namespace",
        "package",
        "class",
        "method",
        "property",
        "field",
        "constructor",
        "enum",
        "interface",
        "function",
        "variable",
        "constant",
        "string",
        "number",
        "boolean",
        "array",
        "object",
        "key",
        "null",
        "enumMember",
        "struct",
        "event",
        "operator",
        "typeParameter",
    ];
    kind.as_u64()
        .and_then(|n| usize::try_from(n).ok()?.checked_sub(1))
        .and_then(|i| NAMES.get(i))
        .copied()
        .unwrap_or("object")
}

/// `textDocument/documentSymbol`'s params.
pub fn outline_params(document: &SyncedDocument) -> Value {
    json!({ "textDocument": { "uri": document.uri() } })
}

/// Something a file declares, with what is in it, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineItem {
    pub name: String,
    pub detail: Option<String>,
    /// A symbol kind by name: `class`, `interface`, `method`…
    pub kind: &'static str,
    pub from: usize,
    pub to: usize,
    /// Where its name is, which may come after comments and annotations.
    pub at: usize,
    pub children: Vec<OutlineItem>,
}

/// The outline a `documentSymbol` answer gives, in the order of the text: `DocumentSymbol[]`
/// as they nest, `SymbolInformation[]` nested by their ranges.
pub fn outline(document: &SyncedDocument, answer: &Value) -> Vec<OutlineItem> {
    let Some(symbols) = answer.as_array() else {
        return Vec::new();
    };
    if symbols
        .iter()
        .any(|symbol| symbol.get("location").is_some())
    {
        let flat = symbols
            .iter()
            .filter_map(|symbol| outline_item(document, symbol, &symbol["location"]["range"]))
            .collect();
        return nested(flat);
    }
    outline_level(document, symbols)
}

fn outline_level(document: &SyncedDocument, symbols: &[Value]) -> Vec<OutlineItem> {
    let mut level: Vec<OutlineItem> = symbols
        .iter()
        .filter_map(|symbol| outline_item(document, symbol, &symbol["range"]))
        .collect();
    level.sort_by_key(|item| item.from);
    level
}

fn outline_item(document: &SyncedDocument, symbol: &Value, range: &Value) -> Option<OutlineItem> {
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = one_line(symbol["name"].as_str()?);
    if name.is_empty() {
        return None;
    }
    let (from, to) = document
        .lines()
        .offsets(serde_json::from_value(range.clone()).ok()?);
    let at = serde_json::from_value(symbol["selectionRange"].clone())
        .map_or(from, |range| document.lines().offsets(range).0);
    Some(OutlineItem {
        name,
        detail: symbol["detail"]
            .as_str()
            .map(one_line)
            .filter(|detail| !detail.is_empty()),
        kind: symbol_kind(&symbol["kind"]),
        from,
        to,
        at: at.clamp(from, to.max(from)),
        children: symbol["children"]
            .as_array()
            .map(|children| outline_level(document, children))
            .unwrap_or_default(),
    })
}

/// `items` with each inside the smallest other whose range holds its own.
fn nested(mut items: Vec<OutlineItem>) -> Vec<OutlineItem> {
    // Whatever holds another comes before it.
    items.sort_by_key(|item| (item.from, std::cmp::Reverse(item.to)));
    let mut top: Vec<OutlineItem> = Vec::new();
    let mut open: Vec<OutlineItem> = Vec::new();
    let close = |open: &mut Vec<OutlineItem>, top: &mut Vec<OutlineItem>| {
        if let Some(done) = open.pop() {
            open.last_mut()
                .map_or(top, |parent| &mut parent.children)
                .push(done);
        }
    };
    for item in items {
        while open
            .last()
            .is_some_and(|parent| item.to > parent.to || item.from >= parent.to)
        {
            close(&mut open, &mut top);
        }
        open.push(item);
    }
    while !open.is_empty() {
        close(&mut open, &mut top);
    }
    top
}

/// A `TypeHierarchyItem` or `CallHierarchyItem` of a server, `provider` its name.
fn hierarchy_item(item: &Value, provider: &str) -> Option<HierarchyItem> {
    let target = item["uri"]
        .as_str()
        .and_then(location_path)
        .and_then(|path| {
            let range = item.get("selectionRange").or_else(|| item.get("range"))?;
            Some(Target {
                path: PathBuf::from(path),
                range: serde_json::from_value(range.clone()).ok()?,
            })
        });
    Some(HierarchyItem {
        name: item["name"].as_str()?.to_string(),
        kind: symbol_kind(&item["kind"]).to_string(),
        detail: item["detail"].as_str().map(str::to_string),
        target,
        calls: Vec::new(),
        provider: provider.to_string(),
        data: item.clone(),
    })
}

/// The items of a server's `prepare…Hierarchy`, `supertypes` or `subtypes` answer.
pub fn hierarchy_items(answer: &Value, provider: &str) -> Vec<HierarchyItem> {
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| hierarchy_item(item, provider))
        .collect()
}

/// The callers (`incomingCalls`, `[{from, fromRanges}]`) or callees (`outgoingCalls`,
/// `[{to, fromRanges}]`) a server answers about the item in the file `caller_file`: the ranges
/// of a callee's calls are in that file, a caller's in its own.
pub fn call_items(
    answer: &Value,
    provider: &str,
    incoming: bool,
    caller_file: Option<&std::path::Path>,
) -> Vec<HierarchyItem> {
    let field = if incoming { "from" } else { "to" };
    answer
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|call| {
            let mut item = hierarchy_item(&call[field], provider)?;
            let file = if incoming {
                item.target.as_ref().map(|t| t.path.clone())
            } else {
                caller_file.map(std::path::Path::to_path_buf)
            };
            if let Some(file) = file {
                item.calls = call["fromRanges"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|range| {
                        Some(Target {
                            path: file.clone(),
                            range: serde_json::from_value(range.clone()).ok()?,
                        })
                    })
                    .collect();
            }
            Some(item)
        })
        .collect()
}

/// A problem the server reported, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub from: usize,
    pub to: usize,
    /// `error`, `warning`, `info` or `hint`.
    pub severity: &'static str,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
}

/// The problems of `textDocument/publishDiagnostics`'s `params` on `document`.
pub fn diagnostics(document: &SyncedDocument, params: &Value) -> Vec<Diagnostic> {
    params["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let range: Range = serde_json::from_value(item["range"].clone()).ok()?;
            let (from, to) = document.lines().offsets(range);
            let severity = match item["severity"].as_u64() {
                Some(2) => "warning",
                Some(3) => "info",
                Some(4) => "hint",
                _ => "error",
            };
            let code = match &item["code"] {
                Value::String(code) => Some(code.clone()),
                Value::Number(code) => Some(code.to_string()),
                _ => None,
            };
            Some(Diagnostic {
                from,
                to,
                severity,
                message: item["message"].as_str()?.to_string(),
                source: item["source"].as_str().map(str::to_string),
                code,
            })
        })
        .collect()
}

/// One file's part of a server's `WorkspaceEdit`, in its order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileEdit {
    /// Text changes of the file at `path`: each range (in the file as it is) and its new text.
    Edit {
        path: PathBuf,
        edits: Vec<(Range, String)>,
    },
    Create {
        path: PathBuf,
    },
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    Delete {
        path: PathBuf,
    },
}

/// The changes of a `WorkspaceEdit` (`textDocument/rename`'s answer): its `documentChanges`
/// when it has them, else its `changes`. Files not on disk (no `file:` URI) are left out.
pub fn workspace_edit(answer: &Value) -> Vec<FileEdit> {
    let path = |uri: &Value| {
        uri.as_str()
            .filter(|uri| uri.starts_with("file:"))
            .and_then(location_path)
            .map(PathBuf::from)
    };
    let edits = |list: &Value| -> Vec<(Range, String)> {
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(|edit| {
                let range = serde_json::from_value(edit.get("range")?.clone()).ok()?;
                Some((range, edit.get("newText")?.as_str()?.to_string()))
            })
            .collect()
    };
    if let Some(changes) = answer.get("documentChanges").and_then(Value::as_array) {
        return changes
            .iter()
            .filter_map(|change| match change.get("kind").and_then(Value::as_str) {
                Some("create") => Some(FileEdit::Create {
                    path: path(change.get("uri")?)?,
                }),
                Some("rename") => Some(FileEdit::Rename {
                    from: path(change.get("oldUri")?)?,
                    to: path(change.get("newUri")?)?,
                }),
                Some("delete") => Some(FileEdit::Delete {
                    path: path(change.get("uri")?)?,
                }),
                _ => Some(FileEdit::Edit {
                    path: path(change.get("textDocument")?.get("uri")?)?,
                    edits: edits(change.get("edits")?),
                }),
            })
            .collect();
    }
    let mut found: Vec<FileEdit> = answer
        .get("changes")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(uri, list)| {
            Some(FileEdit::Edit {
                path: path(&Value::String(uri.clone()))?,
                edits: edits(list),
            })
        })
        .collect();
    found.sort_by(|a, b| match (a, b) {
        (FileEdit::Edit { path: a, .. }, FileEdit::Edit { path: b, .. }) => a.cmp(b),
        _ => std::cmp::Ordering::Equal,
    });
    found
}

#[cfg(test)]
#[path = "features_test.rs"]
mod tests;
