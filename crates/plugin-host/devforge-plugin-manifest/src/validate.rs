//! Semantic checks the parser cannot express. Problems are error codes with parameters, so the
//! CLI and the plugin manager can translate them; warnings do not block installation.

use std::collections::BTreeSet;

use devforge_base::Error;
use devforge_core::WhenExpr;
use serde::{Deserialize, Serialize};

use crate::capability::{FsGrant, HostGrant, ProcessGrant, UI_PERMISSIONS, WORKSPACE_PERMISSIONS};
use crate::model::{Manifest, PluginKind, Runtime};

/// First-party id prefix; only first-party plugins may use the native runtime.
const FIRST_PARTY_PREFIX: &str = "org.devlive.devforge.";

const OS: &[&str] = &["macos", "windows", "linux"];
const ARCH: &[&str] = &["x86_64", "aarch64"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub problem: Error,
}

/// A parsed activation event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum ActivationEvent {
    /// Activate as soon as the plugin loads.
    Startup,
    /// A file matching the glob exists in an open project.
    WorkspaceContains(String),
    /// A command with this id, or with this prefix when it ends in `*`, is invoked.
    Command(String),
    View(String),
    Language(String),
    FileType(String),
    /// Another plugin activates (used by companions of a plugin).
    Plugin(String),
}

impl ActivationEvent {
    pub fn parse(text: &str) -> Option<Self> {
        if text == "*" || text == "onStartup" {
            return Some(Self::Startup);
        }
        let (kind, value) = text.split_once(':')?;
        if value.is_empty() {
            return None;
        }
        let value = value.to_string();
        Some(match kind {
            "workspaceContains" => Self::WorkspaceContains(value),
            "command" => Self::Command(value),
            "onView" => Self::View(value),
            "onLanguage" => Self::Language(value),
            "onFileType" => Self::FileType(value),
            "onPlugin" => Self::Plugin(value),
            _ => return None,
        })
    }
}

struct Report {
    diagnostics: Vec<Diagnostic>,
    plugin: String,
}

impl Report {
    fn error(&mut self, code: &'static str) -> &mut Error {
        self.push(Severity::Error, code)
    }

    fn warning(&mut self, code: &'static str) -> &mut Error {
        self.push(Severity::Warning, code)
    }

    fn push(&mut self, severity: Severity, code: &'static str) -> &mut Error {
        self.diagnostics.push(Diagnostic {
            severity,
            problem: Error::new(code).with("plugin", &*self.plugin),
        });
        let last = self.diagnostics.len() - 1;
        &mut self.diagnostics[last].problem
    }
}

/// Adds a parameter in place (the error builder consumes `self`).
fn with(error: &mut Error, key: &str, value: impl Into<devforge_base::ParamValue>) {
    let taken = std::mem::replace(error, Error::new("x.x"));
    *error = taken.with(key, value);
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && !name.ends_with('.')
        && !name.contains("..")
}

/// Checks a manifest on its own. Errors make the plugin uninstallable.
pub fn validate(manifest: &Manifest) -> Vec<Diagnostic> {
    let mut report = Report {
        diagnostics: Vec::new(),
        plugin: manifest.id().to_string(),
    };
    check_kind(manifest, &mut report);
    check_dependencies(manifest, &mut report);
    check_compatibility(manifest, &mut report);
    check_permissions(manifest, &mut report);
    check_activation(manifest, &mut report);
    check_contributions(manifest, &mut report);
    check_resources(manifest, &mut report);
    check_settings(manifest, &mut report);
    report
        .diagnostics
        .sort_by_key(|diagnostic| std::cmp::Reverse(diagnostic.severity));
    report.diagnostics
}

/// `[settings]`: a schema file or settings written in place, each with a unique `key` (letters,
/// digits, `_` and `-`, starting with a letter) and a `type`.
fn check_settings(manifest: &Manifest, report: &mut Report) {
    let Some(settings) = &manifest.settings else {
        return;
    };
    if settings.version == 0 {
        report.error("manifest.settings.invalid-version");
    }
    if settings.schema.is_some() == !settings.properties.is_empty() {
        report.error("manifest.settings.schema-or-properties");
    }
    let mut seen = BTreeSet::new();
    for property in &settings.properties {
        let key = property
            .get("key")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let plain = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !plain {
            with(report.error("manifest.settings.invalid-key"), "key", key);
            continue;
        }
        if !seen.insert(key) {
            with(report.error("manifest.settings.duplicate-key"), "key", key);
        }
        if property
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_none()
        {
            with(report.error("manifest.settings.missing-type"), "key", key);
        }
    }
}

fn check_kind(manifest: &Manifest, report: &mut Report) {
    let info = &manifest.plugin;
    match info.kind {
        PluginKind::Pack => {
            match &manifest.pack {
                None => {
                    report.error("manifest.pack.missing-members");
                }
                Some(pack) if pack.members.is_empty() => {
                    report.error("manifest.pack.missing-members");
                }
                Some(pack) => {
                    let mut seen = BTreeSet::new();
                    for member in &pack.members {
                        if !seen.insert(&member.id) {
                            with(
                                report.error("manifest.pack.duplicate-member"),
                                "member",
                                member.id.as_str(),
                            );
                        }
                        if &member.id == manifest.id() {
                            report.error("manifest.pack.contains-itself");
                        }
                    }
                }
            }
            let has_code = info.runtime.is_some()
                || info.entry.is_some()
                || !manifest.extensions.is_empty()
                || !manifest.services.is_empty()
                || !manifest.extension_points.is_empty()
                || !manifest.permissions.is_empty()
                || !manifest.resources.is_empty();
            if has_code {
                report.error("manifest.pack.has-contributions");
            }
        }
        PluginKind::LanguagePack => check_language_pack(manifest, report),
        PluginKind::Plugin => {
            if manifest.pack.is_some() {
                report.error("manifest.pack.not-a-pack");
            }
            if manifest.language_pack.is_some() {
                report.error("manifest.language-pack.not-a-language-pack");
            }
            match (info.runtime, &info.entry) {
                (Some(Runtime::Wasm | Runtime::Process), None) => {
                    report.error("manifest.entry.missing");
                }
                (None, Some(_)) => {
                    report.error("manifest.runtime.missing");
                }
                (None, None) if !manifest.services.is_empty() => {
                    report.error("manifest.runtime.missing");
                }
                _ => {}
            }
            if info.runtime == Some(Runtime::Native)
                && !info.id.as_str().starts_with(FIRST_PARTY_PREFIX)
            {
                report.error("manifest.runtime.native-forbidden");
            }
        }
    }
    if !info.name.contains('.') {
        with(
            report.warning("manifest.name.not-translated"),
            "name",
            &*info.name,
        );
    }
}

/// BCP 47 shape: a 2–3 letter language, then optional script, region or variant subtags.
fn valid_locale(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let language = parts.next().unwrap_or_default();
    (2..=3).contains(&language.len())
        && language.chars().all(|c| c.is_ascii_lowercase())
        && parts.all(|part| {
            (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

fn check_language_pack(manifest: &Manifest, report: &mut Report) {
    let info = &manifest.plugin;
    let has_more = info.runtime.is_some()
        || info.entry.is_some()
        || manifest.pack.is_some()
        || !manifest.resources.is_empty()
        || !manifest.extensions.is_empty()
        || !manifest.extension_points.is_empty()
        || !manifest.services.is_empty()
        || !manifest.actions.is_empty()
        || !manifest.permissions.is_empty()
        || !manifest.dependencies.is_empty()
        || !manifest.activation.on.is_empty();
    if has_more {
        report.error("manifest.language-pack.has-contributions");
    }
    let Some(pack) = &manifest.language_pack else {
        report.error("manifest.language-pack.missing");
        return;
    };
    if !valid_locale(&pack.locale) {
        with(
            report.error("manifest.language-pack.invalid-locale"),
            "locale",
            &*pack.locale,
        );
    }
    if pack.locale == "en" {
        // English is the source language shipped with every plugin.
        report.warning("manifest.language-pack.source-language");
    }
    if pack.targets.is_empty() {
        report.error("manifest.language-pack.no-targets");
    }
    let mut seen = BTreeSet::new();
    for target in &pack.targets {
        if !seen.insert(&target.plugin) {
            with(
                report.error("manifest.language-pack.duplicate-target"),
                "target",
                target.plugin.as_str(),
            );
        }
        if !target.file.ends_with(".json") {
            with(
                report.error("manifest.language-pack.invalid-file"),
                "path",
                &*target.file,
            );
        }
    }
}

const RESOURCE_OS: &[&str] = &["macos", "windows", "linux"];
const RESOURCE_ARCH: &[&str] = &["x86_64", "aarch64"];

/// The archive format of an archive resource, from its URL.
pub fn archive_format(url: &str) -> Option<&'static str> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if path.ends_with(".zip") {
        Some("zip")
    } else if path.ends_with(".tar.gz") || path.ends_with(".tgz") {
        Some("tar.gz")
    } else {
        None
    }
}

fn valid_platform(platform: &str) -> bool {
    platform == crate::ANY_PLATFORM
        || platform
            .split_once('-')
            .is_some_and(|(os, arch)| RESOURCE_OS.contains(&os) && RESOURCE_ARCH.contains(&arch))
}

fn valid_https(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        !rest.is_empty() && !rest.starts_with('/') && !rest.contains(char::is_whitespace)
    })
}

fn check_resources(manifest: &Manifest, report: &mut Report) {
    let mut seen = BTreeSet::new();
    for resource in &manifest.resources {
        let id = resource.id.as_str();
        if !valid_name(id) {
            with(report.error("manifest.resource.invalid-id"), "resource", id);
        }
        if resource.version.trim().is_empty() || resource.version.contains(['/', '\\', '@']) {
            with(
                report.error("manifest.resource.invalid-version"),
                "resource",
                id,
            );
        }
        if !valid_platform(&resource.platform) {
            let error = report.error("manifest.resource.invalid-platform");
            with(error, "resource", id);
            with(error, "platform", &*resource.platform);
        }
        if !seen.insert((id, resource.platform.as_str())) {
            let error = report.error("manifest.resource.duplicate");
            with(error, "resource", id);
            with(error, "platform", &*resource.platform);
        }
        let urls = std::iter::once(&resource.url).chain(
            resource
                .mirrors
                .iter()
                .filter(|mirror| !mirror.starts_with("@settings:")),
        );
        for url in urls {
            if !valid_https(url) {
                let error = report.error("manifest.resource.invalid-url");
                with(error, "resource", id);
                with(error, "url", &**url);
            }
        }
        if resource.kind == crate::ResourceKind::Archive && archive_format(&resource.url).is_none()
        {
            with(
                report.error("manifest.resource.unknown-archive"),
                "resource",
                id,
            );
        }
        let hex = resource.sha256.len() == 64
            && resource
                .sha256
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        if !hex {
            with(
                report.error("manifest.resource.invalid-sha256"),
                "resource",
                id,
            );
        }
        if resource.size == 0 {
            with(report.error("manifest.resource.empty"), "resource", id);
        }
    }
}

fn check_dependencies(manifest: &Manifest, report: &mut Report) {
    let me = manifest.id();
    for id in manifest
        .dependencies
        .keys()
        .chain(manifest.optional_dependencies.keys())
        .chain(manifest.incompatible.keys())
    {
        if id == me {
            report.error("manifest.dependency.self");
        }
    }
    for id in manifest.dependencies.keys() {
        if manifest.optional_dependencies.contains_key(id) {
            with(
                report.error("manifest.dependency.required-and-optional"),
                "dependency",
                id.as_str(),
            );
        }
        if manifest.incompatible.contains_key(id) {
            with(
                report.error("manifest.dependency.required-and-incompatible"),
                "dependency",
                id.as_str(),
            );
        }
    }
}

fn check_compatibility(manifest: &Manifest, report: &mut Report) {
    let compatibility = &manifest.compatibility;
    if compatibility.platform.is_none() {
        report.warning("manifest.compatibility.platform-missing");
    }
    for os in &compatibility.os {
        if !OS.contains(&os.as_str()) {
            with(
                report.error("manifest.compatibility.unknown-os"),
                "os",
                &**os,
            );
        }
    }
    for arch in &compatibility.arch {
        if !ARCH.contains(&arch.as_str()) {
            with(
                report.error("manifest.compatibility.unknown-arch"),
                "arch",
                &**arch,
            );
        }
    }
}

fn check_permissions(manifest: &Manifest, report: &mut Report) {
    let permissions = &manifest.permissions;
    let mut bad = |category: &str, entry: &str| {
        let error = report.error("manifest.permission.invalid");
        with(error, "category", category);
        with(error, "entry", entry);
    };
    for entry in &permissions.fs {
        if FsGrant::parse(entry).is_none() {
            bad("fs", entry);
        }
    }
    for entry in &permissions.process {
        if ProcessGrant::parse(entry).is_none() {
            bad("process", entry);
        }
    }
    for entry in &permissions.network {
        if HostGrant::parse(entry).is_none() {
            bad("network", entry);
        }
    }
    for entry in &permissions.workspace {
        if !WORKSPACE_PERMISSIONS.contains(&entry.as_str()) {
            bad("workspace", entry);
        }
    }
    for entry in &permissions.ui {
        if !UI_PERMISSIONS.contains(&entry.as_str()) {
            bad("ui", entry);
        }
    }
    for entry in &permissions.secrets {
        if entry != "own" {
            bad("secrets", entry);
        }
    }
    for entry in &permissions.accounts {
        if entry != "credentials" {
            bad("accounts", entry);
        }
    }
    for entry in &permissions.ai {
        if !matches!(
            entry.as_str(),
            "complete" | "ask" | "tools" | "organization" | "audit" | "agent"
        ) {
            bad("ai", entry);
        }
    }
}

fn check_activation(manifest: &Manifest, report: &mut Report) {
    for event in &manifest.activation.on {
        if ActivationEvent::parse(event).is_none() {
            with(
                report.error("manifest.activation.invalid"),
                "event",
                &**event,
            );
        }
    }
    let has_code = manifest.plugin.runtime.is_some();
    if has_code && manifest.activation.on.is_empty() {
        report.warning("manifest.activation.none");
    }
}

fn check_contributions(manifest: &Manifest, report: &mut Report) {
    let mut names = BTreeSet::new();
    for point in &manifest.extension_points {
        if !valid_name(&point.name) {
            with(
                report.error("manifest.extension-point.invalid-name"),
                "name",
                &*point.name,
            );
        }
        if !names.insert(&point.name) {
            with(
                report.error("manifest.extension-point.duplicate"),
                "name",
                &*point.name,
            );
        }
    }
    let declared: BTreeSet<_> = manifest
        .dependencies
        .keys()
        .chain(manifest.optional_dependencies.keys())
        .map(|id| id.as_str())
        .collect();
    for (point, payloads) in &manifest.extensions {
        // `<plugin id>.<name>`: at least the id's dots plus one.
        if !valid_name(point) || point.split('.').count() < 3 {
            with(
                report.error("manifest.extension.invalid-point"),
                "point",
                &**point,
            );
        }
        let owner_declared = point.starts_with("org.devlive.devforge.platform.")
            || point.starts_with("org.devlive.devforge.lang.")
            || point.starts_with(&format!("{}.", manifest.id()))
            || declared
                .iter()
                .any(|dep| point.starts_with(&format!("{dep}.")));
        if !owner_declared {
            with(
                report.warning("manifest.extension.owner-not-a-dependency"),
                "point",
                &**point,
            );
        }
        let mut ids = BTreeSet::new();
        for payload in payloads {
            let Some(table) = payload.as_object() else {
                with(
                    report.error("manifest.extension.not-a-table"),
                    "point",
                    &**point,
                );
                continue;
            };
            if let Some(id) = table.get("id").and_then(|v| v.as_str())
                && !ids.insert(id.to_string())
            {
                let error = report.error("manifest.extension.duplicate-id");
                with(error, "point", &**point);
                with(error, "id", id);
            }
            for required in table
                .get("requires")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
            {
                if !declared.contains(required) {
                    let error = report.error("manifest.extension.requires-undeclared");
                    with(error, "point", &**point);
                    with(error, "requires", required);
                }
            }
        }
    }
    let mut action_ids = BTreeSet::new();
    for action in &manifest.actions {
        if !action_ids.insert(&action.id) {
            with(
                report.error("manifest.action.duplicate"),
                "action",
                &*action.id,
            );
        }
        if let Some(when) = &action.when
            && let Err(cause) = WhenExpr::parse(when)
        {
            let error = report.error("manifest.action.invalid-when");
            with(error, "action", &*action.id);
            *error = std::mem::replace(error, Error::new("x.x")).caused_by(cause);
        }
    }
}

/// The kinds of computers `{target}` in a path stands for.
const TARGETS: [&str; 6] = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
    "aarch64-pc-windows-msvc",
    "x86_64-pc-windows-msvc",
];

/// Whether an icon is a file of the package and not the name of one the platform has.
fn is_file(icon: &str) -> bool {
    icon.contains(['/', '.'])
}

/// Whether the package has `path`; one with `{target}` or `{exe}` for some kind of computer.
fn packaged(path: &str, exists: &dyn Fn(&str) -> bool) -> bool {
    if !path.contains("{target}") && !path.contains("{exe}") {
        return exists(path);
    }
    TARGETS.iter().any(|target| {
        let exe = if target.contains("-windows-") {
            ".exe"
        } else {
            ""
        };
        exists(&path.replace("{target}", target).replace("{exe}", exe))
    })
}

/// Checks that the files the manifest refers to exist in the package, a program for at least
/// one kind of computer.
pub fn validate_files(manifest: &Manifest, exists: &dyn Fn(&str) -> bool) -> Vec<Diagnostic> {
    let mut report = Report {
        diagnostics: Vec::new(),
        plugin: manifest.id().to_string(),
    };
    let mut referenced: Vec<&str> = Vec::new();
    if let Some(entry) = &manifest.plugin.entry {
        referenced.push(entry);
    }
    if let Some(schema) = manifest.settings.as_ref().and_then(|s| s.schema.as_deref()) {
        referenced.push(schema);
    }
    if let Some(pack) = &manifest.language_pack {
        referenced.extend(pack.targets.iter().map(|target| target.file.as_str()));
    }
    referenced.extend(
        manifest
            .actions
            .iter()
            .filter_map(|a| a.icon.as_deref())
            .filter(|icon| is_file(icon)),
    );
    for payloads in manifest.extensions.values() {
        for payload in payloads {
            for key in ["icon", "view", "grammar", "schema"] {
                if let Some(path) = payload.get(key).and_then(|v| v.as_str())
                    && (key != "icon" || is_file(path))
                {
                    referenced.push(path);
                }
            }
        }
    }
    for path in referenced {
        if path.starts_with('/') || path.contains("..") {
            with(report.error("manifest.file.outside-package"), "path", path);
        } else if !packaged(path, exists) {
            with(report.error("manifest.file.missing"), "path", path);
        }
    }
    report.diagnostics
}

#[cfg(test)]
#[path = "validate_test.rs"]
mod tests;
