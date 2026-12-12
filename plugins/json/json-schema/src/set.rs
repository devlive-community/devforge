//! The schemas known so far, under their URLs, and what their `$id`s and anchors name.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::url::{resolve, split_fragment};

/// Schema documents by URL, with the places their `$id`, `id` and `$anchor` keywords name.
#[derive(Debug, Clone, Default)]
pub struct SchemaSet {
    docs: HashMap<String, Arc<Value>>,
    /// An identified schema's URL (with `#anchor` for anchors): its document's URL and its
    /// JSON pointer there.
    ids: HashMap<String, (String, String)>,
}

/// Keywords whose values are data, not schemas: no `$id` in them counts.
const DATA_KEYWORDS: [&str; 5] = ["enum", "const", "default", "examples", "example"];

impl SchemaSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the schema document read from `url` (its fragment, if any, is dropped).
    pub fn insert(&mut self, url: &str, schema: Arc<Value>) {
        let (url, _) = split_fragment(url);
        let url = url.to_string();
        let mut ids = Vec::new();
        index(&schema, &url, &mut String::new(), &mut ids, 0);
        for (id, pointer) in ids {
            self.ids.entry(id).or_insert_with(|| (url.clone(), pointer));
        }
        self.docs.insert(url, schema);
    }

    /// Whether the document at `url` (or a schema it identifies) is known.
    pub fn knows(&self, url: &str) -> bool {
        let (url, _) = split_fragment(url);
        self.docs.contains_key(url) || self.ids.contains_key(url)
    }

    /// The schema `url` names, and the base URL its own references resolve against; `None`
    /// when the document is not known or the fragment leads nowhere.
    pub fn lookup(&self, url: &str) -> Option<(&Value, String)> {
        let (document, fragment) = split_fragment(url);
        let (mut node, base) = if let Some(doc) = self.docs.get(document) {
            (&**doc, document.to_string())
        } else {
            let (doc_url, pointer) = self.ids.get(document)?;
            (
                follow(self.docs.get(doc_url)?, pointer)?,
                document.to_string(),
            )
        };
        if fragment.starts_with('/') {
            node = follow(node, &fragment)?;
        } else if !fragment.is_empty() {
            let (doc_url, pointer) = self.ids.get(&format!("{base}#{fragment}"))?;
            node = follow(self.docs.get(doc_url)?, pointer)?;
        }
        Some((node, base))
    }
}

/// The value at JSON pointer `pointer` in `value`.
fn follow<'a>(value: &'a Value, pointer: &str) -> Option<&'a Value> {
    if pointer.is_empty() {
        return Some(value);
    }
    let mut node = value;
    for token in pointer.strip_prefix('/')?.split('/') {
        let token = token.replace("~1", "/").replace("~0", "~");
        node = match node {
            Value::Object(map) => map.get(&token)?,
            Value::Array(items) => items.get(token.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(node)
}

/// Gathers what the identified schemas in `value` are called, with their pointers.
fn index(
    value: &Value,
    base: &str,
    pointer: &mut String,
    out: &mut Vec<(String, String)>,
    depth: usize,
) {
    if depth > 256 {
        return;
    }
    match value {
        Value::Object(map) => {
            let mut base = base.to_string();
            let id = map
                .get("$id")
                .or_else(|| map.get("id"))
                .and_then(Value::as_str);
            if let Some(id) = id {
                if let Some(anchor) = id.strip_prefix('#') {
                    // Draft 6 and 7 name anchors with a fragment-only `$id`.
                    out.push((format!("{base}#{anchor}"), pointer.clone()));
                } else {
                    let resolved = resolve(&base, id);
                    let (resolved, _) = split_fragment(&resolved);
                    base = resolved.to_string();
                    out.push((base.clone(), pointer.clone()));
                }
            }
            if let Some(anchor) = map.get("$anchor").and_then(Value::as_str) {
                out.push((format!("{base}#{anchor}"), pointer.clone()));
            }
            for (key, child) in map {
                if DATA_KEYWORDS.contains(&key.as_str()) {
                    continue;
                }
                let length = pointer.len();
                pointer.push('/');
                pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
                index(child, &base, pointer, out, depth + 1);
                pointer.truncate(length);
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                let length = pointer.len();
                pointer.push('/');
                pointer.push_str(&i.to_string());
                index(child, base, pointer, out, depth + 1);
                pointer.truncate(length);
            }
        }
        _ => {}
    }
}
