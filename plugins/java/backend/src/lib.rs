//! The Java plugin's code. It contributes the extension `java` (implementation `java`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text}`) answers what the editor shows of the file from its syntax tree
//! (see [`devforge_java_ide::analyze`]).
//!
//! Once the model of a file's project is made (see [`navigation`]), `analyze` also colors the
//! file's names by what they stand for: types, type parameters, fields, methods, parameters,
//! static members and what is deprecated.
//!
//! It also contributes `java` to `org.devlive.devforge.platform.formatter`, whose `format`
//! (`{path, version, text}`) answers the text laid out by the code style the user set in the
//! plugin's settings (`{text}`), or why it was not formatted (`{reason}`, a message key).
//!
//! Its implementation `stubs` of `org.devlive.devforge.platform.stubIndex` answers `index`
//! (`{path, text}`) with the keys of the Java stub indexes in the file (see
//! [`devforge_java_stubs::stub_keys`]).
//!
//! Its language service `java` (`org.devlive.devforge.platform.languageService`) answers
//! `definition`, `implementation`, `typeDefinition`, `hover` and `completion` from a model of
//! each open project (see [`navigation`]).
//!
//! It declares the extension point `org.devlive.devforge.java.augmentProvider` (see
//! [`augment`]): plugins that give classes members their text does not declare.
//!
//! Its service [`MODEL_SERVICE`] (implementation `model`) lets plugins that depend on it read
//! the project's sources: `annotated` (`{path, annotations, text?}`, `path` any in the project,
//! `annotations` binary names, `text` the editor's copy of the file at `path`) answers `{types}`, each type of the sources carrying one of the
//! annotations, directly or by a meta-annotation (see
//! [`devforge_java_ide::Project::annotated`]); `types` (`{path, names, text?}`) answers
//! `{types}`, the types of the sources with binary names among `names` (see
//! [`devforge_java_ide::Project::named`]); `extending` (`{path, classes, text?}`) answers
//! `{types}`, the types of the sources below one of `classes`, each with `as`, how it extends
//! them with their type arguments (see [`devforge_java_ide::Project::extending`]); `packages`
//! (`{path}`) answers `{packages}`, the names of all types of the sources by package (see
//! [`devforge_java_ide::Project::packages`]).
//!
//! Its implementation `inspector` of `org.devlive.devforge.platform.inspector` answers
//! `inspect` for `devforge-cli inspect` (see [`inspect`]).
//!
//! When a project opens, it mounts the shared index of the JDK in it, building it first when
//! the IDE has none (see [`jdk_index`]). Its contribution `jdk` to
//! `org.devlive.devforge.platform.sharedIndex` builds that bundle for `devforge-cli index
//! build` with `buildShared` (`{kind, input, dir, versions}`).

pub mod augment;
pub mod inspect;
pub mod jdk_index;
mod libraries;
pub mod navigation;
mod patterns;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use devforge_base::{Error, Result};
use devforge_java_format::JavaStyle;
use devforge_process_sdk::{Cx, Host, Indentation, Plugin, Reply, ServiceCall, UiCaller};
use serde_json::{Map, Value, json};

use navigation::Asked;

/// The settings of the code style, as the IDE keeps them.
const STYLE_KEYS: [&str; 5] = [
    "java.indentSize",
    "java.continuationIndentSize",
    "java.useTabs",
    "java.lineWidth",
    "java.keepBlankLines",
];

/// What tells the IDE that open files' structure is to be asked for again.
const STRUCTURE_REFRESH: &str = "structure/refresh";

/// What the IDE says when a project's model changes: `{project}`.
pub const WORKSPACE_CHANGED: &str = "platform.workspace.changed";

/// The service through which other plugins read the project's sources. Those that did are told
/// with a note (`{project}`, see [`Host::note_caller`]) when a project's model was made anew:
/// what they read may be different now.
pub const MODEL_SERVICE: &str = "devforge:java/model@1.0.0";

/// The Java plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct JavaPlugin {
    navigation: Arc<navigation::Navigation>,
    readers: Readers,
}

/// The plugins that read a model through [`MODEL_SERVICE`].
type Readers = Arc<Mutex<BTreeSet<String>>>;

/// A project's model and JDK, from the IDE.
#[derive(Clone)]
struct HostSources(Host);

impl navigation::Sources for HostSources {
    fn workspace(&self, root: &Path) -> Result<Value> {
        self.0.request("workspace/get", json!({ "project": root }))
    }

    fn jdk(&self, _root: &Path) -> Option<PathBuf> {
        jdk_index::jdk_home()
    }

    fn made(&self, _root: &Path) {
        // Open files are colored again, now by what their names stand for.
        let _ = self.0.notify(STRUCTURE_REFRESH, json!({}));
    }
}

/// [`HostSources`] for making a model anew, which the plugins that read the last one hear of.
struct ToldSources {
    host: HostSources,
    readers: Readers,
}

impl navigation::Sources for ToldSources {
    fn workspace(&self, root: &Path) -> Result<Value> {
        self.host.workspace(root)
    }

    fn jdk(&self, root: &Path) -> Option<PathBuf> {
        self.host.jdk(root)
    }

    fn made(&self, root: &Path) {
        self.host.made(root);
        let readers = self
            .readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for reader in readers {
            let _ = self.host.0.note_caller(&reader, json!({ "project": root }));
        }
    }
}

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    text: String,
}

#[derive(Debug, serde::Deserialize)]
struct IndexArgs {
    path: String,
    text: String,
}

impl JavaPlugin {
    fn told_sources(&self, host: &Host) -> Arc<ToldSources> {
        Arc::new(ToldSources {
            host: HostSources(host.clone()),
            readers: Arc::clone(&self.readers),
        })
    }

    /// Source files are augmented by the plugins extending the point, asked through `host`.
    fn augment_through(&self, host: &Host) {
        self.navigation.augment_with(|| {
            Arc::new(augment::HostAugmenter::new(host.clone())) as Arc<dyn navigation::Augmenter>
        });
    }
}

impl Plugin for JavaPlugin {
    /// The Java Patterns window.
    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        patterns::answer(cx.host(), caller, method, params)
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        self.augment_through(cx.host());
        if topic == devforge_process_sdk::PROJECT_OPENED {
            if let Some(project) = event["project"].as_str() {
                self.navigation
                    .opened(PathBuf::from(project), self.told_sources(cx.host()));
            }
            jdk_index::project_opened(cx.host(), event);
        } else if topic == WORKSPACE_CHANGED
            && let Some(project) = event["project"].as_str()
        {
            self.navigation
                .changed(Path::new(project), self.told_sources(cx.host()));
        }
    }

    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        self.augment_through(host.host());
        match (implementation, method) {
            ("java", "analyze") => {
                if args["wait"] == true {
                    let sources = HostSources(host.host().clone());
                    self.navigation.prepare(&args["path"], &sources)?;
                }
                analyze_in(args, &self.navigation)
            }
            ("java", "definition" | "implementation" | "typeDefinition" | "references") => {
                let asked = match method {
                    "definition" => Asked::Declaration,
                    "implementation" => Asked::Implementations,
                    "references" => Asked::Usages,
                    _ => Asked::TypeDeclaration,
                };
                self.navigation
                    .places(asked, args, &HostSources(host.host().clone()))
            }
            ("java", "typeHierarchy" | "callHierarchy") => self.navigation.hierarchy(
                method == "callHierarchy",
                args,
                &HostSources(host.host().clone()),
            ),
            ("java", "prepareRename") => self
                .navigation
                .prepare_rename(args, &HostSources(host.host().clone())),
            ("java", "rename") => self
                .navigation
                .rename(args, &HostSources(host.host().clone())),
            ("java", "prepareMove") => self
                .navigation
                .prepare_move(args, &HostSources(host.host().clone())),
            ("java", "move") => self
                .navigation
                .move_to(args, &HostSources(host.host().clone())),
            ("java", "moveFolder") => self
                .navigation
                .move_folder(args, &HostSources(host.host().clone())),
            ("java", "prepareExtract") => self
                .navigation
                .prepare_extract(args, &HostSources(host.host().clone())),
            ("java", "extract") => self
                .navigation
                .extract(args, &HostSources(host.host().clone())),
            ("java", "prepareInline") => self
                .navigation
                .prepare_inline(args, &HostSources(host.host().clone())),
            ("java", "inline") => self
                .navigation
                .inline(args, &HostSources(host.host().clone())),
            ("java", "prepareChangeSignature") => self
                .navigation
                .prepare_signature(args, &HostSources(host.host().clone())),
            ("java", "changeSignature") => self
                .navigation
                .change_signature(args, &HostSources(host.host().clone())),
            ("java", "prepareSafeDelete") => self
                .navigation
                .prepare_safe_delete(args, &HostSources(host.host().clone())),
            ("java", "safeDelete") => self
                .navigation
                .safe_delete(args, &HostSources(host.host().clone())),
            ("java", "prepareMoveMembers") => self
                .navigation
                .prepare_move_members(args, &HostSources(host.host().clone())),
            ("java", "moveMembers") => self
                .navigation
                .move_members(args, &HostSources(host.host().clone())),
            ("java", "quickFixes") => self
                .navigation
                .quick_fixes(args, &HostSources(host.host().clone())),
            ("java", "quickFix") => self
                .navigation
                .quick_fix(args, &HostSources(host.host().clone())),
            ("java", "hover") => self.navigation.hover(args),
            ("java", "completion") => self.navigation.complete(args),
            ("java", "signatureHelp") => self.navigation.signature_help(args),
            ("java", "inlayHints") => self.navigation.inlay_hints(args),
            ("java", "generateActions") => self.navigation.generate_actions(args),
            ("java", "generate") => self.navigation.generate(args),
            ("java", "templateContexts") => template_contexts(args),
            ("java", "format") => {
                let own = Indentation::of(&args);
                let mut style = style(&host.settings(&STYLE_KEYS)?);
                style.indent = own.size.unwrap_or(style.indent);
                style.use_tabs = own.tabs.unwrap_or(style.use_tabs);
                format(args, &style)
            }
            ("stubs", "index") => index(args),
            ("stubs", "buildShared") => jdk_index::build_shared(args),
            ("inspector", "inspect") => inspect::inspect(args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        self.augment_through(cx.host());
        let known = matches!(
            call.method.as_str(),
            "annotated" | "types" | "extending" | "packages"
        );
        if call.implementation != "model" || !known {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)));
            return;
        }
        self.readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(call.caller.plugin.clone());
        // Making the model takes long the first time; other calls go on meanwhile.
        let (navigation, sources) = (Arc::clone(&self.navigation), HostSources(cx.host().clone()));
        let spawned = std::thread::Builder::new()
            .name("java-model".into())
            .spawn(move || {
                reply.send(match call.method.as_str() {
                    "types" => navigation.types(call.args, &sources),
                    "extending" => navigation.extending(call.args, &sources),
                    "packages" => navigation.packages(call.args, &sources),
                    _ => navigation.annotated(call.args, &sources),
                })
            });
        if let Err(error) = spawned {
            eprintln!("devforge-java: the model could not be read: {error}");
        }
    }
}

/// `analyze` of the structure point: `{text}` (the rest of `{path, version, text}` is not
/// needed) to the structure of that Java source.
pub fn analyze(args: Value) -> Result<Value> {
    let AnalyzeArgs { text } = text_of(args)?;
    serde_json::to_value(devforge_java_ide::analyze(&text))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// `analyze` with the colors of names by what they stand for added, when the model of the
/// file's project is ready (`{path, version, text, injectors?}`), and the pieces of other
/// languages the injectors ask for (place `annotation`, see [`devforge_java_ide::injections`]).
pub fn analyze_in(args: Value, navigation: &navigation::Navigation) -> Result<Value> {
    #[derive(serde::Deserialize)]
    struct Args {
        path: Option<PathBuf>,
        text: String,
        /// Whether the problems of Java files are routed to this plugin.
        #[serde(default)]
        problems: bool,
        /// The pieces of other languages to mark (see the platform's `languageInjector`).
        #[serde(default)]
        injectors: Vec<devforge_java_ide::Injector>,
    }
    let Args {
        path,
        text,
        problems,
        injectors,
    } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    let mut structure = devforge_java_ide::analyze_with(&text, &injectors);
    if let Some(path) = path
        && let Some(project) = navigation.ready(&path)
    {
        let file = navigation.parse(path, text);
        structure
            .highlights
            .extend(project.semantic_highlights(&file));
        if problems {
            structure
                .diagnostics
                .extend(project.semantic_diagnostics(&file));
            structure
                .diagnostics
                .sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
        }
    }
    serde_json::to_value(structure)
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// `format` of the formatter point: `{text}` laid out by `style`, as `{text}`, or `{reason}`.
pub fn format(args: Value, style: &JavaStyle) -> Result<Value> {
    let AnalyzeArgs { text } = text_of(args)?;
    Ok(match devforge_java_format::format(&text, style) {
        Ok(text) => json!({ "text": text }),
        Err(declined) => json!({ "reason": declined.key() }),
    })
}

/// `templateContexts` of the live template point: `{text, offset}` (the rest of `{path,
/// version, text, offset}` is not needed; `offset` in bytes, where the abbreviation starts) to
/// the contexts there, or of the code from there to `end` when a template is to surround it. It reads the text alone, so it answers before the project's model.
pub fn template_contexts(args: Value) -> Result<Value> {
    #[derive(serde::Deserialize)]
    struct Args {
        text: String,
        offset: usize,
        #[serde(default)]
        end: Option<usize>,
    }
    let Args { text, offset, end } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    Ok(json!(match end {
        Some(end) => devforge_java_ide::surround_contexts(&text, offset, end),
        None => devforge_java_ide::template_contexts(&text, offset),
    }))
}

/// `index` of the stub index point: `{path, text}` to the keys of each Java stub index, with
/// the offsets of the declarations they find. The file's name names the class a file of bare
/// methods declares.
pub fn index(args: Value) -> Result<Value> {
    let IndexArgs { path, text } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    let stem = std::path::Path::new(&path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stub = devforge_java_stubs::parse_stub(&text, stem);
    serde_json::to_value(devforge_java_stubs::stub_keys(&stub))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// The code style the settings say, each value kept within its bounds; one missing or of the
/// wrong type is its default.
pub fn style(values: &Map<String, Value>) -> JavaStyle {
    let default = JavaStyle::default();
    let number = |key: &str, min: u64, max: u64, fallback: u64| {
        values
            .get(key)
            .and_then(Value::as_u64)
            .map_or(fallback, |value| value.clamp(min, max))
    };
    let small = |key: &str, min: u8, max: u8, fallback: u8| {
        u8::try_from(number(key, min.into(), max.into(), fallback.into())).unwrap_or(fallback)
    };
    JavaStyle {
        indent: small("java.indentSize", 1, 16, default.indent),
        continuation_indent: small(
            "java.continuationIndentSize",
            0,
            32,
            default.continuation_indent,
        ),
        use_tabs: values
            .get("java.useTabs")
            .and_then(Value::as_bool)
            .unwrap_or(default.use_tabs),
        line_width: u32::try_from(number("java.lineWidth", 40, 400, default.line_width.into()))
            .unwrap_or(default.line_width),
        keep_blank_lines: small("java.keepBlankLines", 0, 10, default.keep_blank_lines),
    }
}

fn text_of(args: Value) -> Result<AnalyzeArgs> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
