//! File templates: what New in the project view makes besides empty files and folders.
//!
//! A plugin contributes templates to [`FILE_TEMPLATE_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileTemplate"]]
//! id = "class"
//! text = "java.template.class"      # a message of the plugin: the entry under New
//! extension = "java"
//! body = "#if ($PACKAGE$)package $PACKAGE$;\n\n#end public class $NAME$ {\n    $END$\n}\n"
//! ```
//!
//! Instead of `extension`, `file` is the whole name: `Dockerfile` (made without asking for a
//! name), or `$NAME$.module.css`. `icon` is a built-in icon's name, and `group` a menu group
//! (`actionGroup`) to be in rather than New itself. With `append`, the lines a file of a fixed
//! name does not have yet are added when it is there already: rules of a `.gitignore`.
//!
//! The user's own templates are the setting [`CUSTOM`], `[{title, file, body}]`.
//!
//! Each template is an entry of the project view's New menu. The user gives a name (with
//! folders before it if they like: `util/Strings`); the file is `<name>.<extension>` and its
//! text the body with `$NAME$` (the name without folders or extension), `$PACKAGE$` (the
//! package of its folder: from the source roots of the project model and their package
//! prefixes, else the folders after a `java`, `kotlin`, `scala` or `groovy` folder; empty in
//! none), `$FOLDER$` (the name of its folder as code can use it), `$DATE$` (today, `YYYY-MM-DD`) and `$$` (a `$`) filled in. `$END$` is where the
//! cursor goes. `#if ($VAR$)…#end` keeps what is between only when the variable is not
//! empty.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use devforge_base::{Error, PluginId, Result};
use devforge_core::{ActionDef, MenuRegistry, Placement, WhenExpr};
use devforge_plugin_manifest::Manifest;
use devforge_workspace::Project;
use serde::Deserialize;
use serde_json::Value;

pub const FILE_TEMPLATE_POINT: &str = "org.devlive.devforge.platform.fileTemplate";
/// The command every template's entry runs; the entry's action id names the template.
pub const NEW_FROM_TEMPLATE: &str = "platform.files.newFromTemplate";
/// Folders after which source folders name packages, when the project has no model.
const SOURCE_FOLDERS: [&str; 4] = ["java", "kotlin", "scala", "groovy"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTemplate {
    /// `<plugin>.fileTemplate.<id>`: also the id of its entry under New.
    pub id: String,
    pub plugin: PluginId,
    /// A message of the plugin.
    pub text: String,
    /// The name of the file, with `$NAME$` where the name the user gives goes.
    pub file: String,
    /// Whether lines missing from the file are added when it is there.
    pub append: bool,
    pub icon: Option<String>,
    /// The menu group it is in.
    pub group: String,
    pub body: String,
}

impl FileTemplate {
    /// The parts of the file's name around the one the user gives; `None` when it is fixed.
    pub fn around_name(&self) -> Option<(&str, &str)> {
        self.file.split_once(NAME)
    }
}

const NAME: &str = "$NAME$";
/// The group with the templates of plugins, and the one with the user's own.
const NEW: &str = "ProjectView.Popup.New.Files";
const NEW_OWN: &str = "ProjectView.Popup.New.Own";
/// The setting with the user's own templates: `[{title, file, body}]`.
pub const CUSTOM: &str = "templates.files";
/// What the ids of the entries of the user's own templates start with.
const OWN: &str = "platform.fileTemplate.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    id: String,
    text: String,
    #[serde(default)]
    extension: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    append: bool,
    #[serde(default)]
    body: String,
}

#[derive(Debug, Deserialize)]
struct Own {
    title: String,
    file: String,
    #[serde(default)]
    body: String,
}

/// Whether `file` is one name, with at most one place for the user's.
fn is_file_name(file: &str) -> bool {
    !file.trim().is_empty()
        && !file.contains(['/', '\\'])
        && file != "."
        && file != ".."
        && !file.replacen(NAME, "", 1).contains('$')
}

/// A `fileTemplate` extension of `manifest`.
pub fn template_def(manifest: &Manifest, payload: &Value) -> Result<FileTemplate> {
    let plugin = manifest.id();
    let invalid = |reason: &str| {
        Error::new("plugin.extension.invalid")
            .with("plugin", plugin.as_str())
            .with("point", FILE_TEMPLATE_POINT)
            .with("reason", reason)
    };
    let payload: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(&e.to_string()))?;
    let file = match (&payload.extension, payload.file) {
        (Some(extension), None) => {
            let extension = extension.trim_start_matches('.');
            if extension.is_empty() || extension.contains(['/', '\\', '.']) {
                return Err(invalid("an extension without dots or slashes"));
            }
            format!("{NAME}.{extension}")
        }
        (None, Some(file)) if is_file_name(&file) => file,
        _ => return Err(invalid("an extension, or the name of a file")),
    };
    if payload.id.is_empty() || payload.id.contains(char::is_whitespace) {
        return Err(invalid("an id without spaces"));
    }
    if payload.append && file.contains(NAME) {
        return Err(invalid("append needs a fixed file name"));
    }
    Ok(FileTemplate {
        id: format!("{plugin}.fileTemplate.{}", payload.id),
        plugin: plugin.clone(),
        text: payload.text,
        file,
        append: payload.append,
        icon: payload.icon,
        group: payload.group.unwrap_or_else(|| NEW.to_string()),
        body: payload.body,
    })
}

/// The user's own templates, from the setting's `value`; what is not one is left out.
pub fn own_templates(value: &Value) -> Result<Vec<FileTemplate>> {
    let plugin = PluginId::parse(crate::i18n::PLATFORM)?;
    let own = value.as_array().into_iter().flatten().enumerate();
    Ok(own
        .filter_map(|(index, one)| Some((index, Own::deserialize(one).ok()?)))
        .filter(|(_, own)| is_file_name(&own.file) && !own.title.trim().is_empty())
        .map(|(index, own)| FileTemplate {
            id: format!("{OWN}{index}"),
            plugin: plugin.clone(),
            text: own.title,
            file: own.file,
            append: false,
            icon: Some("file".to_string()),
            group: NEW_OWN.to_string(),
            body: own.body,
        })
        .collect())
}

/// `text` with the lines of `added` it does not have yet, after an empty line.
pub fn with_lines(text: &str, added: &str) -> String {
    let have: std::collections::BTreeSet<&str> = text.lines().map(str::trim).collect();
    let missing: Vec<&str> = added
        .lines()
        .filter(|line| !line.trim().is_empty() && !have.contains(line.trim()))
        .collect();
    if missing.iter().all(|line| line.starts_with('#')) {
        return text.to_string();
    }
    let mut out = text.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&missing.join("\n"));
    out.push('\n');
    out
}

/// The entry of `template` under New in the project view.
pub fn action_of(template: &FileTemplate) -> Result<ActionDef> {
    Ok(ActionDef {
        id: template.id.clone(),
        plugin: template.plugin.clone(),
        command: NEW_FROM_TEMPLATE.to_string(),
        text: template.text.clone(),
        role: None,
        when: Some(WhenExpr::parse("window.kind == 'project' && item.path")?),
        keybinding: None,
        // With the file it makes, whose own icon shows where a set of icons has one.
        icon: Some(format!(
            "{}#{}",
            template.icon.as_deref().unwrap_or("file"),
            template.file
        )),
        placements: vec![Placement::parse(&template.group)?],
    })
}

#[derive(Debug, Default)]
pub struct FileTemplates {
    list: RwLock<Vec<FileTemplate>>,
}

impl FileTemplates {
    pub fn add(&self, template: FileTemplate) {
        let mut list = self.list.write().unwrap_or_else(|p| p.into_inner());
        list.retain(|t| t.id != template.id);
        list.push(template);
    }

    /// Takes the user's own templates from the setting's `value`, with their entries in `menus`.
    pub fn use_own(&self, value: &Value, menus: &MenuRegistry) -> Result<()> {
        let own = own_templates(value)?;
        let plugin = PluginId::parse(crate::i18n::PLATFORM)?;
        let actions = own.iter().map(action_of).collect::<Result<_>>()?;
        menus.replace_actions(&plugin, OWN, actions);
        let mut list = self.list.write().unwrap_or_else(|p| p.into_inner());
        list.retain(|template| !template.id.starts_with(OWN));
        list.extend(own);
        Ok(())
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.list
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|t| &t.plugin != plugin);
    }

    pub fn get(&self, id: &str) -> Option<FileTemplate> {
        self.list
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|t| t.id == id)
            .cloned()
    }
}

/// A template filled in: the text, and where the cursor goes (a byte offset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filled {
    pub text: String,
    pub cursor: usize,
}

/// `body` with `variables` filled in (see the module's documentation).
pub fn fill(body: &str, variables: &BTreeMap<&str, String>) -> Filled {
    // `#if ($VAR$)…#end` first.
    let mut kept = String::new();
    let mut rest = body;
    while let Some(start) = rest.find("#if ($") {
        kept.push_str(&rest[..start]);
        let after = &rest[start + "#if ($".len()..];
        let (Some(close), Some(end)) = (after.find("$)"), after.find("#end")) else {
            kept.push_str(&rest[start..]);
            rest = "";
            break;
        };
        if close > end {
            kept.push_str(&rest[start..start + "#if ($".len()]);
            rest = after;
            continue;
        }
        let name = &after[..close];
        let inside = &after[close + 2..end];
        if variables.get(name).is_some_and(|value| !value.is_empty()) {
            kept.push_str(inside);
        }
        rest = &after[end + "#end".len()..];
    }
    kept.push_str(rest);
    // Then `$VAR$`, `$END$` and `$$`.
    let mut text = String::new();
    let mut cursor = None;
    let mut rest = kept.as_str();
    while let Some(start) = rest.find('$') {
        text.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(stripped) = after.strip_prefix('$') {
            text.push('$');
            rest = stripped;
            continue;
        }
        match after.find('$') {
            Some(end)
                if after[..end]
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c == '_') =>
            {
                let name = &after[..end];
                if name == "END" {
                    cursor = Some(text.len());
                } else if let Some(value) = variables.get(name) {
                    text.push_str(value);
                } else {
                    text.push_str(&rest[start..start + end + 2]);
                }
                rest = &after[end + 1..];
            }
            _ => {
                text.push('$');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    let cursor = cursor.unwrap_or(text.len());
    Filled { text, cursor }
}

/// The package of `folder`: from the source roots of `project` (the deepest holding it, with
/// its package prefix), else the folders after the last `java`, `kotlin`, `scala` or `groovy`
/// folder; empty when neither applies.
pub fn package_of(folder: &Path, project: Option<&Project>) -> String {
    let join = |prefix: &str, rest: &Path| {
        let mut segments: Vec<String> = prefix
            .split('.')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        segments.extend(
            rest.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned()),
        );
        segments.join(".")
    };
    let roots = project.into_iter().flat_map(|project| {
        project.modules.values().flat_map(|module| {
            module.content_roots.iter().flat_map(|content| {
                content.source_roots.iter().filter_map(|root| {
                    root.path
                        .to_local()
                        .map(|path| (path, root.package_prefix.clone()))
                })
            })
        })
    });
    let deepest = roots
        .filter(|(path, _)| folder.starts_with(path))
        .max_by_key(|(path, _)| path.components().count());
    if let Some((root, prefix)) = deepest {
        return join(&prefix, folder.strip_prefix(&root).unwrap_or(Path::new("")));
    }
    let components: Vec<_> = folder.components().collect();
    let found = components
        .iter()
        .rposition(|c| SOURCE_FOLDERS.contains(&c.as_os_str().to_string_lossy().as_ref()));
    match found {
        Some(at) => {
            let rest: PathBuf = components[at + 1..].iter().collect();
            join("", &rest)
        }
        None => String::new(),
    }
}

/// Today as `YYYY-MM-DD` (UTC).
pub fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() / 86_400);
    let (year, month, day) = civil(i64::try_from(days).unwrap_or(0));
    format!("{year:04}-{month:02}-{day:02}")
}

/// The date `days` after 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
#[path = "file_templates_test.rs"]
mod tests;
