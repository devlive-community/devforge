//! The JVM plugin's code. For now: the JDK provider of the toolchains plugin, which finds the
//! JDKs installed on this machine (see [`detect`]) and those that can be downloaded (see
//! [`catalog`]).
//!
//! It contributes the extension `jdk` (implementation `jdk`) to the toolchains plugin's point
//! `org.devlive.devforge.toolchains.provider`. The toolchains plugin calls:
//!
//! - `detect` → `{toolchains: [..]}` in the toolchains plugin's shape;
//! - `remoteOptions` → `{vendors: [{id, name}], versions: [{major, support, earlyAccess}]}`;
//! - `listRemote` (a [`catalog::Query`]) → `{packages: [..]}`;
//! - `resolve` (`{id}`) → where the package is downloaded from and its checksum;
//! - `verify` (`{dir}`) → `{toolchain}`: the JDK unpacked in `dir`, once seen to run;
//! - `requirements` (`{project}`) → `{requirements: [..]}`: what JDK the project asks for,
//!   strongest first (see [`requirements`]).
//!
//! It also contributes the run configuration types `application` and `jar` (implementation
//! `run`, see [`run`]): the platform asks `launch` how to run one, and `choices` (`{project,
//! key}`) what the form offers for a field: main classes, modules and JDKs (see [`choices`]).
//!
//! Its service `devforge:jvm/launcher@1.0.0` (implementation `launcher`) starts main classes
//! for plugins that depend on it, with their own run configuration types: `launch` and `debug`
//! (`{project, options}`, the options of an `application` configuration) answer as the
//! platform's `launch` and `debug` do, `choices` (`{project, key}`) as the form's, `places`
//! (`{path, text}`) and `produce` (the same) as for the lines and the configuration of a
//! source that declares a main method. `projectJava` (`{project, level?}`) answers `{java}`, the
//! `java` such a program of the project runs with.
//!
//! Its service `devforge:jvm/classes@1.0.0` (implementation `classes`) is for debuggers that
//! replace classes in a running JVM (see [`classes`]).

pub mod catalog;
pub mod choices;
pub mod classes;
pub mod detect;
pub mod release;
pub mod requirements;
pub mod run;
mod threads;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, PluginMutex, Reply, ServiceCall};
use serde_json::{Value, json};

use crate::catalog::{Cache, Machine, Query};
use crate::detect::{Places, detect};

/// The JVM plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct JvmPlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
    catalog: PluginMutex<Cache>,
    /// The classes of the projects being debugged.
    classes: PluginMutex<std::collections::BTreeMap<std::path::PathBuf, classes::Remembered>>,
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
struct ChoicesArgs {
    project: std::path::PathBuf,
    key: String,
}

#[derive(Debug, serde::Deserialize)]
struct LaunchArgs {
    project: std::path::PathBuf,
    configuration: LaunchConfiguration,
}

#[derive(Debug, serde::Deserialize)]
struct LaunchConfiguration {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    options: run::Options,
}

/// What the launcher service is asked to start: an `application` configuration's options.
#[derive(Debug, serde::Deserialize)]
struct LauncherArgs {
    project: std::path::PathBuf,
    #[serde(default)]
    options: run::Options,
}

impl From<LauncherArgs> for LaunchArgs {
    fn from(args: LauncherArgs) -> Self {
        LaunchArgs {
            project: args.project,
            configuration: LaunchConfiguration {
                kind: "application".to_string(),
                options: args.options,
            },
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct JavaArgs {
    at_least: u32,
}

/// The toolchains plugin's service, which knows the JDK the user chose for a project.
const TOOLCHAINS: &str = "devforge:toolchains/registry@1.0.0";
const TOOLCHAINS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, serde::Deserialize)]
struct ProjectJavaArgs {
    project: std::path::PathBuf,
    #[serde(default)]
    level: Option<String>,
}

/// The implementation of the launcher service.
pub const LAUNCHER: &str = "launcher";

#[derive(Debug, serde::Deserialize)]
struct IdArgs {
    id: String,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// Reads a catalog address through the IDE.
fn fetch(host: &Host, url: &str) -> Result<String> {
    host.fetch(url, None).map(|read| read.text)
}

impl JvmPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for JDKs in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
            ..Self::default()
        }
    }
}

impl JvmPlugin {
    fn places(&self) -> Places {
        self.places.clone().unwrap_or_else(Places::current)
    }

    /// The catalog's answer for `url`: kept for a while, else read through the IDE.
    fn read(&self, host: &Host, url: &str) -> Result<String> {
        // Its own statement: the lock must be gone before the IDE is asked.
        let kept = self.catalog.lock().fresh(url);
        if let Some(text) = kept {
            return Ok(text);
        }
        let text = fetch(host, url)?;
        self.catalog.lock().keep(url, &text);
        Ok(text)
    }

    /// The choices of a field of the run configuration form (see [`choices`]).
    fn choices(&self, host: &Host, args: ChoicesArgs) -> Result<Value> {
        let choices = match args.key.as_str() {
            "mainClass" | "module" => {
                let info = host.request("workspace/get", json!({ "project": args.project }))?;
                let model = &info["project"];
                if args.key == "module" {
                    choices::modules(model)
                } else {
                    choices::main_classes(model)
                }
            }
            "jdk" => choices::jdks(&detect(&self.places())),
            _ => Vec::new(),
        };
        Ok(json!({ "choices": choices }))
    }

    /// The JDK the project at `project` runs with, a module of language level `level`: the one
    /// the user chose for the project, else one it asks for.
    fn jdk(
        &self,
        host: &Host,
        project: &std::path::Path,
        level: Option<&str>,
    ) -> Result<detect::FoundJdk> {
        let args = json!({ "project": project, "kind": "jdk" });
        let chosen = host.call_service(TOOLCHAINS, "chosen", args, TOOLCHAINS_TIMEOUT);
        let home = chosen
            .ok()
            .and_then(|toolchain| toolchain["home"].as_str().map(std::path::PathBuf::from));
        if let Some(jdk) = home.and_then(|home| detect::describe(&home, "project")) {
            return Ok(jdk);
        }
        let places = self.places();
        let found = detect(&places);
        let wanted = run::wanted(&requirements::read(project), level);
        let java_home = places.var("JAVA_HOME");
        run::choose(&found, wanted, java_home.as_deref())
            .cloned()
            .ok_or_else(|| wanted.missing())
    }

    /// The `java` of a JDK of version `at_least` or later, for a plugin's own tools.
    fn java(&self, at_least: u32) -> Result<Value> {
        let places = self.places();
        let found = detect(&places);
        let wanted = run::Wanted::AtLeast(at_least);
        let java_home = places.var("JAVA_HOME");
        let java = run::choose(&found, wanted, java_home.as_deref())
            .and_then(|jdk| jdk.executables.get("java"))
            .ok_or_else(|| wanted.missing())?;
        Ok(json!({ "java": java }))
    }

    /// What the threads of a running JVM do.
    fn threads(&self, args: Value) -> Result<Value> {
        let args: threads::Args = parse(args)?;
        // A runtime has no `jcmd`, but that of any JDK here can ask.
        let any = || {
            let found = detect(&self.places());
            run::choose(&found, run::Wanted::AtLeast(8), None)
                .and_then(|jdk| jdk.executables.get("java").cloned())
        };
        let jcmd = threads::jcmd(&args.program, any)?;
        threads::dump(&jcmd, args.pid)
    }

    /// What the classes service is asked.
    fn classes(&self, host: &Host, method: &str, args: Value) -> Result<Value> {
        let ProjectArgs { project } = parse(args)?;
        let info = host.request("workspace/get", json!({ "project": project }))?;
        let model = &info["project"];
        if method == "remember" {
            let remembered = classes::remember(model);
            self.classes.lock().insert(project, remembered);
            return Ok(Value::Null);
        }
        let Some(mut remembered) = self.classes.lock().get(&project).cloned() else {
            return Ok(json!({ "classes": 0 }));
        };
        let count = classes::recompile(model, &mut remembered, |level| {
            let jdk = self.jdk(host, &project, level).ok()?;
            let javac = jdk.executables.get("javac").cloned()?;
            Some((javac, requirements::major(&jdk.version)?))
        })?;
        self.classes.lock().insert(project, remembered);
        Ok(json!({ "classes": count }))
    }

    /// Fails when there is no JDK to run a configuration with. Without a model the version its
    /// module asks for is not known, only that of the project.
    fn has_jdk(&self, host: &Host, args: &LaunchArgs) -> Result<Value> {
        let options = &args.configuration.options;
        if !options.jdk.trim().is_empty() {
            return run::named_jdk(&options.jdk).map(|_| Value::Null);
        }
        let info = host.request("workspace/get", json!({ "project": args.project }));
        let model = info.map(|info| info["project"].clone()).unwrap_or_default();
        let module = run::module_of(&model, options.main_class.trim(), &options.module);
        let level = module.ok().and_then(|module| {
            let level = &model["modules"][&module]["properties"]["java"]["languageLevel"];
            level.as_str().map(str::to_string)
        });
        self.jdk(host, &args.project, level.as_deref())
            .map(|_| Value::Null)
    }

    /// How to run a configuration of one of this plugin's types (see [`run`]).
    fn launch(&self, host: &Host, args: LaunchArgs) -> Result<Value> {
        let LaunchArgs {
            project,
            configuration,
        } = args;
        let kind = configuration
            .kind
            .rsplit_once('/')
            .map_or(configuration.kind.as_str(), |(_, kind)| kind);
        let mut options = configuration.options;
        let (classpath, level) = if kind == "application" {
            let info = host.request("workspace/get", json!({ "project": project }))?;
            let model = &info["project"];
            if model.is_null() {
                return Err(Error::new("run.no-model"));
            }
            let module = run::module_of(model, options.main_class.trim(), &options.module)?;
            let level = model["modules"][&module]["properties"]["java"]["languageLevel"]
                .as_str()
                .map(str::to_string);
            (run::classpath(model, &module)?, level)
        } else {
            if !options.jar_path.trim().is_empty() {
                options.jar_path = project.join(options.jar_path.trim()).display().to_string();
            }
            (Vec::new(), None)
        };
        let java = if options.jdk.trim().is_empty() {
            self.jdk(host, &project, level.as_deref())?
                .executables
                .get("java")
                .cloned()
                .ok_or_else(|| Error::new("run.no-jdk"))?
        } else {
            run::named_jdk(&options.jdk)?
        };
        run::answer(kind, &options, &java, &classpath)
    }

    /// The module of an `application` configuration, for the platform to build before it runs.
    fn module(host: &Host, args: LaunchArgs) -> Result<Value> {
        let options = args.configuration.options;
        let info = host.request("workspace/get", json!({ "project": args.project }))?;
        let model = &info["project"];
        let name = run::module_of(model, options.main_class.trim(), &options.module)?;
        Ok(json!({ "module": model["modules"][&name], "tests": false }))
    }
}

/// The configuration (`produce`) or the lines (`places`) that run the source `args` give.
fn in_source(method: &str, args: &Value) -> Value {
    let path = std::path::Path::new(args["path"].as_str().unwrap_or_default());
    let text = args["text"].as_str().unwrap_or_default();
    if method == "produce" {
        choices::produce(path, text).unwrap_or(Value::Null)
    } else {
        json!({ "places": choices::places(path, text) })
    }
}

impl Plugin for JvmPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("jdk", "detect") => Ok(json!({ "toolchains": detect(&self.places()) })),
            (run::IMPLEMENTATION, "sdk") => self.has_jdk(host, &parse(args)?),
            (run::IMPLEMENTATION, "launch") => self.launch(host, parse(args)?),
            (run::IMPLEMENTATION, "module") => Self::module(host, parse(args)?),
            (run::IMPLEMENTATION, "threads") => self.threads(args),
            (run::IMPLEMENTATION, "choices") => self.choices(host, parse(args)?),
            (run::IMPLEMENTATION, "produce" | "places") => Ok(in_source(method, &args)),
            (run::IMPLEMENTATION, "debug")
                if args["configuration"]["type"]
                    .as_str()
                    .is_some_and(|kind| kind.rsplit('/').next() == Some(run::REMOTE)) =>
            {
                run::remote_answer(&args["configuration"]["options"])
            }
            (run::IMPLEMENTATION, "debug") => {
                let launch = self.launch(host, parse(args)?)?;
                Ok(run::debug_answer(launch, run::free_port()?))
            }
            ("jdk", "remoteOptions") => {
                let text = self.read(host, &catalog::majors_url())?;
                Ok(json!({
                    "vendors": catalog::vendors(),
                    "versions": catalog::parse_majors(&text)?,
                }))
            }
            ("jdk", "listRemote") => {
                let query: Query = if args.is_null() {
                    Query::default()
                } else {
                    parse(args)?
                };
                let url = catalog::packages_url(&query, &Machine::current());
                let text = self.read(host, &url)?;
                Ok(json!({ "packages": catalog::parse_packages(&text, query.lts_only)? }))
            }
            ("jdk", "resolve") => {
                let IdArgs { id } = parse(args)?;
                let text = self.read(host, &catalog::resolve_url(&id))?;
                Ok(
                    serde_json::to_value(catalog::parse_resolved(&id, &text)?).map_err(|e| {
                        Error::new("plugin.result.invalid").with("reason", e.to_string())
                    })?,
                )
            }
            ("jdk", "requirements") => {
                let ProjectArgs { project } = parse(args)?;
                Ok(json!({ "requirements": requirements::read(&project) }))
            }
            ("jdk", "verify") => {
                let DirArgs { dir } = parse(args)?;
                Ok(json!({ "toolchain": detect::verify(&dir)? }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        let answer = match (call.implementation.as_str(), call.method.as_str()) {
            (LAUNCHER, method @ ("produce" | "places")) => Ok(in_source(method, &call.args)),
            (LAUNCHER, "sdk") => {
                parse::<LauncherArgs>(call.args).and_then(|args| self.has_jdk(cx, &args.into()))
            }
            (LAUNCHER, "launch") => {
                parse::<LauncherArgs>(call.args).and_then(|args| self.launch(cx, args.into()))
            }
            (LAUNCHER, "debug") => parse::<LauncherArgs>(call.args).and_then(|args| {
                let launch = self.launch(cx, args.into())?;
                Ok(run::debug_answer(launch, run::free_port()?))
            }),
            (LAUNCHER, "module") => {
                parse::<LauncherArgs>(call.args).and_then(|args| Self::module(cx, args.into()))
            }
            (LAUNCHER, "threads") => self.threads(call.args),
            (LAUNCHER, "java") => {
                parse::<JavaArgs>(call.args).and_then(|args| self.java(args.at_least))
            }
            (LAUNCHER, "projectJava") => parse::<ProjectJavaArgs>(call.args).and_then(|args| {
                let jdk = self.jdk(cx, &args.project, args.level.as_deref())?;
                Ok(json!({ "java": jdk.executables.get("java") }))
            }),
            (LAUNCHER, "choices") => {
                parse::<ChoicesArgs>(call.args).and_then(|args| self.choices(cx, args))
            }
            (classes::IMPLEMENTATION, method @ ("remember" | "recompile")) => {
                self.classes(cx, method, call.args)
            }
            _ => Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)),
        };
        reply.send(answer);
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
