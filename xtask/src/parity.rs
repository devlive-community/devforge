//! `cargo xtask api-parity`: the WIT interfaces offered to WASM plugins and the Rust API of
//! native plugins must stay equivalent.
//!
//! `crates/plugin-host/devforge-plugin-api/parity.toml` pairs every function of the plugin
//! world with the Rust item that does the same, or records it as a known gap with the reason.
//! Every public method of the Rust surface must likewise be paired with a WIT function or
//! listed as Rust-only. The check fails on anything unpaired and on entries that name a
//! function or method that no longer exists, so neither side can change without the other
//! being considered.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::Deserialize;
use wit_parser::{Resolve, WorldItem};

use crate::shell;

const TABLE: &str = "crates/plugin-host/devforge-plugin-api/parity.toml";
const RUST_API: &str = "crates/plugin-host/devforge-plugin-api/src";
const WIT_DIR: &str = "wit/platform";
const WORLD: &str = "plugin-world";

/// What a WIT function corresponds to in the Rust API.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Counterpart {
    /// `Type::method` of the Rust surface.
    Rust(String),
    /// No Rust counterpart yet; the reason says why or what native plugins use instead.
    Gap { gap: String },
}

/// The parity table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Table {
    /// Rust types and traits whose public methods form the native plugin API.
    pub surface: Vec<String>,
    /// `interface.function` (or `interface.resource.method`) to its counterpart.
    pub wit: BTreeMap<String, Counterpart>,
    /// Rust methods without a WIT counterpart, with the reason.
    #[serde(default)]
    pub rust_only: BTreeMap<String, String>,
}

impl Table {
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|err| format!("{TABLE}: {err}"))
    }
}

/// Every function the plugin world imports or exports, as `interface.function`, with resource
/// methods as `interface.resource.method`. Shared type interfaces have no functions.
pub fn wit_functions(dir: &Path, world: &str) -> Result<BTreeSet<String>, String> {
    let mut resolve = Resolve::new();
    let (package, _) = resolve
        .push_dir(dir)
        .map_err(|err| format!("{}: {err:#}", dir.display()))?;
    let world = resolve
        .select_world(&[package], Some(world))
        .map_err(|err| format!("{world}: {err:#}"))?;
    let world = &resolve.worlds[world];
    let mut functions = BTreeSet::new();
    for item in world.imports.values().chain(world.exports.values()) {
        let WorldItem::Interface { id, .. } = item else {
            continue;
        };
        let interface = &resolve.interfaces[*id];
        let name = interface.name.as_deref().unwrap_or_default();
        for function in interface.functions.values() {
            let key = match function.kind.resource() {
                Some(resource) => {
                    let resource = resolve.types[resource].name.as_deref().unwrap_or_default();
                    format!("{name}.{resource}.{}", function.item_name())
                }
                None => format!("{name}.{}", function.item_name()),
            };
            functions.insert(key);
        }
    }
    Ok(functions)
}

fn is_public(vis: &syn::Visibility) -> bool {
    matches!(vis, syn::Visibility::Public(_))
}

/// The methods of `surface` declared in `source`, as `Type::method`: every method of a
/// public trait and every public method of an inherent impl.
pub fn rust_methods(source: &str, surface: &[String]) -> Result<BTreeSet<String>, String> {
    let file = syn::parse_file(source).map_err(|err| err.to_string())?;
    let mut methods = BTreeSet::new();
    for item in file.items {
        match item {
            syn::Item::Trait(item) if is_public(&item.vis) => {
                let name = item.ident.to_string();
                if !surface.contains(&name) {
                    continue;
                }
                for member in item.items {
                    if let syn::TraitItem::Fn(function) = member {
                        methods.insert(format!("{name}::{}", function.sig.ident));
                    }
                }
            }
            syn::Item::Impl(item) if item.trait_.is_none() => {
                let syn::Type::Path(path) = &*item.self_ty else {
                    continue;
                };
                let Some(name) = path.path.segments.last().map(|s| s.ident.to_string()) else {
                    continue;
                };
                if !surface.contains(&name) {
                    continue;
                }
                for member in item.items {
                    if let syn::ImplItem::Fn(function) = member
                        && is_public(&function.vis)
                    {
                        methods.insert(format!("{name}::{}", function.sig.ident));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(methods)
}

/// The outcome of comparing both sides with the table.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub problems: Vec<String>,
    pub paired: usize,
    pub gaps: usize,
}

/// Checks the table against the functions and methods that exist.
pub fn compare(table: &Table, wit: &BTreeSet<String>, rust: &BTreeSet<String>) -> Report {
    let mut report = Report::default();
    let mut used = BTreeSet::new();
    for function in wit {
        match table.wit.get(function) {
            None => report.problems.push(format!(
                "WIT function `{function}` has no entry: pair it with a Rust method or record a gap"
            )),
            Some(Counterpart::Rust(method)) => {
                if rust.contains(method) {
                    report.paired += 1;
                    used.insert(method.as_str());
                } else {
                    report.problems.push(format!(
                        "WIT function `{function}` is paired with `{method}`, which is not a method of the Rust surface"
                    ));
                }
            }
            Some(Counterpart::Gap { gap }) => {
                if gap.trim().is_empty() {
                    report.problems.push(format!(
                        "the gap of WIT function `{function}` needs a reason"
                    ));
                }
                report.gaps += 1;
            }
        }
    }
    for function in table.wit.keys().filter(|key| !wit.contains(*key)) {
        report.problems.push(format!(
            "entry `{function}` names no function of the plugin world"
        ));
    }
    for method in rust {
        let rust_only = table.rust_only.get(method);
        match (used.contains(method.as_str()), rust_only) {
            (false, None) => report.problems.push(format!(
                "Rust method `{method}` is paired with no WIT function: pair it or list it as rust-only"
            )),
            (true, Some(_)) => report.problems.push(format!(
                "Rust method `{method}` is paired with a WIT function and also listed as rust-only"
            )),
            (false, Some(reason)) if reason.trim().is_empty() => report
                .problems
                .push(format!("rust-only method `{method}` needs a reason")),
            _ => {}
        }
    }
    for method in table.rust_only.keys().filter(|key| !rust.contains(*key)) {
        report.problems.push(format!(
            "rust-only entry `{method}` names no method of the Rust surface"
        ));
    }
    report
}

fn rust_surface(dir: &Path, surface: &[String]) -> Result<BTreeSet<String>, String> {
    let mut methods = BTreeSet::new();
    let listing = fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    for entry in listing.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !name.ends_with(".rs") || name.ends_with("_test.rs") {
            continue;
        }
        let source =
            fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let found =
            rust_methods(&source, surface).map_err(|err| format!("{}: {err}", path.display()))?;
        methods.extend(found);
    }
    Ok(methods)
}

/// `cargo xtask api-parity`
pub fn run(_args: &[String]) -> Result<(), String> {
    let root = shell::repo_root();
    let text = fs::read_to_string(root.join(TABLE)).map_err(|err| format!("{TABLE}: {err}"))?;
    let table = Table::parse(&text)?;
    let wit = wit_functions(&root.join(WIT_DIR), WORLD)?;
    let rust = rust_surface(&root.join(RUST_API), &table.surface)?;
    let report = compare(&table, &wit, &rust);
    for problem in &report.problems {
        eprintln!("{TABLE}: {problem}");
    }
    if !report.problems.is_empty() {
        return Err(format!(
            "{} api parity problem(s) found",
            report.problems.len()
        ));
    }
    println!(
        "api parity: {} WIT functions paired, {} known gaps, {} rust-only methods",
        report.paired,
        report.gaps,
        table.rust_only.len()
    );
    Ok(())
}

#[cfg(test)]
#[path = "parity_test.rs"]
mod tests;
