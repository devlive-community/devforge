//! The Maven plugin's code: the Maven provider of the toolchains plugin, which finds the Maven
//! distributions installed on this machine (see [`detect`]), those that can be downloaded (see
//! [`catalog`]) and the version a project asks for (see [`requirements`]).
//!
//! It contributes the extension `maven` (implementation `maven`) to the toolchains plugin's
//! point `org.devlive.devforge.toolchains.provider`. The toolchains plugin calls:
//!
//! - `detect` → `{toolchains: [..]}` in the toolchains plugin's shape;
//! - `remoteOptions` → `{vendors: [{id, name}], versions: [{major, earlyAccess}]}`;
//! - `listRemote` (a [`catalog::Query`]) → `{packages: [..]}`;
//! - `resolve` (`{id}`) → where the release is downloaded from and its SHA-512;
//! - `verify` (`{dir}`) → `{toolchain}`: the Maven unpacked in `dir`;
//! - `requirements` (`{project}`) → `{requirements: [..]}`, strongest first.
//!
//! It also imports Maven projects: the extension `maven` (implementation `maven-import`) of the
//! platform's point `org.devlive.devforge.platform.projectImporter` answers `import`
//! (`{project}`) with the project's model read from its POM files (see [`import`]), then reads
//! the project the way Maven does in the background (see [`full`]), on the JVM Bridge plugin's
//! sidecar, and asks the IDE to import again once it knows more.
//!
//! Its tool window (`ui/maven/index.js`) calls the plugin's code (see [`window`]):
//!
//! - `view` → the window's project as [`window::view`] shows it;
//! - `reimport` → reads the project again the way Maven does, even if nothing changed;
//! - `setOffline` (`{offline}`), `setProfile` (`{id, chosen: true|false|null}`) → keeps the
//!   user's choice for the project and reads it again with it.
//!
//! - `downloadSources` → asks the JVM repository plugin for the sources jars of the libraries
//!   that have none, in the background, then imports again with them (see [`sources`]);
//! - `runGoal` (`{pom, module, goals}`) → runs the goals of that module (see [`goal`]) with the
//!   window's offline switch and profiles, as a run of the window that is not saved.
//!
//! The window hears [`window::CHANGED`] (`{project}`) when a full import starts or ends.
//!
//! Its run configuration type `goal` (implementation `goal`) runs Maven goals: the platform
//! asks `launch` and `debug` (`{project, configuration}`) for the command (see [`goal`]).
//!
//! It makes new Java projects too (see [`new_project`]).

pub mod analyze;
pub mod catalog;
pub mod completion;
pub mod declared;
pub mod detect;
pub mod full;
pub mod goal;
pub mod import;
pub mod new_project;
pub mod pom;
pub mod requirements;
pub mod sources;
pub mod window;
pub mod xml;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_process_sdk::roots::Nested;
use devforge_process_sdk::{
    Cx, Host, Plugin, PluginMutex, Reply, SERVICE_NOTE, SETTINGS_CHANGED, Serial, ServiceCall,
    TASK_CANCELLED, Turn, UiCaller,
};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};

/// The full imports: running, and the last answers by project with their fingerprints; the
/// last fast import of each project.
#[derive(Debug, Default)]
struct FullImports {
    running: Serial<PathBuf>,
    answers: PluginMutex<HashMap<PathBuf, (String, Value)>>,
    models: PluginMutex<HashMap<PathBuf, Value>>,
}

/// The Maven plugin as the IDE runs it. Calls run at the same time; the user's choices of one
/// project change one at a time.
#[derive(Debug, Default)]
pub struct MavenPlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
    catalog: PluginMutex<Cache>,
    full: Arc<FullImports>,
    choosing: Serial<PathBuf>,
    /// How Maven projects below an opened project are looked for, as last read from the settings.
    nested: PluginMutex<Nested>,
}

/// The plugin's settings section.
const SECTION: &str = "maven";

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE"))
}

#[derive(Debug, serde::Deserialize)]
struct DirArgs {
    dir: std::path::PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct ProjectArgs {
    project: std::path::PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct IdArgs {
    id: String,
}

#[derive(Debug, serde::Deserialize)]
struct OfflineArgs {
    offline: bool,
}

#[derive(Debug, serde::Deserialize)]
struct GoalArgs {
    pom: PathBuf,
    module: String,
    goals: String,
}

#[derive(Debug, serde::Deserialize)]
struct CompletionArgs {
    text: String,
    offset: usize,
}

/// The implementation of the language service for `pom.xml`.
const POM_SERVICE: &str = "pom";

/// The JVM Repository plugin's artifacts through its service; nothing when it fails.
struct HostRepository<'a>(&'a Host);

impl HostRepository<'_> {
    fn ask(&self, method: &str, args: Value) -> Value {
        let timeout = std::time::Duration::from_secs(30);
        self.0
            .call_service(sources::INTERFACE, method, args, timeout)
            .unwrap_or_else(|error| {
                eprintln!("maven: the artifacts could not be searched: {error}");
                Value::Null
            })
    }
}

impl completion::Repository for HostRepository<'_> {
    fn search(&self, text: &str) -> Vec<(String, String, String)> {
        let answer = self.ask("search", json!({ "text": text, "limit": 200 }));
        answer["artifacts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                let field = |key: &str| a[key].as_str().unwrap_or_default().to_string();
                let newest = a["versions"][0]["version"].as_str().unwrap_or_default();
                (field("group"), field("artifact"), newest.to_string())
            })
            .collect()
    }

    fn versions(&self, group: &str, artifact: &str) -> Vec<String> {
        let answer = self.ask("versions", json!({ "group": group, "artifact": artifact }));
        answer["versions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["version"].as_str().map(str::to_string))
            .collect()
    }
}

#[derive(Debug, serde::Deserialize)]
struct ExcludeArgs {
    pom: PathBuf,
    /// The dependency the POM declares, and the artifact it brings.
    from: String,
    name: String,
}

#[derive(Debug, serde::Deserialize)]
struct PomArgs {
    pom: String,
}

#[derive(Debug, serde::Deserialize)]
struct ProfileArgs {
    id: String,
    chosen: Option<bool>,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// The release list, read through the IDE.
fn fetch_list(host: &Host, url: &str) -> Result<String> {
    let read = host.fetch(url, None)?;
    if read.status != 200 {
        return Err(Error::new("maven.catalog-unreachable").with("status", read.status.to_string()));
    }
    Ok(read.text)
}

/// A file that may not be there: `None` unless it is.
fn fetch_file(host: &Host, url: &str) -> Result<Option<String>> {
    let read = host.fetch(url, None)?;
    Ok((read.status == 200).then_some(read.text))
}

impl MavenPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for Maven in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
            ..Self::default()
        }
    }

    /// How Maven projects below an opened project are looked for, read from the settings (the
    /// last known way when they cannot be read).
    fn read_nested(&self, host: &Host) -> Nested {
        let keys = Nested::keys(SECTION);
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        match host.settings(&keys) {
            Ok(values) => {
                let nested = Nested::from_settings(SECTION, &values);
                *self.nested.lock() = nested;
                nested
            }
            Err(_) => *self.nested.lock(),
        }
    }

    /// The project's model: the fast import, refined with the last full import's answer; a
    /// full import starts in the background when that answer is missing or out of date.
    fn import(&self, host: &Host, project: &Path) -> Result<Value> {
        self.read(host, project, false)
    }

    /// [`Self::import`]; with `again`, the full import starts even if its answer is current.
    fn read(&self, host: &Host, project: &Path, again: bool) -> Result<Value> {
        let home = home();
        let fast = import::import_project(project, home.as_deref(), self.read_nested(host))?;
        self.full
            .models
            .lock()
            .insert(project.to_path_buf(), fast.clone());
        let poms = full::poms_of(&fast);
        let settings = home
            .as_ref()
            .and_then(|h| std::fs::read_to_string(h.join(".m2").join("settings.xml")).ok())
            .unwrap_or_default();
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let options = data
            .as_deref()
            .map(|data| window::load_options(data, project))
            .unwrap_or_default();
        let kept = data.as_deref().map(sources::load).unwrap_or_default();
        let fingerprint = full::fingerprint(&poms, &settings, &options.fingerprint());
        let known = self.answer(project, data.as_deref());
        let current = known.as_ref().is_some_and(|(made, _)| *made == fingerprint);
        if (again || !current)
            && let (Some(home), Some(dir)) = (home.as_deref(), env_dir("DEVFORGE_PLUGIN_DIR"))
        {
            let job = Job {
                project: project.to_path_buf(),
                fingerprint,
                params: full::request(
                    &poms,
                    &import::local_repository(home),
                    &window::apply(&full::parse_settings(&settings), &options),
                ),
                classpath: full::classpath(&dir),
                data,
            };
            start_full(host, &self.full, job);
        }
        // Until the new answer comes, the last one is closer than none.
        let mut model = match known {
            Some((_, answer)) => full::refine(&fast, &answer),
            None => fast,
        };
        sources::attach(&mut model, &kept);
        Ok(model)
    }

    /// The model last imported for `project`, as the IDE has it.
    fn current(&self, project: &Path) -> Result<Value> {
        let remembered = self.full.models.lock().get(project).cloned();
        let fast = match remembered {
            Some(model) => model,
            None => import::import_project(project, home().as_deref(), *self.nested.lock())?,
        };
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let mut model = match self.answer(project, data.as_deref()) {
            Some((_, answer)) => full::refine(&fast, &answer),
            None => fast,
        };
        if let Some(data) = data.as_deref() {
            sources::attach(&mut model, &sources::load(data));
        }
        Ok(model)
    }

    /// Asks for the sources jars of `project`'s libraries that have none, in the background;
    /// answers how many it asks for.
    fn download_sources(&self, host: &Host, project: &Path) -> Result<Value> {
        let data = env_dir("DEVFORGE_PLUGIN_DATA").ok_or_else(|| Error::new("maven.no-data"))?;
        let missing = sources::missing(&self.current(project)?);
        let count = missing.len();
        if count == 0 {
            return Ok(json!({ "count": 0 }));
        }
        let (host, project) = (host.clone(), project.to_path_buf());
        // The service downloads for long; the window hears how many at once.
        let _ = std::thread::Builder::new()
            .name("maven-sources".into())
            .spawn(move || {
                let answer = host.call_service(
                    sources::INTERFACE,
                    "sources",
                    json!({ "artifacts": missing, "download": true }),
                    std::time::Duration::from_secs(60 * 60),
                );
                let found = match answer {
                    Ok(answer) => sources::found(&answer),
                    Err(error) => {
                        eprintln!("maven: sources could not be downloaded: {error}");
                        return;
                    }
                };
                if let Err(error) = sources::remember(&data, found) {
                    eprintln!("maven: {error}");
                }
                if let Err(error) =
                    host.request("workspace/reimport", json!({ "project": project }))
                {
                    eprintln!("maven: the project could not be imported again: {error}");
                }
                changed(&host, &project);
            });
        Ok(json!({ "count": count }))
    }

    /// The last full import's answer for `project` and its fingerprint: remembered, else kept
    /// on disk.
    fn answer(&self, project: &Path, data: Option<&Path>) -> Option<(String, Value)> {
        // Its own statement: the guard must be gone before the lock is taken again.
        let remembered = self.full.answers.lock().get(project).cloned();
        remembered.or_else(|| {
            let kept = full::load(data?, project)?;
            self.full
                .answers
                .lock()
                .insert(project.to_path_buf(), kept.clone());
            Some(kept)
        })
    }

    /// What the tool window shows of `project`.
    fn view(&self, project: &Path) -> Result<Value> {
        let remembered = self.full.models.lock().get(project).cloned();
        let model = match remembered {
            Some(model) => model,
            None => match import::import_project(project, home().as_deref(), *self.nested.lock()) {
                Ok(model) => model,
                Err(error) if error.code() == "maven.pom-missing" => json!({ "modules": [] }),
                Err(error) => return Err(error),
            },
        };
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let options = data
            .as_deref()
            .map(|data| window::load_options(data, project))
            .unwrap_or_default();
        let answer = self.answer(project, data.as_deref()).map(|(_, a)| a);
        let importing = self.full.running.is_busy(&project.to_path_buf());
        Ok(window::view(
            project,
            &model,
            answer.as_ref(),
            &options,
            importing,
        ))
    }

    /// The dependency analysis of the module whose POM is `pom`, from the last full import;
    /// `null` while there is none.
    fn analyze(&self, project: &Path, pom: &str) -> Result<Value> {
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let Some((_, answer)) = self.answer(project, data.as_deref()) else {
            return Ok(Value::Null);
        };
        let module = answer["modules"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["pom"].as_str() == Some(pom))
            .ok_or_else(|| Error::new("maven.no-module").with("pom", pom))?;
        let tree = module["tree"].as_array().map_or(&[][..], Vec::as_slice);
        Ok(analyze::analyze(tree))
    }

    /// The versions the project's POMs name, each `{group, artifact, version, path, start, end}`
    /// with the bytes of the version in the file at `path`.
    fn declared(&self, host: &Host, project: &Path) -> Result<Vec<Value>> {
        let view = self.view(project)?;
        let modules = view["modules"].as_array().cloned().unwrap_or_default();
        let mut own = Vec::new();
        let mut texts: Vec<(PathBuf, String)> = Vec::new();
        for module in &modules {
            own.push((module["groupId"].as_str(), module["artifactId"].as_str()));
            let Some(pom) = module["pom"].as_str().map(PathBuf::from) else {
                continue;
            };
            if let Some(text) = text_of(host, &pom) {
                texts.push((pom, text));
            }
        }
        let mut found = Vec::new();
        for (path, text) in &texts {
            for one in declared::versions(text) {
                // What the project makes itself is not looked for elsewhere.
                if own.contains(&(Some(&one.group), Some(&one.artifact))) {
                    continue;
                }
                let place = match declared::property_name(&one.version) {
                    None => Some((path, one.version, one.place)),
                    Some(name) => above(path, &texts).into_iter().find_map(|(path, text)| {
                        let (version, place) = declared::property(text, name)?;
                        Some((path, version, place))
                    }),
                };
                let Some((path, version, place)) = place else {
                    continue;
                };
                if version.starts_with(|c: char| c.is_ascii_digit()) {
                    found.push(json!({
                        "group": one.group, "artifact": one.artifact, "version": version,
                        "path": path, "start": place.start, "end": place.end,
                    }));
                }
            }
        }
        Ok(found)
    }

    /// The versions the project's POMs name that Maven Central has a newer one for.
    fn updates(&self, host: &Host, project: &Path) -> Result<Value> {
        let found = self.declared(host, project)?;
        let args = json!({ "root": project, "declared": found });
        host.call_service(sources::INTERFACE, "updates", args, UPDATES_TIMEOUT)
    }

    /// The change that has the POM leave out an artifact one of its dependencies brings.
    fn exclude(host: &Host, args: &ExcludeArgs) -> Result<Value> {
        let missing = || Error::new("maven.not-declared").with("name", args.from.clone());
        let parts = |name: &str| {
            let mut parts = name.split(':').map(str::to_string);
            Some((parts.next()?, parts.next()?))
        };
        let from = parts(&args.from).ok_or_else(missing)?;
        let (group, artifact) = parts(&args.name).ok_or_else(missing)?;
        let text = text_of(host, &args.pom).ok_or_else(missing)?;
        let made = declared::exclude(&text, (&from.0, &from.1), &group, &artifact);
        let made = made.ok_or_else(missing)?;
        Ok(json!({
            "title": "analyzer.exclude",
            "changes": [{
                "path": args.pom,
                "kind": "edit",
                "edits": [{ "start": made.at, "end": made.at, "old": "", "text": made.text }],
            }],
        }))
    }

    /// Keeps the user's choices for `project` changed by `change`, then reads it with them.
    fn choose(
        &self,
        host: &Host,
        project: &Path,
        change: impl FnOnce(&mut window::Options),
    ) -> Result<Value> {
        let data = env_dir("DEVFORGE_PLUGIN_DATA").ok_or_else(|| Error::new("maven.no-data"))?;
        self.choosing.run(project.to_path_buf(), || {
            let mut options = window::load_options(&data, project);
            change(&mut options);
            window::save_options(&data, project, &options)
        })?;
        self.read(host, project, false)?;
        changed(host, project);
        Ok(Value::Null)
    }

    /// How to run a goal configuration.
    fn launch_goal(&self, host: &Host, args: Value) -> Result<Value> {
        let goal::LaunchArgs {
            project,
            configuration,
        } = parse(args)?;
        self.answer_goal(host, &project, &configuration.options)
    }

    /// Fails when there is no Maven, or no JDK, to run a configuration with.
    fn has_sdk(&self, host: &Host, args: Value) -> Result<Value> {
        let answer = self.launch_goal(host, args.clone())?;
        let own = args["configuration"]["options"]["jdk"].as_str();
        let inherited = env_dir("JAVA_HOME").is_some_and(|home| goal::is_jdk(&home));
        if inherited
            || own.is_some_and(|own| !own.trim().is_empty())
            || answer["env"]["JAVA_HOME"].is_string()
        {
            return Ok(Value::Null);
        }
        Err(Error::new("maven.no-jdk").with("sdk", "jdk"))
    }

    /// How to compile a module before it runs; null for one Maven does not know.
    fn build(&self, host: &Host, args: &Value) -> Result<Value> {
        let project = PathBuf::from(args["project"].as_str().unwrap_or_default());
        let Some(pom) = args["module"]["properties"]["maven"]["pom"].as_str() else {
            return Ok(Value::Null);
        };
        let choices = env_dir("DEVFORGE_PLUGIN_DATA")
            .map(|data| window::load_options(&data, &project))
            .unwrap_or_default();
        let roots = import::maven_roots(&project, self.read_nested(host));
        let tests = args["tests"] == true;
        let options = goal::build(&roots, Path::new(pom), tests, &choices);
        self.answer_goal(host, &project, &options)
    }

    /// How to build, rebuild or clean the whole project: each of its Maven roots.
    fn make(&self, host: &Host, args: &Value) -> Result<Value> {
        let project = PathBuf::from(args["project"].as_str().unwrap_or_default());
        let action = args["action"].as_str().unwrap_or_default();
        let choices = env_dir("DEVFORGE_PLUGIN_DATA")
            .map(|data| window::load_options(&data, &project))
            .unwrap_or_default();
        let steps = import::maven_roots(&project, self.read_nested(host))
            .iter()
            .filter_map(|root| goal::make(root, action, &choices))
            .map(|options| self.answer_goal(host, &project, &options))
            .collect::<Result<Vec<Value>>>()?;
        Ok(json!({ "steps": steps }))
    }

    fn answer_goal(&self, host: &Host, project: &Path, options: &goal::Options) -> Result<Value> {
        let folder = goal::working_folder(project, options, *self.nested.lock());
        let places = self.places.clone().unwrap_or_else(Places::current);
        let mvn = goal::maven(project, &folder, options, || {
            detect(&places)
                .into_iter()
                .find_map(|found| found.executables.get("mvn").cloned())
        })?;
        let inherited = env_dir("JAVA_HOME");
        // A configuration that names its JDK needs none looked for.
        let java_home = if options.jdk.trim().is_empty() {
            goal::java_home_for(
                bound_jdk(host, project),
                inherited.as_deref(),
                goal::located_java_home,
                || known_jdks(host),
            )
        } else {
            None
        };
        goal::answer(options, &mvn, &folder, java_home.as_deref())
    }

    /// Runs `goals` of the module whose POM is `pom` in `window`.
    fn run_goal(&self, host: &Host, window: &str, project: &Path, args: GoalArgs) -> Result<Value> {
        let choices = env_dir("DEVFORGE_PLUGIN_DATA")
            .map(|data| window::load_options(&data, project))
            .unwrap_or_default();
        let configuration = goal::from_window(
            project,
            &args.pom,
            &args.module,
            args.goals.trim(),
            &choices,
        );
        host.request(
            "run/start",
            json!({ "window": window, "configuration": configuration }),
        )
    }

    fn versions(&self, host: &Host) -> Result<Vec<catalog::Version>> {
        let url = catalog::metadata_url();
        // Its own statement: the lock must be gone before the IDE is asked.
        let kept = self.catalog.lock().fresh(&url);
        let text = match kept {
            Some(text) => text,
            None => {
                let text = fetch_list(host, &url)?;
                self.catalog.lock().keep(&url, &text);
                text
            }
        };
        catalog::parse_versions(&text)
    }
}

/// How long Central may take to say which versions there are.
const UPDATES_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3 * 60);

/// The text of `path` as the editor has it, else as it is on disk.
fn text_of(host: &Host, path: &Path) -> Option<String> {
    let open = host.editor_text(path).ok().flatten();
    open.or_else(|| std::fs::read_to_string(path).ok())
}

/// The POM at `path` and those it may inherit from: its parents by `relativePath`, as far as
/// `texts` has them.
fn above<'a>(path: &Path, texts: &'a [(PathBuf, String)]) -> Vec<(&'a PathBuf, &'a String)> {
    let mut found: Vec<(&PathBuf, &String)> = Vec::new();
    let mut next = Some(path.to_path_buf());
    while let Some(path) = next.take() {
        let known = texts.iter().find(|(file, _)| *file == path);
        let Some((file, text)) = known.filter(|(file, _)| found.iter().all(|(f, _)| *f != file))
        else {
            break;
        };
        found.push((file, text));
        next = declared::parent(file, text);
    }
    found
}

/// The service that tells other plugins where the project writes down its versions.
const VERSIONS: &str = "versions";

/// The registry of the toolchains plugin, which knows the JDKs of this machine and of projects.
const TOOLCHAINS: &str = "devforge:toolchains/registry@1.0.0";
const TOOLCHAINS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

fn home_of(entry: &Value) -> Option<PathBuf> {
    entry["home"].as_str().map(PathBuf::from)
}

/// The JDK `project` was given; none when it has none or the registry cannot say.
fn bound_jdk(host: &Host, project: &Path) -> Option<PathBuf> {
    let args = json!({ "project": project, "kind": "jdk" });
    let bound = host.call_service(TOOLCHAINS, "bound", args, TOOLCHAINS_TIMEOUT);
    bound.ok().as_ref().and_then(home_of)
}

/// The JDKs the toolchains plugin knows; none when it cannot say.
fn known_jdks(host: &Host) -> Vec<PathBuf> {
    let args = json!({ "kind": "jdk" });
    let listed = host.call_service(TOOLCHAINS, "list", args, TOOLCHAINS_TIMEOUT);
    let listed = listed.ok().and_then(|listed| listed.as_array().cloned());
    listed
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry["missing"] != json!(true))
        .filter_map(home_of)
        .collect()
}

impl Plugin for MavenPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("maven", "detect") => {
                let places = self.places.clone().unwrap_or_else(Places::current);
                Ok(json!({ "toolchains": detect(&places) }))
            }
            ("maven", "remoteOptions") => {
                let versions = self.versions(host)?;
                Ok(json!({
                    "vendors": catalog::vendors(),
                    "versions": catalog::majors(&versions),
                }))
            }
            ("maven", "listRemote") => {
                let query: Query = if args.is_null() {
                    Query::default()
                } else {
                    parse(args)?
                };
                let versions = self.versions(host)?;
                Ok(json!({ "packages": catalog::packages(&versions, &query) }))
            }
            ("maven", "resolve") => {
                let IdArgs { id } = parse(args)?;
                let resolved = catalog::resolve(&id, cfg!(windows), |url| fetch_file(host, url))?;
                serde_json::to_value(resolved)
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("maven", "requirements") => {
                let ProjectArgs { project } = parse(args)?;
                Ok(json!({ "requirements": requirements::read(&project) }))
            }
            ("maven", "verify") => {
                let DirArgs { dir } = parse(args)?;
                Ok(json!({ "toolchain": detect::verify(&dir)? }))
            }
            (goal::IMPLEMENTATION, "sdk") => self.has_sdk(host, args),
            (goal::IMPLEMENTATION, "launch") => self.launch_goal(host, args),
            (goal::IMPLEMENTATION, "build") => self.build(host, &args),
            (goal::IMPLEMENTATION, "make") => self.make(host, &args),
            (goal::IMPLEMENTATION, "debug") => {
                let launch = self.launch_goal(host, args)?;
                Ok(goal::debug_answer(launch, goal::free_port()?))
            }
            (POM_SERVICE, "completion") => {
                let CompletionArgs { text, offset } = parse(args)?;
                Ok(completion::complete(&text, offset, &HostRepository(host)))
            }
            (new_project::IMPLEMENTATION, "generate") => {
                new_project::generate(&parse(args)?)?;
                Ok(Value::Null)
            }
            ("maven-import", "import") => {
                let ProjectArgs { project } = parse(args)?;
                self.import(host, &project)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        if (call.implementation.as_str(), call.method.as_str()) != (VERSIONS, "declared") {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)));
            return;
        }
        let declared =
            parse(call.args).and_then(|ProjectArgs { project }| self.declared(cx.host(), &project));
        reply.send(declared.map(|declared| json!({ "declared": declared })));
    }

    fn ui_request(
        &self,
        host: &Cx,
        caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let project = caller
            .project
            .clone()
            .ok_or_else(|| Error::new("maven.no-project"))?;
        match method {
            "view" => self.view(&project),
            "reimport" => {
                self.read(host, &project, true)?;
                changed(host, &project);
                Ok(Value::Null)
            }
            "setOffline" => {
                let OfflineArgs { offline } = parse(params)?;
                self.choose(host, &project, |options| options.offline = offline)
            }
            "setProfile" => {
                let ProfileArgs { id, chosen } = parse(params)?;
                self.choose(host, &project, |options| options.set_profile(&id, chosen))
            }
            "downloadSources" => self.download_sources(host, &project),
            "analyze" => {
                let PomArgs { pom } = parse(params)?;
                self.analyze(&project, &pom)
            }
            "updates" => self.updates(host, &project),
            "exclude" => Self::exclude(host, &parse(params)?),
            "runGoal" => self.run_goal(host, &caller.window, &project, parse(params)?),
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        if topic == SETTINGS_CHANGED {
            // Where the projects are may have changed: every project read so far is read again.
            let projects: Vec<PathBuf> = self.full.models.lock().keys().cloned().collect();
            for project in projects {
                if let Err(error) = cx
                    .host()
                    .request("workspace/reimport", json!({ "project": project }))
                {
                    eprintln!("maven: the project could not be imported again: {error}");
                }
            }
            return;
        }
        if topic == SERVICE_NOTE {
            cx.task_note(&event);
            return;
        }
        let Some(key) = event.get("key").and_then(Value::as_str) else {
            return;
        };
        if topic != TASK_CANCELLED || !key.starts_with(full::TASK_PREFIX) {
            return;
        }
        let args = json!({ "key": key });
        let timeout = std::time::Duration::from_secs(10);
        if let Err(error) = cx.call_service(full::INTERFACE, "cancel", args, timeout) {
            eprintln!("maven: the full import could not be cancelled: {error}");
        }
    }
}

/// One full import to run.
struct Job {
    project: PathBuf,
    fingerprint: String,
    params: Value,
    classpath: Vec<String>,
    data: Option<PathBuf>,
}

/// Runs `job` on a thread of its own as a cancellable task, unless one runs for its project:
/// asks the JVM Bridge plugin's sidecar, keeps the answer, and asks the IDE to import the
/// project again so the answer reaches the model.
fn start_full(host: &Host, imports: &Arc<FullImports>, job: Job) {
    let Some(turn) = imports.running.try_claim(job.project.clone()) else {
        return;
    };
    let (worker, shared) = (host.clone(), Arc::clone(imports));
    let project = job.project.clone();
    let spawned = std::thread::Builder::new()
        .name("maven-full-import".into())
        .spawn(move || run_full(&worker, &shared, &job, turn));
    // A thread that did not start dropped the turn with it.
    if spawned.is_ok() {
        changed(host, &project);
    }
}

/// Tells the tool window that what it shows of `project` may have changed.
fn changed(host: &Host, project: &Path) {
    let data = json!({ "project": project.display().to_string() });
    if let Err(error) = host.emit(None, window::CHANGED, data) {
        eprintln!("maven: the tool window was not told of a change: {error}");
    }
}

fn run_full(host: &Host, imports: &FullImports, job: &Job, turn: Turn<PathBuf>) {
    run_job(host, imports, job);
    // Its turn over first, so the window sees the import as over.
    drop(turn);
    changed(host, &job.project);
}

fn run_job(host: &Host, imports: &FullImports, job: &Job) {
    let key = format!("{}{}", full::TASK_PREFIX, job.project.display());
    let name = job
        .project
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let Ok(task) = host.start_project_task(
        &job.project,
        &key,
        "task.fullImport",
        json!({ "project": name }),
        true,
    ) else {
        return;
    };
    let args = json!({
        "purpose": full::PURPOSE,
        "classpath": job.classpath,
        "method": full::METHOD,
        "params": job.params,
        "timeoutMs": u64::try_from(full::TIMEOUT.as_millis()).unwrap_or(u64::MAX),
        "key": key,
        "project": job.project,
    });
    let answer = match host
        .call_service(full::INTERFACE, "call", args, full::TIMEOUT)
        .map_err(full::failure)
    {
        Ok(answer) => answer,
        Err(error) => {
            let _ = task.fail(&error);
            return;
        }
    };
    let problems = answer["problems"].as_array().into_iter().flatten().chain(
        answer["modules"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|module| module["problems"].as_array().into_iter().flatten()),
    );
    for problem in problems.take(100) {
        let text = format!(
            "{}: {}",
            problem["pom"].as_str().unwrap_or_default(),
            problem["message"].as_str().unwrap_or_default()
        );
        let _ = task.log("warn", &text);
    }
    if let Some(data) = &job.data
        && let Err(error) = full::save(data, &job.project, &job.fingerprint, &answer)
    {
        let _ = task.log("warn", &error.to_string());
    }
    imports
        .answers
        .lock()
        .insert(job.project.clone(), (job.fingerprint.clone(), answer));
    let _ = task.succeed();
    if let Err(error) = host.request("workspace/reimport", json!({ "project": job.project })) {
        eprintln!("maven: the project could not be imported again: {error}");
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
