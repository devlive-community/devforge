//! The Java test plugin's code: the JUnit run configuration type (see [`launch`]).
//!
//! The platform asks `launch` (and `debug`) how to run a configuration: the plugin reads the
//! project model (see [`model`]), makes sure a JUnit Platform launcher of the project's version
//! is at hand (see [`launcher`]) and answers the `java` command running its runner
//! (`lib/junit-runner.jar`), which reports each test as it runs. `locate` finds where a test
//! the runner reported is written; `produce` makes the configuration of the test being
//! edited (see [`here`]).
//!
//! A second type runs JMH benchmarks; their results are kept and compared (see [`benchmarks`]).

pub mod benchmarks;
pub mod here;
pub mod launch;
pub mod launcher;
pub mod model;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::test_folder::{TestFolder, shared_start};
use devforge_process_sdk::{
    Component, Cx, DownloadRequest, Host, Plugin, Reply, ServiceCall, UiCaller,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::launch::{IMPLEMENTATION, LaunchArgs, Options};
use crate::launcher::Artifact;

/// The runner's jar in the package.
pub const RUNNER_JAR: &str = "lib/junit-runner.jar";

/// The Java test plugin as the IDE runs it.
#[derive(Debug, Clone, Default)]
pub struct TestPlugin {
    /// The plugin's package folder.
    dir: Option<PathBuf>,
    /// Its data folder, where downloaded launchers stay.
    data: Option<PathBuf>,
    /// The user's home, where builds keep their repositories.
    home: Option<PathBuf>,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

impl TestPlugin {
    pub fn new() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        Self::with_dirs(
            var("DEVFORGE_PLUGIN_DIR"),
            var("DEVFORGE_PLUGIN_DATA"),
            home,
        )
    }

    pub fn with_dirs(dir: Option<PathBuf>, data: Option<PathBuf>, home: Option<PathBuf>) -> Self {
        Self { dir, data, home }
    }

    fn model(host: &Host, project: &Path) -> Result<Value> {
        let info = host.request("workspace/get", json!({ "project": project }))?;
        let model = info["project"].clone();
        if model.is_null() {
            return Err(Error::new("java-test.no-model"));
        }
        Ok(model)
    }

    /// The class path of a run: the tests' own, then the launcher if they lack one, or all that
    /// runs JUnit 4 on the platform where they have JUnit 4 alone, then the runner.
    pub fn classpath(
        &self,
        host: Option<&Host>,
        mut classpath: Vec<PathBuf>,
    ) -> Result<Vec<PathBuf>> {
        if let Some(version) = launcher::platform_version(&classpath) {
            if !launcher::has_launcher(&classpath) {
                classpath.push(self.jar(host, launcher::LAUNCHER_JAR, &version)?);
            }
        } else if let Some(junit) = launcher::junit4_version(&classpath) {
            if !launcher::runs_on_vintage(&junit) {
                return Err(Error::new("java-test.junit-too-old").with("version", junit));
            }
            for (artifact, version) in launcher::VINTAGE {
                classpath.push(self.jar(host, artifact, version)?);
            }
        } else {
            // Without a single library the build tool has not resolved them (yet).
            let jar = |path: &PathBuf| path.extension().is_some_and(|e| e == "jar");
            return Err(Error::new(if classpath.iter().any(jar) {
                "java-test.no-junit-platform"
            } else {
                "java-test.no-libraries"
            }));
        }
        let runner = self
            .dir
            .as_deref()
            .map(|dir| dir.join(RUNNER_JAR))
            .filter(|jar| jar.is_file())
            .ok_or_else(|| Error::new("java-test.runner-missing"))?;
        classpath.push(runner);
        Ok(classpath)
    }

    /// The jar of `version`: on this machine, else downloaded.
    fn jar(&self, host: Option<&Host>, artifact: Artifact, version: &str) -> Result<PathBuf> {
        if !launcher::plain(version) {
            return Err(Error::new("java-test.launcher-version").with("version", version));
        }
        let home = self.home.clone().unwrap_or_default();
        let maven = launcher::maven_repository(&home);
        let data = self.data.as_deref();
        if let Some(found) = launcher::local_jar(artifact, version, &maven, &home, data) {
            return Ok(found);
        }
        let host = host.ok_or_else(|| {
            Error::new("java-test.launcher-missing")
                .with("version", version)
                .with("artifact", artifact.name)
        })?;
        let url = launcher::url(artifact, version);
        let digest = host.fetch(&format!("{url}.sha256"), Some(1024))?;
        if digest.status != 200 {
            return Err(Error::new("java-test.launcher-missing")
                .with("version", version)
                .with("artifact", artifact.name));
        }
        // The parts running JUnit 4 come together, and are asked about once.
        let mut urls = vec![url.clone()];
        if launcher::VINTAGE.contains(&(artifact, version)) {
            urls = launcher::VINTAGE
                .iter()
                .map(|(artifact, version)| launcher::url(*artifact, version))
                .collect();
        }
        let done = host.download(&DownloadRequest {
            url,
            path: launcher::downloaded(artifact, version),
            checksum: Some(
                json!({ "algorithm": "sha256", "value": launcher::parse_sha256(&digest.text)? }),
            ),
            component: Some(Component {
                name: "JUnit Platform".into(),
                version: Some(version.into()),
                license: Some("EPL-2.0".into()),
                why: Some("download.launcher".into()),
                urls,
                wanted: true,
                ..Component::default()
            }),
            ..DownloadRequest::default()
        })?;
        Ok(PathBuf::from(done.path))
    }

    /// The `java` to run `module` of the project with: the configuration's JDK, else the one a
    /// program of the project runs with, else this machine's.
    fn java(host: &Host, options: &Options, project: &Path, module: &Value) -> Result<PathBuf> {
        if options.jdk.trim().is_empty() {
            let level = &module["properties"]["java"]["languageLevel"];
            let args = json!({ "project": project, "level": level.as_str() });
            let answer = host.call_service(JVM, "projectJava", args, ASK_TIMEOUT);
            if let Some(java) = answer.ok().as_ref().and_then(|a| a["java"].as_str()) {
                return Ok(PathBuf::from(java));
            }
        }
        let java_home = std::env::var_os("JAVA_HOME").map(PathBuf::from);
        launch::java(options, java_home.as_deref())
    }

    /// Fails when there is no JDK to run a configuration with.
    fn has_jdk(host: &Host, args: &LaunchArgs) -> Result<Value> {
        let options = &args.configuration.options;
        if !options.jdk.trim().is_empty() {
            return launch::java(options, None).map(|_| Value::Null);
        }
        let model = Self::model(host, &args.project).unwrap_or_default();
        let module = model::module_of(
            &model,
            &options.module,
            &options.class_name,
            &options.package_name,
        );
        let module = module.map(|name| model["modules"][&name].clone());
        let level = module.unwrap_or_default()["properties"]["java"]["languageLevel"].clone();
        let asked = json!({ "project": args.project, "level": level });
        host.call_service(JVM, "projectJava", asked, ASK_TIMEOUT)
            .map(|_| Value::Null)
    }

    /// How to run a configuration.
    fn launch(&self, host: &Host, args: LaunchArgs) -> Result<Value> {
        let options = args.configuration.options;
        let model = Self::model(host, &args.project)?;
        let module = model::module_of(
            &model,
            &options.module,
            &options.class_name,
            &options.package_name,
        )?;
        let tests = model::test_classpath(&model, &module)?;
        let classes = model::test_classes(&model, &module)?;
        let classpath = self.classpath(Some(host), tests)?;
        let runner = launch::runner_args(&options, &args.tests, &classes)?;
        let java = Self::java(host, &options, &args.project, &model["modules"][&module])?;
        launch::answer(&options, &java, &classpath, runner)
    }

    /// How to run benchmarks; `debug` runs them in the JVM that is debugged.
    fn launch_benchmarks(&self, host: &Host, args: LaunchArgs, debug: bool) -> Result<Value> {
        let options = args.configuration.options;
        let class = options.class_name.trim();
        if class.is_empty() {
            return Err(Error::new("java-test.no-benchmark-class"));
        }
        let model = Self::model(host, &args.project)?;
        let (module, tests) = model::benchmark_module(&model, &options.module, class)?;
        let classpath = model::benchmark_classpath(&model, &module, tests)?;
        benchmarks::check(&classpath)?;
        let folder = benchmarks::folder(self.data.as_deref(), &args.project)?;
        let result = benchmarks::next_file(&folder)?;
        let java = Self::java(host, &options, &args.project, &model["modules"][&module])?;
        let arguments = benchmarks::arguments(&options, &result, debug);
        launch::command(&options, &java, &classpath, benchmarks::MAIN, arguments)
    }

    /// The module a configuration tests, for the platform to build before it runs.
    fn module(host: &Host, args: LaunchArgs) -> Result<Value> {
        let options = args.configuration.options;
        let model = Self::model(host, &args.project)?;
        let name = model::module_of(
            &model,
            &options.module,
            &options.class_name,
            &options.package_name,
        )?;
        Ok(json!({ "module": model["modules"][&name], "tests": true }))
    }

    /// The configuration of the tests in a folder: those of the package its sources share, or of
    /// the module when they share none.
    fn folder(host: &Host, folder: &TestFolder) -> Result<Option<Value>> {
        let classes = here::classes_in(folder);
        let Some(package) = shared_start(classes.iter().map(|(_, p)| p.as_str()), ".") else {
            return Ok(None);
        };
        let model = Self::model(host, &folder.project)?;
        let mut modules = BTreeSet::new();
        for (class, _) in &classes {
            modules.insert(model::module_of(&model, "", class, "")?);
        }
        let mut modules = modules.into_iter();
        let (Some(module), None, Some(name)) = (modules.next(), modules.next(), folder.name())
        else {
            return Ok(None);
        };
        let options = if package.is_empty() {
            json!({ "scope": "module", "module": module })
        } else {
            json!({ "scope": "package", "packageName": package, "module": module })
        };
        Ok(Some(json!({ "name": name, "options": options })))
    }

    /// Where the test at `location` is written.
    fn locate(host: &Host, args: &Value) -> Result<Value> {
        let project = args["project"]
            .as_str()
            .ok_or_else(|| Error::new("plugin.params.invalid").with("reason", "no project"))?;
        let model = Self::model(host, Path::new(project))?;
        let (path, line) = model::locate(&model, &args["location"])
            .ok_or_else(|| Error::new("java-test.source-not-found"))?;
        Ok(json!({ "path": path, "line": line }))
    }
}

/// The JVM plugin's service, which asks a running JVM what its threads do.
const JVM: &str = "devforge:jvm/launcher@1.0.0";
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// What a plugin of another language asks of the service: a configuration's options as they are.
fn asked(args: &Value) -> Value {
    json!({
        "project": args["project"],
        "configuration": { "options": args["options"] },
        "tests": args["tests"].as_array().cloned().unwrap_or_default(),
    })
}

impl Plugin for TestPlugin {
    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        let answer = match (call.implementation.as_str(), call.method.as_str()) {
            (IMPLEMENTATION, method @ ("launch" | "debug" | "module" | "sdk")) => {
                self.call_extension(cx, IMPLEMENTATION, method, asked(&call.args))
            }
            _ => Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)),
        };
        reply.send(answer);
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        let project = caller
            .project
            .as_deref()
            .ok_or_else(|| Error::new("java-test.no-model"))?;
        match method {
            "benchmarks" => {
                let folder = benchmarks::folder(self.data.as_deref(), project)?;
                benchmarks::view(&folder, params["run"].as_str())
            }
            "locate" => {
                let model = Self::model(cx.host(), project)?;
                let name = params["benchmark"].as_str().unwrap_or_default();
                let (path, line) = benchmarks::locate(&model, name)
                    .ok_or_else(|| Error::new("java-test.source-not-found"))?;
                Ok(json!({ "path": path, "line": line }))
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }

    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (IMPLEMENTATION | benchmarks::IMPLEMENTATION, "sdk") => {
                Self::has_jdk(host, &parse(args)?)
            }
            (IMPLEMENTATION, "launch") => self.launch(host, parse(args)?),
            (IMPLEMENTATION, "debug") => {
                let launch = self.launch(host, parse(args)?)?;
                Ok(launch::debug_answer(launch, launch::free_port()?))
            }
            (IMPLEMENTATION, "module") => Self::module(host, parse(args)?),
            (IMPLEMENTATION, "threads") => host.call_service(JVM, "threads", args, ASK_TIMEOUT),
            (IMPLEMENTATION, "folder") => {
                Ok(Self::folder(host, &parse(args)?)?.unwrap_or(Value::Null))
            }
            (IMPLEMENTATION, "locate") => Self::locate(host, &args),
            (benchmarks::IMPLEMENTATION, "launch") => {
                self.launch_benchmarks(host, parse(args)?, false)
            }
            (benchmarks::IMPLEMENTATION, "debug") => {
                let launch = self.launch_benchmarks(host, parse(args)?, true)?;
                Ok(launch::debug_answer(launch, launch::free_port()?))
            }
            (benchmarks::IMPLEMENTATION, "module") => {
                let args: LaunchArgs = parse(args)?;
                let options = args.configuration.options;
                let model = Self::model(host, &args.project)?;
                let class = options.class_name.trim();
                let (name, tests) = model::benchmark_module(&model, &options.module, class)?;
                Ok(json!({ "module": model["modules"][&name], "tests": tests }))
            }
            (benchmarks::IMPLEMENTATION, "threads") => {
                host.call_service(JVM, "threads", args, ASK_TIMEOUT)
            }
            (IMPLEMENTATION | benchmarks::IMPLEMENTATION, "produce") => {
                let path = args["path"].as_str().unwrap_or_default();
                let text = args["text"].as_str().unwrap_or_default();
                let line = args["line"]
                    .as_u64()
                    .and_then(|l| usize::try_from(l).ok())
                    .unwrap_or(0);
                let produce = if implementation == IMPLEMENTATION {
                    here::produce
                } else {
                    here::produce_benchmark
                };
                Ok(produce(Path::new(path), text, line).unwrap_or(Value::Null))
            }
            (IMPLEMENTATION | benchmarks::IMPLEMENTATION, "places") => {
                let path = args["path"].as_str().unwrap_or_default();
                let text = args["text"].as_str().unwrap_or_default();
                let places = if implementation == IMPLEMENTATION {
                    here::places
                } else {
                    here::benchmark_places
                };
                Ok(json!({ "places": places(Path::new(path), text) }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
