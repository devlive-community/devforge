//! Declarative contributions: everything a manifest contributes is registered from the
//! manifest alone, so menus, settings pages, tool windows and indexes appear before (and
//! without) the plugin's code running.

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{Extension, ExtensionPointDescriptor, ExtensionRegistry, Order, RegistryChange};
use devforge_plugin_manifest::Manifest;
use serde_json::Value;

/// Platform point receiving every plugin's `[[actions]]`.
pub const ACTIONS_POINT: &str = "org.devlive.devforge.platform.actions";
/// Platform point receiving every plugin's `[settings]`.
pub const SETTINGS_POINT: &str = "org.devlive.devforge.platform.settings";

/// An extension backed by plugin code. It is registered at load time from the manifest and
/// bound to the implementation when the plugin activates.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginExtension {
    pub plugin: PluginId,
    /// Implementation name exported by the plugin.
    pub implementation: String,
    /// The manifest entry, for the point owner's metadata.
    pub payload: Value,
}

/// What loading a manifest registered.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contributions {
    pub declared_points: Vec<String>,
    /// `(point, extension id)` of every registered extension.
    pub extensions: Vec<(String, Option<String>)>,
    /// Extensions left out because a plugin they require is not available.
    pub skipped: Vec<(String, Option<String>)>,
}

fn parse_order(text: &str) -> Option<Order> {
    match text {
        "first" => Some(Order::First),
        "last" => Some(Order::Last),
        "any" => Some(Order::Any),
        _ => {
            let (kind, id) = text.split_once(':')?;
            match kind {
                "before" => Some(Order::Before(id.to_string())),
                "after" => Some(Order::After(id.to_string())),
                _ => None,
            }
        }
    }
}

fn extension_from(plugin: &PluginId, point: &str, payload: &Value) -> Result<Extension> {
    let implementation = payload.get("impl").and_then(Value::as_str);
    let mut extension = match implementation {
        Some(name) => Extension::instance(
            plugin.clone(),
            PluginExtension {
                plugin: plugin.clone(),
                implementation: name.to_string(),
                payload: payload.clone(),
            },
        ),
        None => Extension::declared(plugin.clone(), payload.clone()),
    };
    if let Some(id) = payload.get("id").and_then(Value::as_str) {
        extension = extension.with_id(id);
    }
    if let Some(text) = payload.get("order").and_then(Value::as_str) {
        let order = parse_order(text).ok_or_else(|| {
            Error::new("plugin.contribution.invalid-order")
                .with("point", point)
                .with("order", text)
        })?;
        extension = extension.with_order(order);
    }
    Ok(extension)
}

/// Registers the points and extensions declared in `manifest`. Extensions whose `requires`
/// names a plugin for which `available` is false are skipped. Either everything is registered
/// or, on the first error, nothing of this plugin is left behind.
pub fn load_contributions(
    registry: &ExtensionRegistry,
    manifest: &Manifest,
    available: &dyn Fn(&PluginId) -> bool,
) -> Result<Contributions> {
    let plugin = manifest.id();
    let mut loaded = Contributions::default();
    let outcome = (|| -> Result<()> {
        for point in &manifest.extension_points {
            let id = manifest.extension_point_id(point);
            registry.declare(ExtensionPointDescriptor {
                id: id.clone(),
                owner: plugin.clone(),
                dynamic: point.dynamic,
                declarative: point.declarative,
            })?;
            loaded.declared_points.push(id);
        }
        for (point, payloads) in &manifest.extensions {
            for payload in payloads {
                let id = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let missing = payload
                    .get("requires")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(|required| PluginId::parse(required).map_or(true, |id| !available(&id)));
                if missing {
                    loaded.skipped.push((point.clone(), id));
                    continue;
                }
                registry
                    .register(point, extension_from(plugin, point, payload)?)
                    .map_err(|cause| {
                        Error::new("plugin.contribution.rejected")
                            .with("plugin", plugin.as_str())
                            .with("point", &**point)
                            .caused_by(cause)
                    })?;
                loaded.extensions.push((point.clone(), id));
            }
        }
        for action in &manifest.actions {
            let value = serde_json::to_value(action).map_err(|err| {
                Error::new("plugin.contribution.encode-failed").with("reason", err.to_string())
            })?;
            registry.register(
                ACTIONS_POINT,
                Extension::declared(plugin.clone(), value).with_id(&*action.id),
            )?;
            loaded
                .extensions
                .push((ACTIONS_POINT.to_string(), Some(action.id.clone())));
        }
        if let Some(settings) = &manifest.settings {
            let value = serde_json::to_value(settings).map_err(|err| {
                Error::new("plugin.contribution.encode-failed").with("reason", err.to_string())
            })?;
            registry.register(
                SETTINGS_POINT,
                Extension::declared(plugin.clone(), value).with_id(plugin.as_str()),
            )?;
            loaded
                .extensions
                .push((SETTINGS_POINT.to_string(), Some(plugin.to_string())));
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => Ok(loaded),
        Err(error) => {
            registry.unregister_plugin(plugin);
            Err(error)
        }
    }
}

/// Removes everything `plugin` contributed or declared.
pub fn unload_contributions(registry: &ExtensionRegistry, plugin: &PluginId) -> RegistryChange {
    registry.unregister_plugin(plugin)
}

#[cfg(test)]
#[path = "contributions_test.rs"]
mod tests;
