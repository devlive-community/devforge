//! Menus built from actions and action groups.
//!
//! An action is a command with a presentation (text key, keybinding, `when` condition). Actions
//! and groups are placed into groups: `"MainMenu.File@after:open"` puts an item into the group
//! `MainMenu.File` after the item `open`. A popup group becomes a submenu; any other group is
//! drawn inline, separated from its neighbours. Resolving a menu evaluates every `when`
//! condition and command enablement against a context, so the result is what the user sees
//! right now; empty submenus and doubled separators disappear.
//!
//! Some actions are carried out by the windowing system rather than by a command (copy, paste,
//! minimize, quit): they name a role instead.

use std::sync::RwLock;

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{Order, resolve_order};
use serde::{Deserialize, Serialize};

use crate::commands::CommandRegistry;
use crate::when::{ContextKeys, WhenExpr};

/// Deepest nesting of groups; deeper placements are ignored, and so is a group placed inside
/// itself.
const MAX_DEPTH: usize = 8;

/// Where an action or group goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub group: String,
    pub order: Order,
}

impl Placement {
    /// `group`, `group@first`, `group@last`, `group@before:id` or `group@after:id`.
    pub fn parse(text: &str) -> Result<Self> {
        let invalid = || Error::new("menu.placement.invalid").with("placement", text);
        let (group, order) = match text.split_once('@') {
            None => (text, Order::Any),
            Some((group, "first")) => (group, Order::First),
            Some((group, "last")) => (group, Order::Last),
            Some((group, anchor)) => match anchor.split_once(':') {
                Some(("before", id)) if !id.is_empty() => (group, Order::Before(id.to_string())),
                Some(("after", id)) if !id.is_empty() => (group, Order::After(id.to_string())),
                _ => return Err(invalid()),
            },
        };
        if group.trim().is_empty() || group.contains(char::is_whitespace) {
            return Err(invalid());
        }
        Ok(Self {
            group: group.to_string(),
            order,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionDef {
    pub id: String,
    pub plugin: PluginId,
    /// The command run; empty for a role action.
    pub command: String,
    /// Translation key in the plugin's messages.
    pub text: String,
    /// What the windowing system does instead of a command, e.g. `copy`.
    pub role: Option<String>,
    pub when: Option<WhenExpr>,
    /// Shown next to the text, e.g. `CmdOrCtrl+O`.
    pub keybinding: Option<String>,
    /// A built-in icon shown before the text where menus have pictures, e.g. `file-code`.
    pub icon: Option<String>,
    pub placements: Vec<Placement>,
}

impl ActionDef {
    /// Whether its command is one of its plugin's own that no code registered: the plugin's UI
    /// modules take it, in the window it is run in.
    pub fn is_for_ui(&self, commands: &CommandRegistry) -> bool {
        self.command
            .strip_prefix(self.plugin.as_str())
            .is_some_and(|rest| rest.starts_with('.'))
            && commands.info(&self.command).is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupDef {
    pub id: String,
    pub plugin: PluginId,
    /// Translation key; required for popup groups.
    pub text: Option<String>,
    /// Drawn as a submenu rather than inline.
    pub popup: bool,
    pub when: Option<WhenExpr>,
    pub placements: Vec<Placement>,
}

/// One entry of a resolved menu. Texts are still translation keys of `plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum MenuNode {
    #[serde(rename_all = "camelCase")]
    Action {
        id: String,
        plugin: PluginId,
        text: String,
        role: Option<String>,
        enabled: bool,
        keybinding: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Submenu {
        id: String,
        plugin: PluginId,
        text: String,
        children: Vec<MenuNode>,
    },
    Separator,
}

#[derive(Debug, Default)]
struct Inner {
    actions: Vec<ActionDef>,
    groups: Vec<GroupDef>,
}

/// Where an action sits (see [`MenuRegistry::place`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuPlace {
    /// The menu as a whole, such as the menu bar or a context menu.
    pub menu: String,
    /// The submenus leading to it, outermost first: whose text, and its translation key.
    pub submenus: Vec<(PluginId, String)>,
}

#[derive(Debug, Default)]
pub struct MenuRegistry {
    inner: RwLock<Inner>,
}

enum Item<'a> {
    Action(&'a ActionDef),
    Group(&'a GroupDef),
}

impl MenuRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an action, replacing one with the same id.
    pub fn add_action(&self, action: ActionDef) {
        let mut inner = self.inner.write().unwrap_or_else(|p| p.into_inner());
        inner.actions.retain(|a| a.id != action.id);
        inner.actions.push(action);
    }

    /// Adds a group, replacing one with the same id.
    pub fn add_group(&self, group: GroupDef) {
        let mut inner = self.inner.write().unwrap_or_else(|p| p.into_inner());
        inner.groups.retain(|g| g.id != group.id);
        inner.groups.push(group);
    }

    /// Puts `actions` in the place of those of `plugin` whose ids start with `prefix`.
    pub fn replace_actions(&self, plugin: &PluginId, prefix: &str, actions: Vec<ActionDef>) {
        let mut inner = self.inner.write().unwrap_or_else(|p| p.into_inner());
        inner
            .actions
            .retain(|a| &a.plugin != plugin || !a.id.starts_with(prefix));
        inner.actions.extend(actions);
    }

    /// Removes everything `plugin` contributed.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut inner = self.inner.write().unwrap_or_else(|p| p.into_inner());
        inner.actions.retain(|a| &a.plugin != plugin);
        inner.groups.retain(|g| &g.plugin != plugin);
    }

    /// Every action, in the order they were added.
    pub fn actions(&self) -> Vec<ActionDef> {
        let inner = self.inner.read().unwrap_or_else(|p| p.into_inner());
        inner.actions.clone()
    }

    pub fn action(&self, id: &str) -> Option<ActionDef> {
        let inner = self.inner.read().unwrap_or_else(|p| p.into_inner());
        inner.actions.iter().find(|a| a.id == id).cloned()
    }

    /// Where action `id` sits, whether it shows there now or not: in the menu `first` if it is
    /// in that, else in the first it names. `None` for one that is in no menu.
    pub fn place(&self, id: &str, first: &str) -> Option<MenuPlace> {
        let inner = self.inner.read().unwrap_or_else(|p| p.into_inner());
        let action = inner.actions.iter().find(|action| action.id == id)?;
        let mut places = Vec::new();
        for placement in &action.placements {
            climb(&inner, &placement.group, &mut Vec::new(), &mut places);
        }
        let at = places.iter().position(|place| place.menu == first);
        (!places.is_empty()).then(|| places.swap_remove(at.unwrap_or(0)))
    }

    /// The menu of `group` as it shows in `context`.
    pub fn resolve(
        &self,
        group: &str,
        context: &dyn ContextKeys,
        commands: &CommandRegistry,
    ) -> Vec<MenuNode> {
        let inner = self.inner.read().unwrap_or_else(|p| p.into_inner());
        let mut nodes = Vec::new();
        children(&inner, &mut vec![group], context, commands, &mut nodes);
        tidy(nodes)
    }
}

fn visible(when: Option<&WhenExpr>, context: &dyn ContextKeys) -> bool {
    when.is_none_or(|when| when.evaluate(context))
}

/// Appends the entries of the last group of `path` (the groups from the root down).
/// Collects the menus that `group` leads up to, `below` the groups on the way from the action.
fn climb<'a>(
    inner: &'a Inner,
    group: &'a str,
    below: &mut Vec<&'a GroupDef>,
    places: &mut Vec<MenuPlace>,
) {
    let Some(def) = inner.groups.iter().find(|def| def.id == group) else {
        // Not a group within another: a menu itself.
        let named = below.iter().rev().filter(|def| def.popup);
        places.push(MenuPlace {
            menu: group.to_string(),
            submenus: named
                .filter_map(|def| Some((def.plugin.clone(), def.text.clone()?)))
                .collect(),
        });
        return;
    };
    if below.len() >= MAX_DEPTH || below.iter().any(|other| other.id == def.id) {
        return;
    }
    below.push(def);
    for placement in &def.placements {
        climb(inner, &placement.group, below, places);
    }
    below.pop();
}

fn children<'a>(
    inner: &'a Inner,
    path: &mut Vec<&'a str>,
    context: &dyn ContextKeys,
    commands: &CommandRegistry,
    out: &mut Vec<MenuNode>,
) {
    let Some(&group) = path.last() else { return };
    if path.len() > MAX_DEPTH {
        return;
    }
    let mut items: Vec<(&str, &Order, Item<'_>)> = Vec::new();
    for action in &inner.actions {
        for placement in action.placements.iter().filter(|p| p.group == group) {
            items.push((&action.id, &placement.order, Item::Action(action)));
        }
    }
    for nested in &inner.groups {
        for placement in nested.placements.iter().filter(|p| p.group == group) {
            items.push((&nested.id, &placement.order, Item::Group(nested)));
        }
    }
    let keys: Vec<(Option<&str>, &Order)> = items
        .iter()
        .map(|(id, order, _)| (Some(*id), *order))
        .collect();
    for index in resolve_order(&keys) {
        match &items[index].2 {
            Item::Action(action) => {
                if !visible(action.when.as_ref(), context) {
                    continue;
                }
                let enabled = action.role.is_some()
                    || action.is_for_ui(commands)
                    || commands.is_enabled(&action.command, context);
                out.push(MenuNode::Action {
                    id: action.id.clone(),
                    plugin: action.plugin.clone(),
                    text: action.text.clone(),
                    role: action.role.clone(),
                    enabled,
                    keybinding: action.keybinding.clone(),
                    icon: action.icon.clone(),
                });
            }
            Item::Group(nested) => {
                if path.contains(&nested.id.as_str()) || !visible(nested.when.as_ref(), context) {
                    continue;
                }
                let mut inside = Vec::new();
                path.push(&nested.id);
                children(inner, path, context, commands, &mut inside);
                path.pop();
                let inside = tidy(inside);
                if inside.is_empty() {
                    continue;
                }
                if nested.popup {
                    out.push(MenuNode::Submenu {
                        id: nested.id.clone(),
                        plugin: nested.plugin.clone(),
                        text: nested.text.clone().unwrap_or_else(|| nested.id.clone()),
                        children: inside,
                    });
                } else {
                    out.push(MenuNode::Separator);
                    out.extend(inside);
                    out.push(MenuNode::Separator);
                }
            }
        }
    }
}

/// Drops separators at either end and repeated ones.
fn tidy(nodes: Vec<MenuNode>) -> Vec<MenuNode> {
    let mut out: Vec<MenuNode> = Vec::with_capacity(nodes.len());
    for node in nodes {
        let separator = node == MenuNode::Separator;
        if separator && out.last().is_none_or(|last| *last == MenuNode::Separator) {
            continue;
        }
        out.push(node);
    }
    if out.last() == Some(&MenuNode::Separator) {
        out.pop();
    }
    out
}

#[cfg(test)]
#[path = "menus_test.rs"]
mod tests;
