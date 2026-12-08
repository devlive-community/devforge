//! Packs (`kind = "pack"`): reviewing one with everything it brings, and installing it in one
//! go; and the catalog it is installed from.
//!
//! The catalog is a set of folders of package files (`.dfp`): one shipped with the
//! application and one in the user's data folder. A pack's members that are not installed come
//! from there (a marketplace will be another source). Reviewing a pack stages it and every
//! member to install, nested packs expanded; installing moves them all into place and installs
//! them as one transaction, so either everything is installed or nothing changes.
//!
//! Packages that are not installed have no texts in the IDE yet, so their names and
//! descriptions are read from their own `locales/` in the active language here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, PluginId, Result};
use devforge_i18n::{Messages, SOURCE_LOCALE, parse_messages};
use devforge_plugin_manager::{
    ChangeOutcome, InstallReason, Origin, PackageBuilder, PackageLimits, StagedPlugin,
};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{ChangeReport, LOCALES_DIR, Plugins, move_dir, permission_lines};
use crate::sessions::{from_value, to_value};

/// What installing a pack brings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackReview {
    /// Every member, nested packs expanded, in the order they are listed.
    pub members: Vec<MemberInfo>,
    /// Bytes the members to install take, unpacked.
    pub size: u64,
    /// Every permission the pack and the members to install ask for.
    pub permissions: Vec<String>,
    /// Members that are required but cannot be installed; the pack cannot be installed.
    pub missing: Vec<PluginId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemberState {
    /// Already installed in a fitting version; the pack is added to its install reasons.
    Installed,
    /// Comes from the catalog.
    Available,
    /// Installed in a version the pack does not accept.
    Incompatible,
    /// Neither installed nor in the catalog.
    Missing,
}

impl MemberState {
    /// Whether the member can be part of the install.
    pub fn can_install(self) -> bool {
        matches!(self, Self::Installed | Self::Available)
    }
}

/// The members staged with a pack, and its optional members that cannot come.
#[derive(Debug, Default)]
pub(super) struct StagedMembers {
    pub members: Vec<StagedPlugin>,
    pub absent: BTreeSet<PluginId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberInfo {
    pub id: PluginId,
    /// Translation key of its name in its own messages (installed members).
    pub name: String,
    /// Its name in the active language; `None` only for members found nowhere.
    pub label: Option<String>,
    /// The version installed or to install.
    pub version: Option<String>,
    /// The versions the pack accepts.
    pub requires: String,
    pub optional: bool,
    pub state: MemberState,
    /// Bytes it takes once installed (members to install).
    pub size: u64,
    pub permissions: Vec<String>,
}

/// A pack in the catalog that is not installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPack {
    /// The package file, for `plugins/inspect`.
    pub file: String,
    pub id: PluginId,
    pub version: String,
    pub label: String,
    /// Its `<name>.description` message, if it has one.
    pub description: Option<String>,
    pub members: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathParams {
    path: String,
}

/// A message of `messages` in `locale`, else in the source language, else the key.
pub(super) fn text(messages: &BTreeMap<String, Messages>, locale: &str, key: &str) -> String {
    [locale, SOURCE_LOCALE]
        .iter()
        .find_map(|locale| messages.get(*locale)?.get(key).cloned())
        .unwrap_or_else(|| key.to_string())
}

/// A plugin's description is the message next to its name: `pack.java.description` for
/// `pack.java.name`.
fn description_key(name: &str) -> Option<String> {
    name.strip_suffix(".name")
        .map(|base| format!("{base}.description"))
}

/// The messages of an unpacked plugin, by locale.
pub(super) fn folder_messages(location: &Path) -> BTreeMap<String, Messages> {
    let Ok(listing) = fs::read_dir(location.join(LOCALES_DIR)) else {
        return BTreeMap::new();
    };
    listing
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let locale = path
                .file_name()?
                .to_str()?
                .strip_suffix(".json")?
                .to_string();
            let messages = parse_messages(&fs::read_to_string(&path).ok()?).ok()?;
            Some((locale, messages))
        })
        .collect()
}

/// The messages of a packaged plugin in `locale` and the source language.
fn package_messages(package: &PackageBuilder, locale: &str) -> BTreeMap<String, Messages> {
    [locale, SOURCE_LOCALE]
        .iter()
        .filter_map(|locale| {
            let bytes = package.get(&format!("{LOCALES_DIR}/{locale}.json"))?;
            let messages = parse_messages(std::str::from_utf8(bytes).ok()?).ok()?;
            Some(((*locale).to_string(), messages))
        })
        .collect()
}

fn folder_size(path: &Path) -> u64 {
    let Ok(listing) = fs::read_dir(path) else {
        return 0;
    };
    listing
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_size(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
            Err(_) => 0,
        })
        .sum()
}

fn read_package(path: &Path) -> Option<PackageBuilder> {
    let file = fs::File::open(path).ok()?;
    PackageBuilder::read(file, &PackageLimits::default()).ok()
}

impl Plugins {
    /// Sets the catalog's folders; the first holding a plugin wins.
    pub fn set_catalog(&self, folders: Vec<PathBuf>) {
        let _ = self.catalog.set(folders);
    }

    fn catalog_folders(&self) -> &[PathBuf] {
        self.catalog.get().map_or(&[], Vec::as_slice)
    }

    /// Every package in the catalog with its manifest, highest version first per plugin.
    fn catalog_packages(&self) -> Vec<(Manifest, PathBuf)> {
        let mut found: Vec<(Manifest, PathBuf)> = Vec::new();
        for folder in self.catalog_folders() {
            let Ok(listing) = fs::read_dir(folder) else {
                continue;
            };
            let mut files: Vec<PathBuf> = listing
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "dfp"))
                .collect();
            files.sort();
            for file in files {
                match read_package(&file).map(|package| package.manifest()) {
                    Some(Ok(manifest)) => found.push((manifest, file)),
                    _ => {
                        tracing::warn!(file = %file.display(), "an unreadable package in the catalog")
                    }
                }
            }
        }
        found.sort_by(|(a, _), (b, _)| {
            a.id()
                .cmp(b.id())
                .then_with(|| b.plugin.version.cmp(&a.plugin.version))
        });
        found
    }

    /// Whether `path` is a package of the catalog.
    pub(super) fn in_catalog(&self, path: &Path) -> bool {
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        self.catalog_folders().iter().any(|folder| {
            folder
                .canonicalize()
                .is_ok_and(|folder| path.parent() == Some(folder.as_path()))
        })
    }

    /// The packs of the catalog that are not installed, each in its highest version.
    pub fn catalog_packs(&self) -> Vec<CatalogPack> {
        let locale = self.targets.translations.state().locale;
        let mut seen = BTreeSet::new();
        self.catalog_packages()
            .into_iter()
            .filter(|(manifest, _)| {
                manifest.is_pack() && self.registry.get(manifest.id()).is_none()
            })
            .filter(|(manifest, _)| seen.insert(manifest.id().clone()))
            .map(|(manifest, file)| {
                let messages = read_package(&file)
                    .map(|package| package_messages(&package, &locale))
                    .unwrap_or_default();
                CatalogPack {
                    file: file.display().to_string(),
                    id: manifest.id().clone(),
                    version: manifest.plugin.version.to_string(),
                    label: text(&messages, &locale, &manifest.plugin.name),
                    description: description_key(&manifest.plugin.name)
                        .filter(|key| messages.values().any(|m| m.contains_key(key)))
                        .map(|key| text(&messages, &locale, &key)),
                    members: manifest.pack.as_ref().map_or(0, |pack| pack.members.len()),
                }
            })
            .collect()
    }

    /// What installing the staged pack brings; members to install are staged too.
    pub(super) fn review_pack(
        &self,
        pack: &StagedPlugin,
    ) -> Result<(PackReview, Vec<StagedPlugin>)> {
        let locale = self.targets.translations.state().locale;
        let catalog = self.catalog_packages();
        let mut staged: Vec<StagedPlugin> = Vec::new();
        let mut review = PackReview {
            members: Vec::new(),
            size: 0,
            permissions: Vec::new(),
            missing: Vec::new(),
        };
        let mut permissions: BTreeSet<String> = permission_lines(&pack.manifest.permissions)
            .into_iter()
            .collect();
        let mut queue: VecDeque<(devforge_plugin_manifest::PackMember, bool)> = pack
            .manifest
            .pack
            .iter()
            .flat_map(|decl| decl.members.iter().cloned())
            .map(|member| (member, false))
            .collect();
        let mut seen: BTreeSet<PluginId> = BTreeSet::from([pack.manifest.id().clone()]);
        let fail = |staged: &[StagedPlugin], error: Error| {
            for member in staged {
                let _ = self.discard_staged(member);
            }
            error
        };
        while let Some((member, parent_optional)) = queue.pop_front() {
            if !seen.insert(member.id.clone()) {
                continue;
            }
            let optional = member.optional || parent_optional;
            let mut info = MemberInfo {
                id: member.id.clone(),
                name: String::new(),
                label: None,
                version: None,
                requires: member.version.to_string(),
                optional,
                state: MemberState::Missing,
                size: 0,
                permissions: Vec::new(),
            };
            if let Some(installed) = self.registry.get(&member.id) {
                info.name.clone_from(&installed.manifest.plugin.name);
                info.label = Some(self.label(
                    &member.id,
                    &installed.location,
                    &installed.manifest.plugin.name,
                ));
                info.version = Some(installed.manifest.plugin.version.to_string());
                info.state = if member.version.matches(&installed.manifest.plugin.version) {
                    MemberState::Installed
                } else {
                    MemberState::Incompatible
                };
            } else if let Some((_, file)) = catalog.iter().find(|(manifest, _)| {
                manifest.id() == &member.id && member.version.matches(&manifest.plugin.version)
            }) {
                let (member_staged, _) = self
                    .stage_checked(file)
                    .map_err(|error| fail(&staged, error))?;
                let manifest = &member_staged.manifest;
                let messages = folder_messages(&member_staged.dir);
                info.name.clone_from(&manifest.plugin.name);
                info.label = Some(text(&messages, &locale, &manifest.plugin.name));
                info.version = Some(manifest.plugin.version.to_string());
                info.state = MemberState::Available;
                info.size = folder_size(&member_staged.dir);
                info.permissions = permission_lines(&manifest.permissions);
                if let Some(nested) = &manifest.pack {
                    queue.extend(nested.members.iter().cloned().map(|m| (m, optional)));
                }
                staged.push(member_staged);
            }
            match info.state {
                MemberState::Available => {
                    review.size += info.size;
                    permissions.extend(info.permissions.iter().cloned());
                }
                MemberState::Missing | MemberState::Incompatible if !optional => {
                    review.missing.push(member.id.clone());
                }
                _ => {}
            }
            review.members.push(info);
        }
        review.permissions = permissions.into_iter().collect();
        Ok((review, staged))
    }

    /// Installs a staged pack and its staged members, leaving out the optional ones in `skip`.
    pub(super) fn install_pack(
        &self,
        pack: StagedPlugin,
        members: Vec<StagedPlugin>,
        skip: &BTreeSet<PluginId>,
    ) -> Result<ChangeReport> {
        let dirs = self.user_dirs()?.clone();
        let id = pack.manifest.id().clone();
        let mut moved: Vec<PathBuf> = Vec::new();
        let mut available: Vec<(Manifest, PathBuf)> = Vec::new();
        let undo = |moved: &[PathBuf], error: Error| -> Error {
            for dir in moved {
                let _ = fs::remove_dir_all(dir);
            }
            error
        };
        let result = (|| {
            for member in &members {
                let member_id = member.manifest.id();
                if skip.contains(member_id) {
                    continue;
                }
                let live = dirs.live(member_id);
                if live.exists() {
                    return Err(Error::new("plugin.pack.member-conflict")
                        .with("pack", id.as_str())
                        .with("member", member_id.as_str()));
                }
                move_dir(&member.dir, &live)?;
                moved.push(live.clone());
                available.push((member.manifest.clone(), live));
            }
            let live = dirs.live(&id);
            if live.exists() {
                return Err(Error::new("plugin.already-registered").with("plugin", id.as_str()));
            }
            move_dir(&pack.dir, &live)?;
            moved.push(live.clone());
            match self.manager()?.install_pack(
                pack.manifest.clone(),
                live,
                available,
                skip,
                Origin::User,
                InstallReason::Explicit,
            )? {
                ChangeOutcome::RestartRequired { reasons } => {
                    let error =
                        Error::new("plugin.change.needs-restart").with("plugin", id.as_str());
                    Err(reasons.into_iter().fold(error, Error::caused_by))
                }
                outcome => Ok(outcome),
            }
        })();
        // Whatever was not moved into place stays staged; throw it away.
        for member in &members {
            if member.dir.exists() {
                let _ = self.discard_staged(member);
            }
        }
        match result {
            Ok(outcome) => {
                self.reconcile();
                Ok(ChangeReport::of(outcome))
            }
            Err(error) => {
                if pack.dir.exists() {
                    let _ = self.discard_staged(&pack);
                }
                Err(undo(&moved, error))
            }
        }
    }

    /// Adds `plugins/catalog` and `plugins/inspect` (catalog packages only).
    pub(super) fn serve_catalog(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("plugins/catalog", move |_params, _context| {
            Ok(json!({ "packs": to_value(&this.catalog_packs())? }))
        })?;
        let this = Arc::clone(self);
        router.request("plugins/inspect", move |params, _context| {
            let params: PathParams = from_value(params)?;
            let path = Path::new(&params.path);
            if !this.in_catalog(path) {
                return Err(Error::new("plugin.catalog.unknown").with("path", params.path));
            }
            to_value(&this.inspect(path)?)
        })?;
        Ok(())
    }
}
