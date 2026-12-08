//! Plugins calling each other through extension points: a capability every plugin has,
//! knowing nothing of what the plugins do.
//!
//! A plugin declares a point (`[[extension-points]]`); others contribute to it
//! (`[[extensions."<owner id>.<name>"]]`), and those whose entry names code (`impl`) can be
//! called. The owner lists the contributions with `extensions/list` (`{point}` →
//! `[{plugin, id?, callable, data}]`) and calls one with `extensions/call`
//! (`{point, plugin, id?, method, args}`); the contributing plugin is started first if it is not
//! running and gets `plugin/callExtension` (`{implementation, method, args}`).
//!
//! Only the owner of a point reaches its extensions: contributing to a point is how a plugin
//! agrees to be called, and by whom.
//!
//! Errors: `extensions.point-unknown` (`point`), `extensions.not-owner` (`plugin`, `point`),
//! `extensions.not-found` (`point`, `plugin`, `id`), `extensions.not-callable` (`point`,
//! `plugin`, `id`), `extensions.ambiguous` (`point`, `plugin`).

use devforge_base::{Error, PluginId, Result};
use devforge_ext::ExtensionValue;
use devforge_plugin_manager::PluginExtension;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Plugins;
use crate::sessions::{from_value, to_value};

/// One extension contributed to a point, as its owner sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    pub plugin: PluginId,
    pub id: Option<String>,
    /// Whether it names code that can be called.
    pub callable: bool,
    /// The manifest entry.
    pub data: Value,
}

#[derive(Debug, Deserialize)]
struct ListParams {
    point: String,
}

#[derive(Debug, Deserialize)]
struct CallParams {
    point: String,
    plugin: PluginId,
    #[serde(default)]
    id: Option<String>,
    method: String,
    #[serde(default)]
    args: Value,
}

impl Plugins {
    /// Fails unless `caller` declares `point`.
    fn check_owner(&self, caller: &PluginId, point: &str) -> Result<()> {
        let descriptor = self
            .extensions
            .descriptor(point)
            .ok_or_else(|| Error::new("extensions.point-unknown").with("point", point))?;
        if &descriptor.owner != caller {
            return Err(Error::new("extensions.not-owner")
                .with("plugin", caller.as_str())
                .with("point", point));
        }
        Ok(())
    }

    /// Whether `contributor` contributes an extension to a point `owner` declares: then `owner`
    /// may act for it, such as reaching the hosts it was granted (see `plugin_network.rs`).
    pub fn contributes_to(&self, owner: &PluginId, contributor: &PluginId) -> bool {
        self.extensions.points().iter().any(|point| {
            self.extensions
                .descriptor(point)
                .is_some_and(|descriptor| &descriptor.owner == owner)
                && self
                    .extensions
                    .extensions(point)
                    .iter()
                    .any(|extension| &extension.plugin == contributor)
        })
    }

    /// The extensions contributed to `point`, which `caller` declares, in the point's order.
    pub fn contributions(&self, caller: &PluginId, point: &str) -> Result<Vec<Contribution>> {
        self.check_owner(caller, point)?;
        Ok(self
            .extensions
            .extensions(point)
            .iter()
            .map(|extension| {
                let (callable, data) = match &extension.value {
                    ExtensionValue::Declared(value) => (false, value.clone()),
                    ExtensionValue::Instance(_) => match extension.instance_of::<PluginExtension>()
                    {
                        Some(code) => (true, code.payload.clone()),
                        None => (false, Value::Null),
                    },
                };
                Contribution {
                    plugin: extension.plugin.clone(),
                    id: extension.id.clone(),
                    callable,
                    data,
                }
            })
            .collect())
    }

    /// Calls `method` of the extension `target` contributes to `point` (the one with `id`, or
    /// its only callable one) for `caller`, the point's owner.
    pub fn call_contribution(
        &self,
        caller: &PluginId,
        point: &str,
        target: &PluginId,
        id: Option<&str>,
        method: &str,
        args: &Value,
    ) -> Result<Value> {
        self.check_owner(caller, point)?;
        let extensions = self.extensions.extensions(point);
        let mut theirs = extensions
            .iter()
            .filter(|extension| &extension.plugin == target)
            .filter(|extension| id.is_none_or(|id| extension.id.as_deref() == Some(id)))
            .peekable();
        let found = || {
            Error::new("extensions.not-found")
                .with("point", point)
                .with("plugin", target.as_str())
                .with("id", id.unwrap_or_default())
        };
        theirs.peek().ok_or_else(found)?;
        let mut callable: Vec<_> = theirs
            .filter_map(|extension| extension.instance_of::<PluginExtension>())
            .collect();
        let code = match callable.len() {
            0 => {
                return Err(Error::new("extensions.not-callable")
                    .with("point", point)
                    .with("plugin", target.as_str())
                    .with("id", id.unwrap_or_default()));
            }
            1 => callable.remove(0),
            _ => {
                return Err(Error::new("extensions.ambiguous")
                    .with("point", point)
                    .with("plugin", target.as_str()));
            }
        };
        self.running(target)?
            .call_extension(&code.implementation, method, args)
    }

    /// Answers a plugin's own `extensions/*` request.
    pub fn extension_request(
        &self,
        caller: &PluginId,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "extensions/list" => {
                let ListParams { point } = from_value(params)?;
                to_value(&self.contributions(caller, &point)?)
            }
            "extensions/call" => {
                let p: CallParams = from_value(params)?;
                self.call_contribution(
                    caller,
                    &p.point,
                    &p.plugin,
                    p.id.as_deref(),
                    &p.method,
                    &p.args,
                )
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "plugin_extensions_test.rs"]
mod tests;
