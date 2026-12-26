//! What a project file says that completion needs: the assemblies it uses, and the namespaces
//! known in all its files.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The namespaces `ImplicitUsings` brings.
const IMPLICIT: &[&str] = &[
    "System",
    "System.Collections.Generic",
    "System.IO",
    "System.Linq",
    "System.Net.Http",
    "System.Threading",
    "System.Threading.Tasks",
];
/// And those of a web project.
const IMPLICIT_WEB: &[&str] = &[
    "System.Net.Http.Json",
    "Microsoft.AspNetCore.Builder",
    "Microsoft.AspNetCore.Hosting",
    "Microsoft.AspNetCore.Http",
    "Microsoft.AspNetCore.Routing",
    "Microsoft.Extensions.Configuration",
    "Microsoft.Extensions.DependencyInjection",
    "Microsoft.Extensions.Hosting",
    "Microsoft.Extensions.Logging",
];

/// The project file of the file at `path`: that in the nearest folder up to `root`.
pub fn nearest(root: &Path, path: &Path) -> Option<PathBuf> {
    let folders = path.ancestors().skip(1);
    folders
        .take_while(|dir| dir.starts_with(root))
        .find_map(|dir| {
            let entries = std::fs::read_dir(dir).ok()?;
            let mut projects: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("csproj"))
                })
                .collect();
            projects.sort();
            projects.into_iter().next()
        })
}

/// The value of the property `name`, as the last place that says it.
fn property<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let (_, rest) = text.rsplit_once(&format!("<{name}>"))?;
    Some(rest.split('<').next()?.trim())
}

/// The namespaces the project file at `project` brings into all its files.
pub fn spaces(project: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(project).unwrap_or_default();
    let mut spaces: Vec<String> = Vec::new();
    let own = property(&text, "ImplicitUsings").map(str::to_string);
    // For all projects below a folder.
    let shared = || {
        project.ancestors().skip(1).find_map(|dir| {
            let text = std::fs::read_to_string(dir.join("Directory.Build.props")).ok()?;
            property(&text, "ImplicitUsings").map(str::to_string)
        })
    };
    let says = own.or_else(shared).unwrap_or_default();
    if says.eq_ignore_ascii_case("enable") || says.eq_ignore_ascii_case("true") {
        spaces.extend(IMPLICIT.iter().map(ToString::to_string));
        if text.contains("Microsoft.NET.Sdk.Web") {
            spaces.extend(IMPLICIT_WEB.iter().map(ToString::to_string));
        }
    }
    // `<Using Include="Xunit" />`.
    for part in text.split("<Using ").skip(1) {
        let tag = part.split('>').next().unwrap_or_default();
        let named = tag
            .split_once("Include=\"")
            .and_then(|(_, n)| n.split('"').next());
        spaces.extend(
            named
                .filter(|_| !tag.contains("Alias="))
                .map(str::to_string),
        );
    }
    spaces
}

/// The folders in `folder`, the newest version last.
fn versions(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = entries.map(|e| e.path()).filter(|p| p.is_dir()).collect();
    all.sort_by_key(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.trim_start_matches("net");
        let numbers = name
            .split(['.', '-'])
            .map(|n| n.parse::<u32>().unwrap_or(0));
        numbers.collect::<Vec<_>>()
    });
    all
}

fn libraries(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = entries
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        })
        .collect();
    all.sort();
    all
}

/// The assemblies of the framework `name` in the .NET at `root`.
fn framework(root: &Path, name: &str) -> Vec<PathBuf> {
    let described = versions(&root.join(format!("packs/{name}.Ref")));
    let described = described
        .last()
        .and_then(|pack| versions(&pack.join("ref")).pop());
    let brought = || versions(&root.join(format!("shared/{name}"))).pop();
    let folder = described.or_else(brought);
    folder.map(|folder| libraries(&folder)).unwrap_or_default()
}

/// The assemblies of the packages of the project file, as its last restore says.
fn packages(project: &Path) -> Option<Vec<PathBuf>> {
    let folder = project.parent()?;
    let text = std::fs::read_to_string(folder.join("obj/project.assets.json")).ok()?;
    let assets: Value = serde_json::from_str(&text).ok()?;
    let folders: Vec<&String> = assets["packageFolders"].as_object()?.keys().collect();
    let target = assets["targets"]
        .as_object()?
        .values()
        .next()?
        .as_object()?;
    let mut found = Vec::new();
    for (name, library) in target {
        let place = assets["libraries"][name]["path"].as_str();
        let Some(place) = place.filter(|_| library["type"] == "package") else {
            continue;
        };
        for file in library["compile"]
            .as_object()
            .into_iter()
            .flat_map(|c| c.keys())
        {
            let all = folders.iter().map(|f| Path::new(f).join(place).join(file));
            found.extend(all.filter(|path| path.is_file()).take(1));
        }
    }
    Some(found)
}

/// The assemblies the project file at `project` uses, with those of the .NET at `root`.
pub fn assemblies(root: &Path, project: Option<&Path>) -> Vec<PathBuf> {
    let mut all = framework(root, "Microsoft.NETCore.App");
    if let Some(project) = project {
        let text = std::fs::read_to_string(project).unwrap_or_default();
        if text.contains("Microsoft.NET.Sdk.Web") || text.contains("Microsoft.AspNetCore.App") {
            all.extend(framework(root, "Microsoft.AspNetCore.App"));
        }
        all.extend(packages(project).unwrap_or_default());
    }
    all.retain(|path| path.extension().is_some());
    all
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
