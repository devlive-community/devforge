//! The search.

use std::collections::{BTreeMap, BTreeSet};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

/// Search steps before giving up; real plugin graphs need a few hundred at most.
const STEP_BUDGET: usize = 200_000;

/// One installable plugin version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: PluginId,
    pub version: Version,
    pub dependencies: BTreeMap<PluginId, VersionReq>,
    pub incompatible: BTreeMap<PluginId, VersionReq>,
    pub platform: Option<VersionReq>,
    pub api: BTreeMap<String, VersionReq>,
}

impl Candidate {
    /// Required dependencies of a pack are its non-optional members.
    pub fn from_manifest(manifest: &Manifest) -> Self {
        let mut dependencies = manifest.dependencies.clone();
        if let Some(pack) = &manifest.pack {
            for member in pack.members.iter().filter(|m| !m.optional) {
                dependencies.insert(member.id.clone(), member.version.clone());
            }
        }
        Self {
            id: manifest.id().clone(),
            version: manifest.plugin.version.clone(),
            dependencies,
            incompatible: manifest.incompatible.clone(),
            platform: manifest.compatibility.platform.clone(),
            api: manifest.compatibility.api.clone(),
        }
    }
}

/// Every known version of every plugin (installed, bundled and from repositories).
#[derive(Debug, Clone, Default)]
pub struct Universe {
    versions: BTreeMap<PluginId, Vec<Candidate>>,
}

impl Universe {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, candidate: Candidate) {
        let list = self.versions.entry(candidate.id.clone()).or_default();
        list.retain(|existing| existing.version != candidate.version);
        list.push(candidate);
        // Newest first.
        list.sort_by(|a, b| b.version.cmp(&a.version));
    }

    pub fn versions(&self, id: &PluginId) -> &[Candidate] {
        self.versions.get(id).map_or(&[], Vec::as_slice)
    }
}

/// What the running IDE provides.
#[derive(Debug, Clone)]
pub struct Environment {
    pub platform: Version,
    /// Provided API packages, e.g. `devforge:platform` → 1.3.0.
    pub api: BTreeMap<String, Version>,
}

/// Who asked for a version range.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum RequirementSource {
    /// The user (an installed plugin or the current request).
    User,
    /// Kept at its pinned version.
    Pin,
    Plugin {
        id: PluginId,
        version: Version,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub id: PluginId,
    pub range: VersionReq,
    pub source: RequirementSource,
}

#[derive(Debug, Clone, Default)]
pub struct Request {
    /// Plugins that must be present (explicit installs and the new request).
    pub roots: Vec<(PluginId, VersionReq)>,
    /// Currently installed versions; preferred when they still fit.
    pub installed: BTreeMap<PluginId, Version>,
    /// Plugins the user asked to upgrade: the newest fitting version wins over the installed one.
    pub upgrade: BTreeSet<PluginId>,
    /// Plugins that must keep their exact installed version.
    pub pinned: BTreeSet<PluginId>,
}

/// Why a version was not chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "reason")]
pub enum Rejection {
    OutsideRange {
        range: VersionReq,
        source: RequirementSource,
    },
    Platform {
        required: VersionReq,
        actual: Version,
    },
    ApiMissing {
        api: String,
        required: VersionReq,
    },
    ApiVersion {
        api: String,
        required: VersionReq,
        actual: Version,
    },
    IncompatibleWith {
        id: PluginId,
        version: Version,
    },
    DeclaredIncompatibleBy {
        id: PluginId,
        version: Version,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// Chosen version of every needed plugin.
    pub versions: BTreeMap<PluginId, Version>,
    /// Installation order: every plugin after its dependencies.
    pub order: Vec<PluginId>,
}

/// The deepest dead end, kept to explain failures.
#[derive(Debug, Clone, Default)]
struct Failure {
    depth: usize,
    id: Option<PluginId>,
    requirements: Vec<Requirement>,
    rejections: Vec<(Version, Rejection)>,
}

struct Search<'a> {
    universe: &'a Universe,
    environment: &'a Environment,
    request: &'a Request,
    steps: usize,
    failure: Failure,
}

#[derive(Clone)]
struct State {
    chosen: BTreeMap<PluginId, Candidate>,
    requirements: BTreeMap<PluginId, Vec<Requirement>>,
}

impl State {
    /// The next plugin to decide: required but not chosen, fewest candidates first is not
    /// needed at this size; take the first by id for determinism.
    fn next_open(&self) -> Option<PluginId> {
        self.requirements
            .keys()
            .find(|id| !self.chosen.contains_key(*id))
            .cloned()
    }

    fn require(&mut self, requirement: Requirement) {
        self.requirements
            .entry(requirement.id.clone())
            .or_default()
            .push(requirement);
    }
}

impl<'a> Search<'a> {
    /// Why `candidate` cannot be chosen in `state`, if anything.
    fn reject(&self, state: &State, candidate: &Candidate) -> Option<Rejection> {
        for requirement in state.requirements.get(&candidate.id).into_iter().flatten() {
            if !requirement.range.matches(&candidate.version) {
                return Some(Rejection::OutsideRange {
                    range: requirement.range.clone(),
                    source: requirement.source.clone(),
                });
            }
        }
        if let Some(required) = &candidate.platform
            && !required.matches(&self.environment.platform)
        {
            return Some(Rejection::Platform {
                required: required.clone(),
                actual: self.environment.platform.clone(),
            });
        }
        for (api, required) in &candidate.api {
            match self.environment.api.get(api) {
                None => {
                    return Some(Rejection::ApiMissing {
                        api: api.clone(),
                        required: required.clone(),
                    });
                }
                Some(actual) if !required.matches(actual) => {
                    return Some(Rejection::ApiVersion {
                        api: api.clone(),
                        required: required.clone(),
                        actual: actual.clone(),
                    });
                }
                Some(_) => {}
            }
        }
        for other in state.chosen.values() {
            if let Some(range) = candidate.incompatible.get(&other.id)
                && range.matches(&other.version)
            {
                return Some(Rejection::IncompatibleWith {
                    id: other.id.clone(),
                    version: other.version.clone(),
                });
            }
            if let Some(range) = other.incompatible.get(&candidate.id)
                && range.matches(&candidate.version)
            {
                return Some(Rejection::DeclaredIncompatibleBy {
                    id: other.id.clone(),
                    version: other.version.clone(),
                });
            }
        }
        // A dependency already chosen at a version outside the candidate's range.
        for (dependency, range) in &candidate.dependencies {
            if let Some(chosen) = state.chosen.get(dependency)
                && !range.matches(&chosen.version)
            {
                return Some(Rejection::OutsideRange {
                    range: range.clone(),
                    source: RequirementSource::Plugin {
                        id: candidate.id.clone(),
                        version: candidate.version.clone(),
                    },
                });
            }
        }
        None
    }

    /// Candidates in preference order: the installed version first unless upgrading.
    fn ordered(&self, id: &PluginId) -> Vec<&'a Candidate> {
        let mut list: Vec<&'a Candidate> = self.universe.versions(id).iter().collect();
        if let Some(installed) = self.request.installed.get(id)
            && !self.request.upgrade.contains(id)
            && let Some(position) = list.iter().position(|c| &c.version == installed)
        {
            let preferred = list.remove(position);
            list.insert(0, preferred);
        }
        list
    }

    fn search(&mut self, state: State, depth: usize) -> Result<Option<State>> {
        self.steps += 1;
        if self.steps > STEP_BUDGET {
            return Err(Error::new("resolver.too-complex"));
        }
        let Some(id) = state.next_open() else {
            return Ok(Some(state));
        };
        let mut rejections = Vec::new();
        for candidate in self.ordered(&id) {
            if let Some(rejection) = self.reject(&state, candidate) {
                rejections.push((candidate.version.clone(), rejection));
                continue;
            }
            let mut next = state.clone();
            next.chosen.insert(id.clone(), candidate.clone());
            for (dependency, range) in &candidate.dependencies {
                next.require(Requirement {
                    id: dependency.clone(),
                    range: range.clone(),
                    source: RequirementSource::Plugin {
                        id: candidate.id.clone(),
                        version: candidate.version.clone(),
                    },
                });
            }
            if let Some(solution) = self.search(next, depth + 1)? {
                return Ok(Some(solution));
            }
        }
        if depth >= self.failure.depth || self.failure.id.is_none() {
            self.failure = Failure {
                depth,
                id: Some(id.clone()),
                requirements: state.requirements.get(&id).cloned().unwrap_or_default(),
                rejections,
            };
        }
        Ok(None)
    }
}

/// Resolves `request` against `universe`. On failure the error is `resolver.no-solution` with
/// the plugin that could not be satisfied, the requirements on it and why each version was
/// rejected, or `resolver.cycle` when the chosen plugins depend on each other in a loop.
pub fn resolve(
    universe: &Universe,
    environment: &Environment,
    request: &Request,
) -> Result<Resolution> {
    let mut state = State {
        chosen: BTreeMap::new(),
        requirements: BTreeMap::new(),
    };
    for (id, range) in &request.roots {
        state.require(Requirement {
            id: id.clone(),
            range: range.clone(),
            source: RequirementSource::User,
        });
    }
    for id in &request.pinned {
        if let Some(version) = request.installed.get(id) {
            state.require(Requirement {
                id: id.clone(),
                range: exactly(version),
                source: RequirementSource::Pin,
            });
        }
    }
    let mut search = Search {
        universe,
        environment,
        request,
        steps: 0,
        failure: Failure::default(),
    };
    let Some(solution) = search.search(state, 0)? else {
        let failure = search.failure;
        let id = failure.id.map(|id| id.to_string()).unwrap_or_default();
        let requirements: Vec<String> = failure
            .requirements
            .iter()
            .map(|requirement| {
                format!(
                    "{} {} ({})",
                    requirement.id,
                    requirement.range,
                    describe(&requirement.source)
                )
            })
            .collect();
        let rejected: Vec<String> = failure
            .rejections
            .iter()
            .map(|(version, rejection)| format!("{version}: {}", rejection_code(rejection)))
            .collect();
        return Err(Error::new("resolver.no-solution")
            .with("plugin", id)
            .with("requirements", requirements)
            .with("rejected", rejected));
    };
    let versions: BTreeMap<PluginId, Version> = solution
        .chosen
        .iter()
        .map(|(id, candidate)| (id.clone(), candidate.version.clone()))
        .collect();
    let order = topological(&solution.chosen)?;
    Ok(Resolution { versions, order })
}

fn exactly(version: &Version) -> VersionReq {
    VersionReq {
        comparators: vec![semver::Comparator {
            op: semver::Op::Exact,
            major: version.major,
            minor: Some(version.minor),
            patch: Some(version.patch),
            pre: version.pre.clone(),
        }],
    }
}

fn describe(source: &RequirementSource) -> String {
    match source {
        RequirementSource::User => "user".into(),
        RequirementSource::Pin => "pin".into(),
        RequirementSource::Plugin { id, version } => format!("{id} {version}"),
    }
}

fn rejection_code(rejection: &Rejection) -> &'static str {
    match rejection {
        Rejection::OutsideRange { .. } => "outside-range",
        Rejection::Platform { .. } => "platform",
        Rejection::ApiMissing { .. } => "api-missing",
        Rejection::ApiVersion { .. } => "api-version",
        Rejection::IncompatibleWith { .. } => "incompatible-with",
        Rejection::DeclaredIncompatibleBy { .. } => "declared-incompatible-by",
    }
}

/// Dependencies before dependents; ties broken by id for stable plans.
fn topological(chosen: &BTreeMap<PluginId, Candidate>) -> Result<Vec<PluginId>> {
    let mut remaining: BTreeMap<&PluginId, BTreeSet<&PluginId>> = chosen
        .iter()
        .map(|(id, candidate)| {
            let deps = candidate
                .dependencies
                .keys()
                .filter(|dep| chosen.contains_key(*dep))
                .collect();
            (id, deps)
        })
        .collect();
    let mut order = Vec::with_capacity(chosen.len());
    while !remaining.is_empty() {
        let ready: Vec<&PluginId> = remaining
            .iter()
            .filter(|(_, deps)| deps.is_empty())
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            let cycle: Vec<String> = remaining.keys().map(|id| id.to_string()).collect();
            return Err(Error::new("resolver.cycle").with("plugins", cycle));
        }
        for id in ready {
            remaining.remove(id);
            for deps in remaining.values_mut() {
                deps.remove(id);
            }
            order.push(id.clone());
        }
    }
    Ok(order)
}

#[cfg(test)]
#[path = "resolve_test.rs"]
mod tests;
