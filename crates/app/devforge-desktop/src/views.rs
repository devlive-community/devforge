//! Declarative plugin views.
//!
//! A plugin describes a view as a tree of components in its package (`ui/views/*.toml` or
//! `.json`): layout (`column`, `row`, `tabs`), `toolbar`, `search`, `list`, `tree`, `table`,
//! `empty`, `markdown` and `progress`. The host draws it with its own components, so plugin
//! views look like the rest of the IDE in every theme and need no plugin code in the page.
//! Texts are translation keys of the plugin; data shown in lists, trees and tables is the
//! plugin's own and is passed through as is.
//!
//! Collections take their items from the view itself (`items`) or from a data provider
//! (`provider`): one the platform offers under that name, or else one the view's own plugin
//! serves from its code (see `backends.rs`). Either way the page asks the core for one page
//! at a time, with the search text; the core filters inline items itself. When a provider's
//! data changes, the views using it hear `views/changed` and load again.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::sessions::{Listeners, from_value, to_value};

/// Sent to every session when the data of a view changed: `{ "view": … }`.
pub const CHANGED: &str = "views/changed";

/// Supplies the items of collections that name it as their source.
pub trait ViewProvider: Send + Sync + std::fmt::Debug {
    /// One page of the items below `parent` (the top level if `None`) for `window`.
    fn page(
        &self,
        window: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page>;
}

/// Data providers in plugins' own code, for the views of the same plugin.
pub trait PluginProviders: Send + Sync + std::fmt::Debug {
    /// One page of `plugin`'s provider `provider` for `window`.
    #[allow(clippy::too_many_arguments)]
    fn page(
        &self,
        plugin: &PluginId,
        window: &str,
        provider: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page>;
}

/// Most items one `views/data` request returns.
pub const MAX_PAGE: usize = 500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    deny_unknown_fields
)]
pub enum ViewNode {
    Column {
        children: Vec<ViewNode>,
    },
    Row {
        children: Vec<ViewNode>,
    },
    Tabs {
        tabs: Vec<TabSpec>,
    },
    Toolbar {
        items: Vec<ToolbarItem>,
    },
    /// Filters the collection `target` as the user types.
    Search {
        target: String,
        #[serde(default)]
        placeholder: Option<String>,
    },
    List {
        id: String,
        source: Source,
        item: ItemTemplate,
        /// Run when an item is chosen with a single click or the arrow keys.
        #[serde(default)]
        on_select: Option<Invoke>,
        #[serde(default)]
        on_activate: Option<Invoke>,
        /// The menu group its items' context menu shows, such as `ProjectView.Popup`.
        #[serde(default)]
        context_menu: Option<String>,
        #[serde(default)]
        empty: Option<String>,
    },
    Tree {
        id: String,
        source: Source,
        item: ItemTemplate,
        /// Run when an item is chosen with a single click or the arrow keys.
        #[serde(default)]
        on_select: Option<Invoke>,
        #[serde(default)]
        on_activate: Option<Invoke>,
        /// Run when items are dragged onto an item whose `droppable` field is true, with
        /// `{items, target}`.
        #[serde(default)]
        on_drop: Option<Invoke>,
        /// Several items can be selected; commands then get them as `items` beside `item`.
        #[serde(default)]
        multiple: bool,
        /// Commands run for the selected items by a key pressed in the tree: `Delete`, `F2`, or
        /// `Mod+c` with the system's main modifier.
        #[serde(default)]
        keys: std::collections::BTreeMap<String, Invoke>,
        /// The field of its items holding a file path: the tree takes part in Select in
        /// Project View, opening the folders down to a file and selecting it.
        #[serde(default)]
        reveal: Option<String>,
        /// With `reveal`: the menu group New in the window's title bar shows for the selected
        /// item, such as `ProjectView.Popup.New`.
        #[serde(default)]
        create: Option<String>,
        /// With `reveal`: settings of the plugin the window's title bar offers as options.
        #[serde(default)]
        options: Vec<String>,
        /// The menu group its items' context menu shows, such as `ProjectView.Popup`.
        #[serde(default)]
        context_menu: Option<String>,
        #[serde(default)]
        empty: Option<String>,
    },
    Table {
        id: String,
        source: Source,
        columns: Vec<ColumnSpec>,
        /// Run when an item is chosen with a single click or the arrow keys.
        #[serde(default)]
        on_select: Option<Invoke>,
        #[serde(default)]
        on_activate: Option<Invoke>,
        /// The menu group its items' context menu shows, such as `ProjectView.Popup`.
        #[serde(default)]
        context_menu: Option<String>,
        #[serde(default)]
        empty: Option<String>,
    },
    Empty {
        title: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        icon: Option<String>,
        /// An action id of the plugin, shown as a button.
        #[serde(default)]
        action: Option<String>,
    },
    /// Text in a small Markdown subset (headings, paragraphs, lists, code, emphasis, links).
    Markdown {
        text: String,
    },
    Progress {
        /// From 0 to 1; indeterminate without.
        #[serde(default)]
        value: Option<f64>,
        #[serde(default)]
        label: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TabSpec {
    pub title: String,
    pub content: ViewNode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", untagged)]
pub enum ToolbarItem {
    /// An action id of the plugin.
    Action {
        action: String,
    },
    Separator {
        separator: bool,
    },
}

/// Where a collection's items come from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", untagged)]
pub enum Source {
    Provider { provider: String },
    Inline { items: Vec<Value> },
}

/// Which fields of an item show where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemTemplate {
    pub text: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// The field with the size of a file in bytes.
    #[serde(default)]
    pub size: Option<String>,
    /// The field with when a file changed, in milliseconds since 1970.
    #[serde(default)]
    pub modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ColumnSpec {
    pub field: String,
    pub title: String,
    /// Share of the width; columns without one split the rest.
    #[serde(default)]
    pub width: Option<u32>,
}

/// A plugin command to run with the item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Invoke {
    pub command: String,
}

/// A view as `views/get` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewInfo {
    pub plugin: PluginId,
    pub root: ViewNode,
    /// Text keys of the plugin's actions, for toolbars and buttons.
    pub actions: BTreeMap<String, String>,
}

/// One page of a collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// Items as the plugin gave them; tree items say whether they have children.
    pub items: Vec<Value>,
    /// Items matching the search in all pages.
    pub total: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetParams {
    view: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataParams {
    view: String,
    node: String,
    /// The tree item whose children are wanted; `None` for the top level.
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    query: String,
    #[serde(default)]
    offset: usize,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    100
}

/// Reads and checks a view file; `.toml` and `.json` are understood.
pub fn read_view(file: &Path) -> Result<ViewNode> {
    let failed = |reason: String| {
        Error::new("view.invalid")
            .with("file", file.display().to_string())
            .with("reason", reason)
    };
    let text = std::fs::read_to_string(file).map_err(|e| failed(e.to_string()))?;
    let value: Value = match file.extension().and_then(|e| e.to_str()) {
        Some("toml") => {
            let table: toml::Table = toml::from_str(&text).map_err(|e| failed(e.to_string()))?;
            serde_json::to_value(table).map_err(|e| failed(e.to_string()))?
        }
        Some("json") => serde_json::from_str(&text).map_err(|e| failed(e.to_string()))?,
        _ => return Err(failed("a view is a .toml or .json file".into())),
    };
    let root: ViewNode = serde_json::from_value(value).map_err(|e| failed(e.to_string()))?;
    check(&root).map_err(failed)?;
    Ok(root)
}

/// Rules serde cannot express: collection ids are unique and searches point at one.
fn check(root: &ViewNode) -> std::result::Result<(), String> {
    let mut collections = Vec::new();
    let mut searches = Vec::new();
    walk(root, &mut |node| match node {
        ViewNode::List { id, .. } | ViewNode::Tree { id, .. } | ViewNode::Table { id, .. } => {
            collections.push(id.clone());
        }
        ViewNode::Search { target, .. } => searches.push(target.clone()),
        _ => {}
    });
    let mut seen = std::collections::BTreeSet::new();
    for id in &collections {
        if !seen.insert(id) {
            return Err(format!("two collections are called `{id}`"));
        }
    }
    if let Some(target) = searches.iter().find(|t| !seen.contains(t)) {
        return Err(format!(
            "the search targets `{target}`, which is not a collection"
        ));
    }
    Ok(())
}

fn walk(node: &ViewNode, visit: &mut dyn FnMut(&ViewNode)) {
    visit(node);
    match node {
        ViewNode::Column { children } | ViewNode::Row { children } => {
            for child in children {
                walk(child, visit);
            }
        }
        ViewNode::Tabs { tabs } => {
            for tab in tabs {
                walk(&tab.content, visit);
            }
        }
        _ => {}
    }
}

/// The list, tree or table called `id`.
fn collection<'a>(node: &'a ViewNode, id: &str) -> Option<&'a ViewNode> {
    match node {
        ViewNode::List { id: own, .. }
        | ViewNode::Tree { id: own, .. }
        | ViewNode::Table { id: own, .. }
            if own == id =>
        {
            Some(node)
        }
        ViewNode::Column { children } | ViewNode::Row { children } => {
            children.iter().find_map(|child| collection(child, id))
        }
        ViewNode::Tabs { tabs } => tabs.iter().find_map(|tab| collection(&tab.content, id)),
        _ => None,
    }
}

/// Whether any text field of `item` (or, in a tree, of a descendant) contains `query`.
fn matches(item: &Value, query: &str, tree: bool) -> bool {
    let Some(object) = item.as_object() else {
        return item
            .as_str()
            .is_some_and(|s| s.to_lowercase().contains(query));
    };
    let own = object.iter().any(|(key, value)| {
        key != "children"
            && match value {
                Value::String(text) => text.to_lowercase().contains(query),
                Value::Number(number) => number.to_string().contains(query),
                _ => false,
            }
    });
    own || (tree
        && object
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|children| children.iter().any(|c| matches(c, query, true))))
}

/// A tree item as served: its fields without the children, and whether it has any.
fn tree_item(item: &Value, query: &str) -> Value {
    let mut object = item.as_object().cloned().unwrap_or_else(Map::new);
    let children = object.remove("children");
    let has = children
        .as_ref()
        .and_then(Value::as_array)
        .is_some_and(|c| {
            c.iter()
                .any(|child| query.is_empty() || matches(child, query, true))
        });
    object.insert("hasChildren".into(), Value::Bool(has));
    Value::Object(object)
}

fn find_children<'a>(items: &'a [Value], parent: &str) -> Option<&'a [Value]> {
    for item in items {
        let children = item.get("children").and_then(Value::as_array);
        if item.get("id").and_then(Value::as_str) == Some(parent) {
            return Some(children.map_or(&[][..], Vec::as_slice));
        }
        if let Some(found) = children.and_then(|c| find_children(c, parent)) {
            return Some(found);
        }
    }
    None
}

#[derive(Debug, Default)]
pub struct Views {
    /// View files by the id of the tool window (or other place) showing them.
    views: RwLock<BTreeMap<String, ViewInfo>>,
    providers: RwLock<BTreeMap<String, Arc<dyn ViewProvider>>>,
    plugin_providers: RwLock<Option<Arc<dyn PluginProviders>>>,
    listeners: Listeners,
}

/// Whether any collection of `node` takes its items from `provider`.
pub(crate) fn uses_provider(node: &ViewNode, provider: &str) -> bool {
    let mut found = false;
    walk(node, &mut |n| {
        if let ViewNode::List { source, .. }
        | ViewNode::Tree { source, .. }
        | ViewNode::Table { source, .. } = n
            && matches!(source, Source::Provider { provider: own } if own == provider)
        {
            found = true;
        }
    });
    found
}

impl Views {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the view shown in `place` (e.g. a tool window id), with the text keys of the
    /// plugin's actions.
    pub fn add(
        &self,
        place: &str,
        plugin: PluginId,
        root: ViewNode,
        actions: BTreeMap<String, String>,
    ) {
        self.views
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(
                place.to_string(),
                ViewInfo {
                    plugin,
                    root,
                    actions,
                },
            );
    }

    /// Offers `provider` to views under `name`.
    pub fn add_provider(&self, name: &str, provider: Arc<dyn ViewProvider>) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(name.to_string(), provider);
    }

    /// Serves providers that are not the platform's from the views' own plugins.
    pub fn set_plugin_providers(&self, providers: Arc<dyn PluginProviders>) {
        *self
            .plugin_providers
            .write()
            .unwrap_or_else(|p| p.into_inner()) = Some(providers);
    }

    /// Tells the sessions showing `plugin`'s views fed by its own `provider` that its data
    /// changed.
    pub fn plugin_provider_changed(&self, plugin: &PluginId, provider: &str) {
        if self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains_key(provider)
        {
            // The platform's provider of that name feeds those views, not the plugin.
            return;
        }
        self.notify_users(|view| &view.plugin == plugin && uses_provider(&view.root, provider));
    }

    fn notify_users(&self, uses: impl Fn(&ViewInfo) -> bool) {
        let places: Vec<String> = self
            .views
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(_, view)| uses(view))
            .map(|(place, _)| place.clone())
            .collect();
        for place in places {
            self.listeners
                .notify(CHANGED, serde_json::json!({ "view": place }));
        }
    }

    /// Tells the sessions showing views fed by `provider` that its data changed.
    pub fn provider_changed(&self, provider: &str) {
        self.notify_users(|view| uses_provider(&view.root, provider));
    }

    /// Tells the session behind `endpoint` about changed data.
    pub fn listen(&self, endpoint: devforge_protocol::Endpoint) {
        self.listeners.listen(endpoint);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.views
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, view| &view.plugin != plugin);
    }

    pub fn get(&self, place: &str) -> Option<ViewInfo> {
        self.views
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(place)
            .cloned()
    }

    /// One page of collection `node` in the view at `place`, as window `window` sees it.
    #[allow(clippy::too_many_arguments)]
    pub fn data(
        &self,
        window: &str,
        place: &str,
        node: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        let view = self
            .get(place)
            .ok_or_else(|| Error::new("view.unknown").with("view", place))?;
        let target = collection(&view.root, node)
            .ok_or_else(|| Error::new("view.collection.unknown").with("collection", node))?;
        let (source, tree) = match target {
            ViewNode::List { source, .. } | ViewNode::Table { source, .. } => (source, false),
            ViewNode::Tree { source, .. } => (source, true),
            _ => return Err(Error::new("view.collection.unknown").with("collection", node)),
        };
        let items = match source {
            Source::Inline { items } => items,
            Source::Provider { provider } => {
                let found = self
                    .providers
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(provider)
                    .cloned();
                let limit = limit.min(MAX_PAGE);
                if let Some(found) = found {
                    return found.page(window, parent, query, offset, limit);
                }
                let plugin_providers = self
                    .plugin_providers
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone();
                return match plugin_providers {
                    Some(own) => {
                        own.page(&view.plugin, window, provider, parent, query, offset, limit)
                    }
                    None => Err(Error::new("view.provider.unavailable")
                        .with("plugin", view.plugin.as_str())
                        .with("provider", provider.as_str())),
                };
            }
        };
        let query = query.trim().to_lowercase();
        let level: &[Value] = match parent {
            None => items,
            Some(parent) => find_children(items, parent)
                .ok_or_else(|| Error::new("view.item.unknown").with("item", parent))?,
        };
        let matching: Vec<&Value> = level
            .iter()
            .filter(|item| query.is_empty() || matches(item, &query, tree))
            .collect();
        let total = matching.len();
        let items = matching
            .into_iter()
            .skip(offset)
            .take(limit.min(MAX_PAGE))
            .map(|item| {
                if tree {
                    tree_item(item, &query)
                } else {
                    item.clone()
                }
            })
            .collect();
        Ok(Page { items, total })
    }

    /// Adds the `views/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("views/get", move |params, _context| {
            let params: GetParams = from_value(params)?;
            to_value(
                &this
                    .get(&params.view)
                    .ok_or_else(|| Error::new("view.unknown").with("view", params.view.as_str()))?,
            )
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("views/data", move |params, _context| {
            let params: DataParams = from_value(params)?;
            to_value(&this.data(
                &label,
                &params.view,
                &params.node,
                params.parent.as_deref(),
                &params.query,
                params.offset,
                params.limit,
            )?)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "views_test.rs"]
mod tests;
