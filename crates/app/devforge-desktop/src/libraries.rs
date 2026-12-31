//! The libraries a project uses, for the tree of its files: those of its model (Maven's and
//! Gradle's, see [`crate::workspace`]) and those plugins find for their languages by
//! contributing to [`PROJECT_LIBRARIES_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.projectLibraries"]]
//! id = "toy"
//! impl = "libraries"
//! patterns = ["toy.lock"]
//! ```
//!
//! For a project with a file matching `patterns` the code answers `libraries` (`{project}`) →
//! `{libraries: [{name, classes, sources, sdk}]}`: an `sdk` comes before the others, and `classes` and `sources` being folders and
//! archives, as paths (`/x`, `jar:///a.jar!/`). What is shown of a library is its classes, or
//! its sources where the classes cannot be listed (a JDK's runtime image).
//!
//! `libraries/find` (`{path}`) says where in the tree an opened file is. A file opened
//! otherwise than from its place (decompiled, or named by a language server) is led back to
//! it; one whose name tells too little is asked of the plugin with its scheme in `schemes`:
//! `locate` (`{path, uri}`) → `{archive, entry}`, the archive's file name and the class in it.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};
use devforge_lsp_bridge::uri::{decoded, opaque_uri};
use devforge_protocol::Router;
use devforge_vfs::{FileKind, Scheme, VfsPath};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::file_systems::FileSystems;
use crate::projects::Shell;
use crate::sessions::{from_value, lock};
use crate::structure::Caller;
use crate::workspace::{Workspaces, has_match};

/// The platform's extension point for libraries languages find.
pub const PROJECT_LIBRARIES_POINT: &str = "org.devlive.devforge.platform.projectLibraries";
/// The event running plugins get (`{project}`, null for all) when libraries are others.
pub const CHANGED_EVENT: &str = "platform.libraries.changed";
/// The item of the tree that holds the libraries.
const TOP: &str = "libraries";
/// Before the name of a library in its item's id.
const LIBRARY: &str = "libraries#";
/// Before the path of a file of a library in its item's id: the tree may show it elsewhere too.
const FILE: &str = "libraries:";
/// How long what plugins found is kept.
const KEPT: Duration = Duration::from_secs(60);
/// The context menu of what is in libraries.
pub const MENU: &str = "ProjectView.Library";

/// What a plugin's manifest contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrariesDef {
    pub plugin: PluginId,
    pub id: String,
    pub implementation: String,
    pub patterns: Vec<String>,
    pub schemes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LibrariesPayload {
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    patterns: Vec<String>,
    #[serde(default)]
    schemes: Vec<String>,
}

/// A `projectLibraries` extension of `plugin`.
pub fn libraries_def(plugin: &PluginId, payload: &Value) -> Result<LibrariesDef> {
    let parsed: LibrariesPayload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", PROJECT_LIBRARIES_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(LibrariesDef {
        plugin: plugin.clone(),
        id: parsed.id,
        implementation: parsed.implementation,
        patterns: parsed.patterns,
        schemes: parsed.schemes,
    })
}

/// A library as the tree shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    /// Its name among all.
    key: String,
    name: String,
    /// Who it is from, beside its name.
    from: Option<String>,
    /// An SDK is before the others.
    sdk: bool,
    classes: Vec<VfsPath>,
    sources: Vec<VfsPath>,
}

#[derive(Debug, Deserialize)]
struct Told {
    name: String,
    #[serde(default)]
    sdk: bool,
    #[serde(default)]
    classes: Vec<String>,
    #[serde(default)]
    sources: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Answer {
    #[serde(default)]
    libraries: Vec<Told>,
}

struct Found {
    at: Instant,
    /// Whether a plugin's patterns match.
    any: bool,
    libraries: Option<Arc<Vec<Shown>>>,
}

pub struct Libraries {
    defs: RwLock<Vec<LibrariesDef>>,
    caller: OnceLock<Box<Caller>>,
    workspaces: Arc<Workspaces>,
    file_systems: Arc<FileSystems>,
    found: Mutex<HashMap<PathBuf, Found>>,
    changed: OnceLock<Box<Changed>>,
}

/// Hears of the project whose libraries are others; none for all.
type Changed = dyn Fn(Option<&Path>) + Send + Sync;

impl std::fmt::Debug for Libraries {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Libraries")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

/// An archive itself, `file:///a.jar` or `jar:///a.jar`, as the folder it holds; other paths as
/// they are.
fn root_of(path: &VfsPath) -> VfsPath {
    let archive = match path.scheme().as_str() {
        Scheme::JAR => !path.path().contains("!/"),
        Scheme::FILE => path.to_local().is_some_and(|local| local.is_file()),
        _ => false,
    };
    let inside = archive.then(|| VfsPath::parse(&format!("jar://{}!/", path.path())).ok());
    inside.flatten().unwrap_or_else(|| path.clone())
}

/// A path as text, a file's as the system writes it.
fn text_of(path: &VfsPath) -> String {
    path.to_local()
        .map_or_else(|| path.to_string(), |local| local.display().to_string())
}

fn parsed(text: &str) -> Option<VfsPath> {
    let path = VfsPath::parse(text)
        .or_else(|_| VfsPath::from_local(Path::new(text)))
        .ok()?;
    Some(root_of(&path))
}

/// The archive `path` is in, and the path in it; none for the files of the system.
fn archive_of(path: &VfsPath) -> Option<(&str, &str)> {
    path.archive_split()
}

/// The name of a class's file without its ending and the classes in it: `A` of `A$B.class`.
fn stem(name: &str) -> &str {
    let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    match name.split_once('$') {
        Some((outer, _)) if !outer.is_empty() => outer,
        _ => name,
    }
}

/// Whether a folder of that name can be a package.
fn is_package(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn icon(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("class") => "file-code",
        _ => "file",
    }
}

impl Libraries {
    pub fn new(workspaces: Arc<Workspaces>, file_systems: Arc<FileSystems>) -> Self {
        Self {
            defs: RwLock::default(),
            caller: OnceLock::new(),
            workspaces,
            file_systems,
            found: Mutex::default(),
            changed: OnceLock::new(),
        }
    }

    /// How plugins' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: LibrariesDef) {
        self.defs
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(def);
        lock(&self.found).clear();
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|def| &def.plugin != plugin);
        lock(&self.found).clear();
    }

    /// Calls `listener` when libraries changed; set once.
    pub fn on_changed(&self, listener: impl Fn(Option<&Path>) + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(listener));
    }

    /// What was found for the project at `root` (every one for none) holds no longer.
    pub fn changed(&self, root: Option<&Path>) {
        match root {
            Some(root) => drop(lock(&self.found).remove(root)),
            None => lock(&self.found).clear(),
        }
        if let Some(listener) = self.changed.get() {
            listener(root);
        }
    }

    fn defs(&self) -> Vec<LibrariesDef> {
        self.defs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn call(&self, def: &LibrariesDef, method: &str, args: &Value) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("plugin.not-running"))?;
        caller(&def.plugin, &def.implementation, method, args)
    }

    /// Whether the project at `root` has libraries to show, without asking for them.
    fn any(&self, root: &Path) -> bool {
        let model = self.workspaces.get(root);
        if model.is_some_and(|model| !model.project.libraries.is_empty()) {
            return true;
        }
        if let Some(found) = lock(&self.found).get(root)
            && found.at.elapsed() < KEPT
        {
            return found.any;
        }
        let any = self
            .defs()
            .iter()
            .any(|def| !def.patterns.is_empty() && has_match(root, &def.patterns));
        lock(&self.found).insert(
            root.to_path_buf(),
            Found {
                at: Instant::now(),
                any,
                libraries: None,
            },
        );
        any
    }

    /// What plugins find for the project at `root`; one that fails brings none.
    fn told(&self, root: &Path) -> Arc<Vec<Shown>> {
        if let Some(found) = lock(&self.found).get(root)
            && found.at.elapsed() < KEPT
            && let Some(libraries) = &found.libraries
        {
            return Arc::clone(libraries);
        }
        let mut shown = Vec::new();
        for def in self.defs() {
            if def.patterns.is_empty() || !has_match(root, &def.patterns) {
                continue;
            }
            let answer = self
                .call(&def, "libraries", &json!({ "project": root }))
                .and_then(from_value::<Answer>);
            match answer {
                Ok(answer) => shown.extend(answer.libraries.into_iter().map(|told| Shown {
                    key: format!("{}/{}/{}", def.plugin.as_str(), def.id, told.name),
                    classes: told.classes.iter().filter_map(|p| parsed(p)).collect(),
                    sources: told.sources.iter().filter_map(|p| parsed(p)).collect(),
                    name: told.name,
                    from: None,
                    sdk: told.sdk,
                })),
                Err(error) => {
                    tracing::warn!(plugin = %def.plugin, %error, "libraries were not found");
                }
            }
        }
        let shown = Arc::new(shown);
        lock(&self.found).insert(
            root.to_path_buf(),
            Found {
                at: Instant::now(),
                any: true,
                libraries: Some(Arc::clone(&shown)),
            },
        );
        shown
    }

    /// The libraries of the project at `root` by name.
    fn all(&self, root: &Path) -> Vec<Shown> {
        let mut all: BTreeMap<String, Shown> = BTreeMap::new();
        if let Some(model) = self.workspaces.get(root) {
            for library in model.project.libraries.values() {
                let full = library.coordinates.as_deref().unwrap_or(&library.name);
                // `group:artifact:version`: groups are long, and the same for many.
                let (from, name) = match full.split_once(':') {
                    Some((from, name)) if name.contains(':') => (Some(from.to_string()), name),
                    _ => (None, full),
                };
                let shown = Shown {
                    key: library.name.clone(),
                    name: name.to_string(),
                    from,
                    sdk: false,
                    classes: library.classes.iter().map(root_of).collect(),
                    sources: library.sources.iter().map(root_of).collect(),
                };
                all.insert(shown.key.clone(), shown);
            }
        }
        for shown in self.told(root).iter() {
            all.insert(shown.key.clone(), shown.clone());
        }
        let mut all: Vec<Shown> = all.into_values().collect();
        all.sort_by_cached_key(|shown| (!shown.sdk, shown.name.to_lowercase(), shown.key.clone()));
        all
    }

    fn is_folder(&self, path: &VfsPath) -> bool {
        let about = self.file_systems.vfs().metadata(path);
        about.is_ok_and(|about| about.kind == FileKind::Directory)
    }

    /// The folders and archives of `library` the tree shows.
    fn roots(&self, library: &Shown) -> Vec<VfsPath> {
        let there = |paths: &[VfsPath]| -> Vec<VfsPath> {
            let folders = paths.iter().filter(|path| self.is_folder(path));
            folders.cloned().collect()
        };
        let classes = there(&library.classes);
        if classes.is_empty() {
            there(&library.sources)
        } else {
            classes
        }
    }

    /// The items of the tree under `parent` for the project at `root`: the libraries' own item
    /// for none. Packages that only hold another share a row with it if `compact`.
    pub fn items(&self, root: &Path, parent: Option<&str>, compact: bool) -> Result<Vec<Value>> {
        let unknown = || Error::new("view.item.unknown").with("item", parent.unwrap_or_default());
        let Some(parent) = parent else {
            if !self.any(root) {
                return Ok(Vec::new());
            }
            return Ok(vec![json!({
                "id": TOP, "name": TOP, "kind": "libraries", "icon": "library",
                "hasChildren": true, "fixed": true,
            })]);
        };
        if parent == TOP {
            return Ok(self
                .all(root)
                .iter()
                .map(|library| self.library_item(library))
                .collect());
        }
        if let Some(key) = parent.strip_prefix(LIBRARY) {
            let all = self.all(root);
            let library = all.iter().find(|one| one.key == key).ok_or_else(unknown)?;
            let roots = self.roots(library);
            return match roots.as_slice() {
                [only] => self.inside(only, compact),
                several => Ok(several.iter().map(root_item).collect()),
            };
        }
        let folder = parent.strip_prefix(FILE).and_then(parsed);
        let folder = folder.ok_or_else(unknown)?;
        // Only what a library holds, however the id is spelled.
        let held = self.all(root).iter().any(|library| {
            let mut roots = library.classes.iter().chain(&library.sources);
            roots.any(|root| folder.starts_with(root))
        });
        if !held {
            return Err(unknown());
        }
        self.inside(&folder, compact)
    }

    fn library_item(&self, library: &Shown) -> Value {
        let roots = self.roots(library);
        json!({
            "id": format!("{LIBRARY}{}", library.key),
            "name": library.name,
            "from": library.from,
            "kind": "library",
            "icon": "package",
            "hasChildren": !roots.is_empty(),
            "fixed": true,
        })
    }

    fn inside(&self, folder: &VfsPath, compact: bool) -> Result<Vec<Value>> {
        let packages = compact && archive_of(folder).is_some();
        let listed = self.listed(folder)?;
        let items = listed.into_iter().map(|(mut path, mut name, dir)| {
            // A module of a JDK, `java.base`, is no package.
            let package = packages && dir && is_package(&name);
            let within = |path: &VfsPath| package.then(|| self.listed(path).ok()).flatten();
            while let Some(inside) = within(&path) {
                let [(only, inner, true)] = inside.as_slice() else {
                    break;
                };
                if !is_package(inner) {
                    break;
                }
                name = format!("{name}.{inner}");
                path = only.clone();
            }
            json!({
                "id": format!("{FILE}{path}"),
                "name": name,
                "path": text_of(&path),
                "kind": if dir { "dir" } else { "file" },
                "icon": if dir { "folder" } else { icon(&name) },
                "hasChildren": dir,
                "fixed": true,
                "contextMenu": MENU,
            })
        });
        Ok(items.collect())
    }

    /// What `folder` holds: folders first, by name; classes inside others are left out.
    fn listed(&self, folder: &VfsPath) -> Result<Vec<(VfsPath, String, bool)>> {
        let entries = self.file_systems.vfs().read_dir(folder)?;
        let mut listed: Vec<(VfsPath, String, bool)> = entries
            .into_iter()
            .filter_map(|entry| {
                let name = entry.path.file_name()?.to_string();
                let inner =
                    name.ends_with(".class") && stem(&name) != name.trim_end_matches(".class");
                let kept = !inner && name != "__pycache__" && name != ".DS_Store";
                kept.then(|| (entry.path.clone(), name, entry.kind == FileKind::Directory))
            })
            .collect();
        listed.sort_by_cached_key(|(_, name, dir)| (!dir, name.to_lowercase(), name.clone()));
        Ok(listed)
    }

    /// Where the file opened as `path` is on disk or in an archive, as far as its name tells.
    fn place(&self, path: &VfsPath) -> VfsPath {
        let scheme = path.scheme().as_str();
        if scheme == Scheme::FILE || scheme == Scheme::JAR {
            return path.clone();
        }
        // A server's name for it, kept in the first part of the path.
        let named = opaque_uri(&path.to_string())
            .and_then(|uri| decoded(&uri))
            .filter(|uri| uri.contains(":/"))
            .and_then(|uri| VfsPath::parse(&uri).ok());
        if let Some(named) = named {
            return named;
        }
        // Another view of a file: `decompiled:///jar/libs/a.jar!/org/A.java`.
        if self.file_systems.owner(scheme).is_some()
            && let Some((inner, rest)) = path.path().trim_start_matches('/').split_once('/')
            && let Ok(viewed) = VfsPath::parse(&format!("{inner}:///{rest}"))
        {
            return viewed;
        }
        path.clone()
    }

    /// The file `entry` below `root`, whatever its ending; else the folder it would be in.
    fn entry(&self, root: &VfsPath, entry: &str) -> Option<VfsPath> {
        let entry = entry.trim_matches('/');
        let (folder, name) = entry.rsplit_once('/').unwrap_or(("", entry));
        let folder = if folder.is_empty() {
            root.clone()
        } else {
            root.join(folder).ok()?
        };
        let listed = self.listed(&folder).ok()?;
        let files = || listed.iter().filter(|(_, _, dir)| !dir);
        let found = files()
            .find(|(_, own, _)| own == name)
            .or_else(|| files().find(|(_, own, _)| stem(own) == stem(name)));
        Some(found.map_or(folder, |(path, _, _)| path.clone()))
    }

    /// Where in the tree the file opened as `path` is, for the project at `root`: the items to
    /// open first and the path of the item then: `{open, path}`; null when it is in no library.
    pub fn find(&self, root: &Path, path: &str) -> Value {
        let Some(opened) = VfsPath::parse(path)
            .or_else(|_| VfsPath::from_local(Path::new(path)))
            .ok()
        else {
            return Value::Null;
        };
        if !self.any(root) {
            return Value::Null;
        }
        let place = self.place(&opened);
        let all = self.all(root);
        let held = all.iter().find_map(|library| {
            let mut roots = library.classes.iter().chain(&library.sources);
            let from = roots.find(|root| place.starts_with(root))?;
            let entry = place.path().get(from.path().len()..)?.to_string();
            Some((library, None, entry))
        });
        let held = held.or_else(|| {
            let (archive, entry) = self.located(&opened)?;
            let of_that_name = |root: &&VfsPath| {
                archive_of(root).is_some_and(|(own, _)| own.rsplit('/').next() == Some(&*archive))
            };
            let named = all.iter().find_map(|library| {
                let from = library.classes.iter().find(of_that_name)?;
                Some((library, Some(from.clone()), entry.clone()))
            });
            // A module of a JDK is a folder there.
            named.or_else(|| {
                all.iter().find_map(|library| {
                    let shown = self.roots(library);
                    let from = shown
                        .iter()
                        .find(|root| root.join(&archive).is_ok_and(|p| self.is_folder(&p)))?;
                    Some((library, Some(from.clone()), format!("{archive}/{entry}")))
                })
            })
        });
        let Some((library, from, entry)) = held else {
            return Value::Null;
        };
        let roots = self.roots(library);
        let within = from.filter(|from| roots.contains(from)).or_else(|| {
            // The root it is in, else the one with the same file.
            let own = roots.iter().find(|root| place.starts_with(root));
            own.or_else(|| {
                let has = |root: &&VfsPath| {
                    let found = self.entry(root, &entry);
                    found.is_some_and(|found| !self.is_folder(&found))
                };
                roots.iter().find(has)
            })
            .or_else(|| roots.first())
            .cloned()
        });
        let Some(within) = within else {
            return Value::Null;
        };
        let mut open = vec![TOP.to_string(), format!("{LIBRARY}{}", library.key)];
        if roots.len() > 1 {
            open.push(format!("{FILE}{within}"));
        }
        let target = self.entry(&within, &entry).filter(|found| *found != within);
        json!({ "open": open, "path": target.as_ref().map(text_of) })
    }

    /// What the plugin that knows files named like `path` says of it.
    fn located(&self, path: &VfsPath) -> Option<(String, String)> {
        let scheme = path.scheme().as_str();
        let defs = self.defs();
        let def = defs
            .iter()
            .find(|def| def.schemes.iter().any(|own| own == scheme))?;
        let text = path.to_string();
        let args = json!({ "path": text, "uri": opaque_uri(&text) });
        let answer = self.call(def, "locate", &args).ok()?;
        Some((
            answer["archive"].as_str()?.to_string(),
            answer["entry"].as_str()?.to_string(),
        ))
    }

    /// A plugin's `project/libraries` (`{project, parent?, compact}`) → `{items}`.
    pub fn plugin_request(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            project: PathBuf,
            #[serde(default)]
            parent: Option<String>,
            #[serde(default)]
            compact: bool,
        }
        let args: Args = from_value(params)?;
        let items = self.items(&args.project, args.parent.as_deref(), args.compact)?;
        Ok(json!({ "items": items }))
    }

    /// A plugin's `project/librariesChanged` (`{project?}`): what it finds is another now.
    pub fn plugin_changed(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            #[serde(default)]
            project: Option<PathBuf>,
        }
        let Args { project } = from_value(params)?;
        self.changed(project.as_deref());
        Ok(Value::Null)
    }

    /// Adds `libraries/find` of the session of `window` to `router`.
    pub fn serve(
        self: &Arc<Self>,
        window: &str,
        shell: &Arc<dyn Shell>,
        router: &mut Router,
    ) -> Result<()> {
        #[derive(Deserialize)]
        struct Args {
            path: String,
        }
        let (this, shell, label) = (Arc::clone(self), Arc::clone(shell), window.to_string());
        router.request("libraries/find", move |params, _context| {
            let Args { path } = from_value(params)?;
            Ok(shell
                .project_of(&label)
                .map_or(Value::Null, |root| this.find(&root, &path)))
        })?;
        Ok(())
    }
}

/// One of the several folders and archives of a library.
fn root_item(root: &VfsPath) -> Value {
    let name = match archive_of(root) {
        Some((archive, _)) => archive.rsplit('/').next().unwrap_or(archive),
        None => root.file_name().unwrap_or(root.path()),
    };
    json!({
        "id": format!("{FILE}{root}"),
        "name": name,
        "path": text_of(root),
        "kind": "dir",
        "icon": "package",
        "hasChildren": true,
        "fixed": true,
        "contextMenu": MENU,
    })
}

#[cfg(test)]
#[path = "libraries_test.rs"]
mod tests;
