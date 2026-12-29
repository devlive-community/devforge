//! Which toolchains a project gets: what it asks for, and what this machine has for it.
//!
//! What a project asks for comes, per kind, from:
//!
//! 1. `.devforge/toolchains.toml` in the project, shared by its team: one table per kind,
//!    `[jdk] version = "21"` and optionally `vendor = "temurin"` (required, not preferred);
//! 2. otherwise the first requirement a provider of the kind reads from the project's files
//!    (`requirements {project}` → `{requirements: [ProjectRequirement]}`, strongest first).
//!
//! Only providers of what the project has are asked: those whose `files` (names, or endings such
//! as `*.py`, in their contribution) it has one of, and those that name none. A project in one
//! language has nothing to do with the SDKs of the others.
//!
//! The one the user chose for the project, kept in its file (see [`crate::project_file`]), is used
//! whatever else it asks for. Otherwise the toolchain the project had stays while it still meets the requirement. Otherwise the
//! closest installed one is given to it: the kind's default when it qualifies, else the lowest
//! major version that does, newest build first, of the vendor the project prefers if one
//! qualifies. Before deciding none is installed, the providers of the kind are
//! asked once to detect what this machine has. When none meets it, a package to download is
//! looked for with the providers' `listRemote` (query `{version, vendors?}`).

use std::path::Path;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::{Arch, Toolchain, ToolchainKind, ToolchainRequirement, VersionReq};
use crate::registry::Entry;
use crate::registry::Registry;

/// The team's file in a project.
pub const PROJECT_FILE: &str = ".devforge/toolchains.toml";

/// Where a requirement was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub file: String,
    #[serde(default)]
    pub detail: String,
}

/// What a project asks for of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRequirement {
    #[serde(flatten)]
    pub requirement: ToolchainRequirement,
    /// A vendor to try first; others still do.
    #[serde(default)]
    pub preferred_vendor: Option<String>,
    /// The version to download when nothing installed meets it.
    #[serde(default)]
    pub recommended: Option<String>,
    #[serde(default)]
    pub source: Option<Source>,
}

impl ProjectRequirement {
    /// The version to look for among downloads: the recommended one, else the first number
    /// the requirement names.
    pub fn download_version(&self) -> Option<String> {
        if let Some(version) = &self.recommended {
            return Some(version.clone());
        }
        let text = self.requirement.version.to_string();
        let start = text.find(|c: char| c.is_ascii_digit())?;
        let digits: String = text[start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        Some(digits)
    }

    /// Whether it asks for a version or any later one (`>=17`).
    pub fn at_least(&self) -> bool {
        self.requirement.version.to_string().starts_with(">=")
    }
}

/// A package a provider offers that meets a requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    /// `{plugin, id}`.
    pub provider: Value,
    pub package: String,
    /// `<vendor name> <version>`.
    pub name: String,
    pub size: Option<u64>,
}

/// What a project got of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Outcome {
    /// It keeps the toolchain it had.
    Kept {
        requirement: ProjectRequirement,
        toolchain: Toolchain,
    },
    /// It was given this toolchain now.
    Bound {
        requirement: ProjectRequirement,
        toolchain: Toolchain,
    },
    /// Nothing installed meets it; `offer` is a download that would.
    Missing {
        requirement: ProjectRequirement,
        offer: Option<Offer>,
    },
}

impl Outcome {
    pub fn requirement(&self) -> &ProjectRequirement {
        match self {
            Self::Kept { requirement, .. }
            | Self::Bound { requirement, .. }
            | Self::Missing { requirement, .. } => requirement,
        }
    }
}

/// A provider as the project check sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub plugin: String,
    pub id: Option<String>,
    pub kind: ToolchainKind,
    /// The files of a project it is for; empty for any project.
    pub files: Vec<String>,
}

/// The check's way to the providers.
pub trait Providers {
    fn list(&self) -> Result<Vec<Provider>>;
    /// `requirements {project}` of one provider.
    fn requirements(&self, provider: &Provider, project: &Path) -> Result<Value>;
    /// Asks the providers of `kind` what this machine has and records it.
    fn detect(&self, kind: &ToolchainKind) -> Result<()>;
    /// The packages the providers of `kind` offer for `query`, each with its `provider`.
    fn list_remote(&self, kind: &ToolchainKind, query: &Value) -> Result<Vec<Value>>;
}

#[derive(Debug, Deserialize)]
struct TeamEntry {
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    vendor: Option<String>,
}

/// The requirements of `.devforge/toolchains.toml`, by kind; none without the file.
pub fn team_requirements(project: &Path) -> Result<Vec<ProjectRequirement>> {
    let Ok(text) = std::fs::read_to_string(project.join(PROJECT_FILE)) else {
        return Ok(Vec::new());
    };
    let invalid = |reason: String| {
        Error::new("toolchains.project-file-invalid")
            .with("file", PROJECT_FILE)
            .with("reason", reason)
    };
    let tables: std::collections::BTreeMap<String, TeamEntry> =
        toml::from_str(&text).map_err(|e| invalid(e.to_string()))?;
    tables
        .into_iter()
        .map(|(kind, entry)| {
            let version = match &entry.version {
                Some(version) => VersionReq::parse(version)?,
                None => VersionReq::any(),
            };
            let detail = match (&entry.version, &entry.vendor) {
                (Some(version), Some(vendor)) => format!("[{kind}] {version} {vendor}"),
                (Some(version), None) => format!("[{kind}] {version}"),
                (None, Some(vendor)) => format!("[{kind}] {vendor}"),
                (None, None) => format!("[{kind}]"),
            };
            Ok(ProjectRequirement {
                requirement: ToolchainRequirement {
                    kind: ToolchainKind::new(&kind)?,
                    version,
                    vendor: entry.vendor,
                    features: std::collections::BTreeSet::new(),
                },
                preferred_vendor: None,
                recommended: None,
                source: Some(Source {
                    file: PROJECT_FILE.to_string(),
                    detail,
                }),
            })
        })
        .collect()
}

/// The providers whose files `project` has, with how deep the nearest is, and those that name none.
fn concerned(providers: &dyn Providers, project: &Path) -> Result<Vec<(Provider, Option<usize>)>> {
    let all = providers.list()?;
    let files: Vec<Vec<String>> = all.iter().map(|provider| provider.files.clone()).collect();
    let depths = devforge_process_sdk::contents::matching(project, &files);
    Ok(all
        .into_iter()
        .zip(depths)
        .filter(|(provider, depth)| depth.is_some() || provider.files.is_empty())
        .collect())
}

/// The kinds `project` has to do with: those of its files, what is nearest to its folder first,
/// then those its own file names.
pub fn kinds(providers: &dyn Providers, project: &Path) -> Result<Vec<ToolchainKind>> {
    let mut near: Vec<(usize, ToolchainKind)> = concerned(providers, project)?
        .into_iter()
        .filter_map(|(provider, depth)| Some((depth?, provider.kind)))
        .collect();
    near.sort();
    let mut kinds: Vec<ToolchainKind> = near.into_iter().map(|(_, kind)| kind).collect();
    // A file that cannot be read is told about where it is used.
    kinds.extend(
        team_requirements(project)
            .unwrap_or_default()
            .into_iter()
            .map(|asked| asked.requirement.kind),
    );
    let mut seen = std::collections::BTreeSet::new();
    kinds.retain(|kind| seen.insert(kind.clone()));
    Ok(kinds)
}

/// What the file of `project` asks for of `kind`; none when it cannot be read.
fn filed(project: &str, kind: &ToolchainKind) -> Option<ProjectRequirement> {
    team_requirements(Path::new(project))
        .unwrap_or_default()
        .into_iter()
        .find(|asked| asked.requirement.kind == *kind)
}

/// The toolchain of `kind` the user chose for `project`, while it is there and the project's file
/// still says so.
pub fn chosen(
    registry: &Registry,
    project: &str,
    kind: &ToolchainKind,
) -> Result<Option<Toolchain>> {
    let Some((toolchain, written)) = registry.chosen(project, kind)? else {
        return Ok(None);
    };
    let holds = match filed(project, kind) {
        // Still as it was written then, though what is in its folder may have been upgraded.
        Some(asked) if written.as_deref() == Some(&asked.requirement.version.to_string()) => {
            asked.requirement.vendor.is_none() || asked.requirement.vendor == toolchain.vendor
        }
        Some(asked) => asked.requirement.accepts(&toolchain, Arch::host()),
        // One of before choices were kept in the project.
        None => written.is_none(),
    };
    Ok(holds.then_some(toolchain))
}

/// The toolchain of `kind` that `project` uses: the one the user chose for it, else what its file
/// asks for, else the one it was given.
pub fn bound(
    registry: &Registry,
    project: &str,
    kind: &ToolchainKind,
) -> Result<Option<Toolchain>> {
    if let Some(chosen) = chosen(registry, project, kind)? {
        return Ok(Some(chosen));
    }
    let given = registry.given(project, kind)?;
    match filed(project, kind) {
        Some(asked) => match given {
            Some(given) if asked.requirement.accepts(&given, Arch::host()) => Ok(Some(given)),
            _ => best(registry, &asked),
        },
        None => Ok(given),
    }
}

/// Makes `project` use `toolchain` of `kind`, and writes that to its file; none leaves it to what
/// the project asks for again.
pub fn choose(
    registry: &Registry,
    project: &Path,
    kind: &ToolchainKind,
    id: Option<&crate::model::ToolchainId>,
) -> Result<()> {
    let toolchain = match id {
        Some(id) => Some(
            registry
                .get(id)?
                .filter(|toolchain| toolchain.kind == *kind)
                .ok_or_else(|| Error::new("toolchain.unknown").with("id", id.as_str()))?,
        ),
        None => None,
    };
    let filed = crate::project_file::write(project, kind, toolchain.as_ref())?;
    registry.choose(&project.display().to_string(), kind, id, filed.as_deref())
}

/// What `project` asks for, one requirement per kind: the team's file first, then each
/// kind's first provider that reads one. A provider failing to read is skipped.
pub fn requirements(providers: &dyn Providers, project: &Path) -> Result<Vec<ProjectRequirement>> {
    let mut found = team_requirements(project)?;
    for (provider, _) in concerned(providers, project)? {
        if found.iter().any(|r| r.requirement.kind == provider.kind) {
            continue;
        }
        let Ok(answer) = providers.requirements(&provider, project) else {
            continue;
        };
        let first = answer
            .get("requirements")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter().find_map(|item| {
                    serde_json::from_value::<ProjectRequirement>(item.clone()).ok()
                })
            });
        if let Some(requirement) = first.filter(|r| r.requirement.kind == provider.kind) {
            found.push(requirement);
        }
    }
    Ok(found)
}

/// The installed toolchain closest to `requirement`: its kind's default when it qualifies,
/// else the lowest major version that does (a project asking for 17 or later builds with 17),
/// its newest build first; of the preferred vendor when one qualifies.
fn best(registry: &Registry, requirement: &ProjectRequirement) -> Result<Option<Toolchain>> {
    let host = Arch::host();
    let candidates: Vec<Entry> = registry
        .list(Some(&requirement.requirement.kind))?
        .into_iter()
        .filter(|entry| !entry.missing && requirement.requirement.accepts(&entry.toolchain, host))
        .collect();
    let preferred: Vec<&Entry> = match &requirement.preferred_vendor {
        Some(vendor) => candidates
            .iter()
            .filter(|entry| {
                entry
                    .toolchain
                    .vendor
                    .as_ref()
                    .is_some_and(|own| own.eq_ignore_ascii_case(vendor))
            })
            .collect(),
        None => Vec::new(),
    };
    let pool: Vec<&Entry> = if preferred.is_empty() {
        candidates.iter().collect()
    } else {
        preferred
    };
    if let Some(entry) = pool.iter().find(|entry| entry.default) {
        return Ok(Some(entry.toolchain.clone()));
    }
    Ok(pool
        .into_iter()
        .min_by(|a, b| {
            let (a, b) = (&a.toolchain, &b.toolchain);
            a.version
                .major()
                .cmp(&b.version.major())
                .then_with(|| b.version.cmp(&a.version))
                .then_with(|| (b.arch == host).cmp(&(a.arch == host)))
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|entry| entry.toolchain.clone()))
}

/// A download that meets `requirement`: the first package offered for its version, of the
/// required or preferred vendor when there is one.
pub fn offer(providers: &dyn Providers, requirement: &ProjectRequirement) -> Option<Offer> {
    let kind = &requirement.requirement.kind;
    let version = requirement.download_version()?;
    let vendor = requirement
        .requirement
        .vendor
        .clone()
        .or_else(|| requirement.preferred_vendor.clone());
    let mut queries = Vec::new();
    if let Some(vendor) = &vendor {
        queries.push(json!({ "version": version, "vendors": [vendor] }));
    }
    if requirement.requirement.vendor.is_none() {
        queries.push(json!({ "version": version }));
    }
    for query in queries {
        let Ok(packages) = providers.list_remote(kind, &query) else {
            continue;
        };
        let found = packages.iter().find_map(|package| {
            let field = |name: &str| package.get(name).and_then(Value::as_str);
            let vendor_name = field("vendorName")
                .or_else(|| field("vendor"))
                .unwrap_or_default();
            let version = field("version")?;
            Some(Offer {
                provider: package.get("provider")?.clone(),
                package: field("id")?.to_string(),
                name: format!("{vendor_name} {version}").trim().to_string(),
                size: package.get("size").and_then(Value::as_u64),
            })
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Gives `project` its toolchains: what it asks for, kind by kind. `detected` holds the kinds
/// already detected in this run of the plugin; a kind with nothing installed for it is detected
/// once and added there. What is missing gets a download [`offer`]ed.
pub fn check(
    registry: &Registry,
    providers: &dyn Providers,
    project: &Path,
    detected: &mut std::collections::BTreeSet<ToolchainKind>,
) -> Result<Vec<Outcome>> {
    let mut outcomes = assign(registry, providers, project, detected)?;
    add_offers(providers, &mut outcomes);
    Ok(outcomes)
}

/// Looks for a download of everything missing, which may ask servers.
pub fn add_offers(providers: &dyn Providers, outcomes: &mut [Outcome]) {
    for outcome in outcomes {
        if let Outcome::Missing { requirement, offer } = outcome {
            *offer = self::offer(providers, requirement);
        }
    }
}

/// The part of [`check`] that needs only this machine: what is missing has no offer yet.
pub fn assign(
    registry: &Registry,
    providers: &dyn Providers,
    project: &Path,
    detected: &mut std::collections::BTreeSet<ToolchainKind>,
) -> Result<Vec<Outcome>> {
    let key = project.display().to_string();
    let mut outcomes = Vec::new();
    let asked = requirements(providers, project)?;
    let kinds: Vec<ToolchainKind> = asked.iter().map(|r| r.requirement.kind.clone()).collect();
    // What it no longer asks for is not used any more.
    registry.keep_bound(&key, &kinds)?;
    for requirement in asked {
        let kind = requirement.requirement.kind.clone();
        // The user knows better than the project's files.
        if let Some(toolchain) = chosen(registry, &key, &kind)? {
            outcomes.push(Outcome::Kept {
                requirement,
                toolchain,
            });
            continue;
        }
        if let Some(toolchain) = registry.given(&key, &kind)?
            && requirement.requirement.accepts(&toolchain, Arch::host())
            && toolchain.home.exists()
        {
            outcomes.push(Outcome::Kept {
                requirement,
                toolchain,
            });
            continue;
        }
        let mut found = best(registry, &requirement)?;
        if found.is_none() && detected.insert(kind.clone()) {
            // Never detected in this run: what this machine has may not be recorded yet.
            if providers.detect(&kind).is_ok() {
                found = best(registry, &requirement)?;
            }
        }
        match found {
            Some(toolchain) => {
                registry.bind(&key, &toolchain.id)?;
                outcomes.push(Outcome::Bound {
                    requirement,
                    toolchain,
                });
            }
            None => outcomes.push(Outcome::Missing {
                requirement,
                offer: None,
            }),
        }
    }
    Ok(outcomes)
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
