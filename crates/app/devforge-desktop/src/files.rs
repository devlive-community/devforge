//! What the project view does to files: make, rename, move and trash them, and show them in
//! the system's file manager.
//!
//! Every path must lie inside the project of the window asking, and names are single file
//! names (a new file's may have folders before it: `a/b/C.java`). Open documents follow their
//! files when renamed or moved; files whose documents have unsaved changes are neither trashed
//! nor copied.
//!
//! Routes: `files/create {parent, name, kind}` → `{path}`; `files/createFromTemplate {parent,
//! name, template}` → `{path, line, column}` (see [`crate::file_templates`]); `files/rename {path, name}` →
//! `{path}`; `files/move {paths, folder}` → `{paths}`; `files/copy {paths, folder}` → `{paths}`, a
//! copy getting a name of its own where its name is taken; `files/trash {paths}`;
//! `files/reveal {path}`; `files/image {path}` → `{type, data}` (base64), a picture of the
//! project for a page to show; `files/savePicture {document, name, data}` → `{path}`, a picture
//! put into a document: saved in a folder beside it, `path` relative to the document.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::documents::{Documents, requested_path};
use crate::file_templates::{FileTemplates, fill, package_of, today, with_lines};
use crate::languages::Languages;
use crate::projects::Projects;
use crate::sessions::{from_value, to_value};
use crate::workspace::Workspaces;

/// Characters no name may have, on any system the project may be opened on.
const FORBIDDEN: &[char] = &['<', '>', ':', '"', '|', '?', '*', '\0', '\\'];

/// The largest picture a page is given.
pub const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// Where the pictures of a document are looked for beside it; the first is made for them.
const PICTURE_FOLDERS: [&str; 5] = ["images", "image", "img", "assets", "pictures"];

/// The media type of the picture at `path`; `None` when its name is no picture's.
pub fn picture_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    File,
    Dir,
}

#[derive(Debug)]
pub struct Files {
    projects: Arc<Projects>,
    documents: Arc<Documents>,
    templates: Arc<FileTemplates>,
    workspaces: Arc<Workspaces>,
    languages: Arc<Languages>,
}

/// A file made from a template, and where its cursor goes: a zero-based line and a UTF-16
/// column.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Made {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
}

fn io(code: &'static str, path: &Path, error: &std::io::Error) -> Error {
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// `name` as the path segments it names: one, or with `nested` several separated by `/`.
fn segments(name: &str, nested: bool) -> Result<Vec<&str>> {
    let invalid = || Error::new("file.name-invalid").with("name", name);
    let parts: Vec<&str> = name.split('/').collect();
    let bad = |part: &&str| {
        part.is_empty()
            || *part == "."
            || *part == ".."
            || part.trim() != *part
            || part.contains(FORBIDDEN)
            || part.chars().any(char::is_control)
    };
    if parts.iter().any(bad) || (!nested && parts.len() > 1) {
        return Err(invalid());
    }
    Ok(parts)
}

impl Files {
    pub fn new(
        projects: Arc<Projects>,
        documents: Arc<Documents>,
        templates: Arc<FileTemplates>,
        workspaces: Arc<Workspaces>,
        languages: Arc<Languages>,
    ) -> Self {
        Self {
            projects,
            documents,
            templates,
            workspaces,
            languages,
        }
    }

    /// The project folder of `window`.
    fn root(&self, window: &str) -> Result<PathBuf> {
        let root = self
            .projects
            .shell()
            .project_of(window)
            .ok_or_else(|| Error::new("files.no-project"))?;
        devforge_base::path::canonical(&root).map_err(|e| io("file.not-found", &root, &e))
    }

    /// `path`, which must exist inside `window`'s project.
    fn inside(&self, window: &str, path: &Path) -> Result<(PathBuf, PathBuf)> {
        let root = self.root(window)?;
        let path =
            devforge_base::path::canonical(path).map_err(|e| io("file.not-found", path, &e))?;
        if !path.starts_with(&root) || path.components().any(|c| c == Component::ParentDir) {
            return Err(
                Error::new("files.outside-project").with("path", path.display().to_string())
            );
        }
        Ok((root, path))
    }

    /// Makes a file or folder `name` in folder `parent`, with any folders `name` has before it.
    pub fn create(&self, window: &str, parent: &Path, name: &str, kind: Kind) -> Result<PathBuf> {
        let (_, parent) = self.inside(window, parent)?;
        if !parent.is_dir() {
            return Err(Error::new("file.not-a-folder").with("path", parent.display().to_string()));
        }
        let path = segments(name, true)?
            .iter()
            .fold(parent, |path, segment| path.join(segment));
        if path.exists() {
            return Err(Error::new("file.exists").with("path", path.display().to_string()));
        }
        match kind {
            Kind::Dir => {
                fs::create_dir_all(&path).map_err(|e| io("file.create-failed", &path, &e))?
            }
            Kind::File => {
                if let Some(folder) = path.parent() {
                    fs::create_dir_all(folder).map_err(|e| io("file.create-failed", folder, &e))?;
                }
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| io("file.create-failed", &path, &e))?;
            }
        }
        Ok(path)
    }

    /// Makes a file from the template `template` in folder `parent`: `name` names it, with
    /// folders before it if wanted; the template's extension is added unless `name` has it.
    pub fn create_from_template(
        &self,
        window: &str,
        parent: &Path,
        name: &str,
        template: &str,
    ) -> Result<Made> {
        let template = self
            .templates
            .get(template)
            .ok_or_else(|| Error::new("files.template-unknown").with("template", template))?;
        let (file, stem) = match template.around_name() {
            // The user may give the whole name of the file.
            Some((before, after)) => {
                let (folders, last) = name.rsplit_once('/').map_or(("", name), |(f, l)| (f, l));
                let stem = last.strip_suffix(after).unwrap_or(last);
                let stem = stem.strip_prefix(before).unwrap_or(stem);
                let slash = if folders.is_empty() { "" } else { "/" };
                (
                    format!("{folders}{slash}{before}{stem}{after}"),
                    stem.to_string(),
                )
            }
            None => {
                let stem = Path::new(&template.file).file_stem().unwrap_or_default();
                let stem = stem.to_string_lossy().into_owned();
                (template.file.clone(), stem)
            }
        };
        if stem.is_empty() {
            return Err(Error::new("file.name-invalid").with("name", name));
        }
        let (root, parent) = self.inside(window, parent)?;
        let path = segments(&file, true)?
            .iter()
            .fold(parent, |path, segment| path.join(segment));
        let folder = path.parent().unwrap_or(&root).to_path_buf();
        let project = self.workspaces.get(&root).map(|info| info.project);
        let variables = BTreeMap::from([
            ("NAME", stem),
            (
                "PACKAGE",
                package_of(
                    &folder,
                    project.as_deref(),
                    &self.languages.source_folders(),
                ),
            ),
            ("DATE", today()),
            ("FOLDER", identifier(&folder)),
        ]);
        let filled = fill(&template.body, &variables);
        if template.append && path.is_file() {
            // What is typed in the editor counts too, and is not to be lost.
            if let Some((id, _, true)) = self.documents.open_state(&path) {
                self.documents.save(id)?;
            }
            let text = fs::read_to_string(&path).map_err(|e| io("file.unreadable", &path, &e))?;
            let text = with_lines(&text, &filled.text);
            fs::write(&path, &text).map_err(|e| io("file.create-failed", &path, &e))?;
            self.documents.written(&path);
            let line = text.matches('\n').count();
            return Ok(Made {
                path,
                line,
                column: 0,
            });
        }
        let made = self.create(window, &root, &relative(&root, &path), Kind::File)?;
        fs::write(&made, &filled.text).map_err(|e| io("file.create-failed", &made, &e))?;
        let before = &filled.text[..filled.cursor];
        let line = before.matches('\n').count();
        let column = before
            .rsplit('\n')
            .next()
            .map_or(0, |last| last.encode_utf16().count());
        Ok(Made {
            path: made,
            line,
            column,
        })
    }

    /// Gives the file or folder at `path` the name `name`, in the same folder.
    pub fn rename(&self, window: &str, path: &Path, name: &str) -> Result<PathBuf> {
        segments(name, false)?;
        let (root, path) = self.inside(window, path)?;
        if path == root {
            return Err(Error::new("files.project-root"));
        }
        let folder = path
            .parent()
            .ok_or_else(|| Error::new("files.project-root"))?;
        let to = folder.join(name);
        self.relocate(&path, &to)?;
        Ok(to)
    }

    /// Moves each of `paths` into the folder `folder`, keeping its name.
    pub fn move_to(&self, window: &str, paths: &[PathBuf], folder: &Path) -> Result<Vec<PathBuf>> {
        let (root, folder) = self.inside(window, folder)?;
        if !folder.is_dir() {
            return Err(Error::new("file.not-a-folder").with("path", folder.display().to_string()));
        }
        let mut moved = Vec::new();
        for path in paths {
            let (_, path) = self.inside(window, path)?;
            if path == root {
                return Err(Error::new("files.project-root"));
            }
            if folder.starts_with(&path) {
                return Err(
                    Error::new("files.into-itself").with("path", path.display().to_string())
                );
            }
            let name = path
                .file_name()
                .ok_or_else(|| Error::new("files.project-root"))?;
            let to = folder.join(name);
            if to == path {
                continue;
            }
            self.relocate(&path, &to)?;
            moved.push(to);
        }
        Ok(moved)
    }

    /// Copies each of `paths` into the folder `folder`; one whose name is taken there gets a
    /// name of its own (`a-copy.txt`).
    pub fn copy_to(&self, window: &str, paths: &[PathBuf], folder: &Path) -> Result<Vec<PathBuf>> {
        let (root, folder) = self.inside(window, folder)?;
        if !folder.is_dir() {
            return Err(Error::new("file.not-a-folder").with("path", folder.display().to_string()));
        }
        // All are checked first, so that nothing is copied when one cannot be.
        let mut checked = Vec::new();
        for path in paths {
            let (_, path) = self.inside(window, path)?;
            if path == root {
                return Err(Error::new("files.project-root"));
            }
            if folder.starts_with(&path) {
                return Err(
                    Error::new("files.into-itself").with("path", path.display().to_string())
                );
            }
            if let Some((file, _)) = self.open_under(&path).into_iter().find(|(_, dirty)| *dirty) {
                return Err(Error::new("files.unsaved").with("path", file.display().to_string()));
            }
            checked.push(path);
        }
        let mut copied = Vec::new();
        for path in checked {
            let to = free_name(&folder, &path)?;
            if let Err(error) = copy_tree(&path, &to) {
                // `to` was made just now, so what is there is an unfinished copy.
                let _ = if to.is_dir() {
                    fs::remove_dir_all(&to)
                } else {
                    fs::remove_file(&to)
                };
                return Err(io("file.copy-failed", &path, &error));
            }
            copied.push(to);
        }
        Ok(copied)
    }

    /// Moves `from` to `to` on disk, the open documents of its files following.
    fn relocate(&self, from: &Path, to: &Path) -> Result<()> {
        if to.exists() && !same_file_differently_cased(from, to) {
            return Err(Error::new("file.exists").with("path", to.display().to_string()));
        }
        let following = self.open_under(from);
        fs::rename(from, to).map_err(|e| io("file.move-failed", from, &e))?;
        // Before its editors open it where it is now.
        self.documents.file_moved(from, to);
        for (old, _) in following {
            let new = match old.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.to_path_buf(),
            };
            self.documents.moved(&old, &new)?;
        }
        Ok(())
    }

    /// The open documents of `path` and of the files under it: their paths and whether they
    /// have unsaved changes.
    fn open_under(&self, path: &Path) -> Vec<(PathBuf, bool)> {
        self.documents
            .open_documents()
            .into_iter()
            .filter_map(|document| {
                let file = devforge_base::path::canonical(Path::new(&document.path)).ok()?;
                file.starts_with(path).then_some((file, document.dirty))
            })
            .collect()
    }

    /// Moves `paths` to the system's trash. Refused when a document of one of their files has
    /// unsaved changes; the windows hear `document/deleted` for the others.
    pub fn trash(&self, window: &str, paths: &[PathBuf]) -> Result<()> {
        let mut checked = Vec::new();
        for path in paths {
            let (root, path) = self.inside(window, path)?;
            if path == root {
                return Err(Error::new("files.project-root"));
            }
            if let Some((file, _)) = self.open_under(&path).into_iter().find(|(_, dirty)| *dirty) {
                return Err(Error::new("files.unsaved").with("path", file.display().to_string()));
            }
            checked.push(path);
        }
        let open: Vec<PathBuf> = checked
            .iter()
            .flat_map(|path| self.open_under(path))
            .map(|(file, _)| file)
            .collect();
        self.documents.files_deleting(&checked);
        self.projects.shell().trash(&checked)?;
        for file in open {
            self.documents.deleted(&file);
        }
        Ok(())
    }

    /// The picture at `path`: its media type and what it holds.
    pub fn image(&self, window: &str, path: &Path) -> Result<(&'static str, Vec<u8>)> {
        let unknown = || Error::new("files.not-an-image").with("path", path.display().to_string());
        let media = picture_type(path).ok_or_else(unknown)?;
        let packed = path.to_str().filter(|text| text.starts_with("jar://"));
        let packed = packed.map(requested_path).transpose()?;
        // Where it is on disk.
        let disk = match &packed {
            Some(entry) => Path::new(entry.path()),
            None => path,
        };
        // A document names the picture: one naming a network share must not have it asked,
        // unless the project itself is on one.
        let shared = |p: &Path| {
            let text = p.to_string_lossy();
            text.starts_with("//") || text.starts_with("\\\\")
        };
        if shared(disk) && !shared(&self.root(window)?) {
            return Err(
                Error::new("files.outside-project").with("path", path.display().to_string())
            );
        }
        if let Some(entry) = packed {
            let bytes = self.documents.bytes().in_archive(&entry)?;
            if bytes.len() as u64 > MAX_IMAGE_BYTES {
                return Err(unknown());
            }
            return Ok((media, bytes.to_vec()));
        }
        let (_, file) = self.inside(window, path)?;
        let size = fs::metadata(&file)
            .map_err(|e| io("file.not-found", &file, &e))?
            .len();
        if size > MAX_IMAGE_BYTES {
            return Err(unknown());
        }
        let bytes = fs::read(&file).map_err(|e| io("file.not-found", &file, &e))?;
        Ok((media, bytes))
    }

    /// Saves the picture `bytes` for `document`, in the folder beside it that has pictures
    /// already, or in `images`. It is called `name`, or after the document when that says
    /// nothing. Returns its path from the document's folder.
    pub fn save_picture(
        &self,
        window: &str,
        document: &Path,
        name: &str,
        bytes: &[u8],
    ) -> Result<String> {
        let invalid =
            || Error::new("files.picture-invalid").with("limit", MAX_IMAGE_BYTES / (1024 * 1024));
        let (root, document) = self.inside(window, document)?;
        let too_large = u64::try_from(bytes.len()).is_ok_and(|size| size > MAX_IMAGE_BYTES);
        if picture_type(Path::new(name)).is_none() || bytes.is_empty() || too_large {
            return Err(invalid());
        }
        let beside = document.parent().unwrap_or(&root).to_path_buf();
        let kept = PICTURE_FOLDERS
            .iter()
            .map(|folder| beside.join(folder))
            .find(|folder| folder.is_dir());
        let folder = kept.unwrap_or_else(|| beside.join(PICTURE_FOLDERS[0]));
        // A folder that is a link may lead out of the project.
        if folder.exists() {
            self.inside(window, &folder)?;
        }
        fs::create_dir_all(&folder).map_err(|e| io("file.create-failed", &folder, &e))?;
        let (stem, extension) = name.rsplit_once('.').ok_or_else(invalid)?;
        // What browsers call a picture that was never a file.
        let stem = if stem == "image" {
            document
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            stem.to_string()
        };
        let mut number = 1;
        let path = loop {
            let name = match number {
                1 => format!("{stem}.{extension}"),
                n => format!("{stem}-{n}.{extension}"),
            };
            let name = segments(&name, false)?.concat();
            let path = folder.join(name);
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    file.write_all(bytes)
                        .map_err(|e| io("file.create-failed", &path, &e))?;
                    break path;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(e) => return Err(io("file.create-failed", &path, &e)),
            }
        };
        Ok(relative(&beside, &path))
    }

    /// Shows `path` in the system's file manager.
    pub fn reveal(&self, window: &str, path: &Path) -> Result<()> {
        let (_, path) = self.inside(window, path)?;
        self.projects.shell().reveal(&path)
    }

    /// Opens the file at `path` with the system's program for it. One that would run is refused
    /// with `file.runs`.
    pub fn open_outside(&self, window: &str, path: &Path) -> Result<()> {
        let (_, path) = self.inside(window, path)?;
        if crate::file_types::runs(&path) {
            return Err(Error::new("file.runs").with("path", path.display().to_string()));
        }
        self.projects.shell().open_file(&path)
    }

    /// Adds the `files/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        #[derive(Deserialize)]
        struct CreateParams {
            parent: PathBuf,
            name: String,
            kind: Kind,
        }
        #[derive(Deserialize)]
        struct RenameParams {
            path: PathBuf,
            name: String,
        }
        #[derive(Deserialize)]
        struct MoveParams {
            paths: Vec<PathBuf>,
            folder: PathBuf,
        }
        #[derive(Deserialize)]
        struct PathsParams {
            paths: Vec<PathBuf>,
        }
        #[derive(Deserialize)]
        struct PathParams {
            path: PathBuf,
        }
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/create", move |params, _context| {
            let params: CreateParams = from_value(params)?;
            let path = this.create(&label, &params.parent, &params.name, params.kind)?;
            Ok(json!({ "path": path }))
        })?;
        #[derive(Deserialize)]
        struct TemplateParams {
            parent: PathBuf,
            name: String,
            template: String,
        }
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/createFromTemplate", move |params, _context| {
            let params: TemplateParams = from_value(params)?;
            to_value(&this.create_from_template(
                &label,
                &params.parent,
                &params.name,
                &params.template,
            )?)
        })?;
        let this = Arc::clone(self);
        router.request("files/template", move |params, _context| {
            #[derive(Deserialize)]
            struct Params {
                template: String,
            }
            let Params { template } = from_value(params)?;
            let found = this.templates.get(&template);
            let found = found
                .ok_or_else(|| Error::new("files.template-unknown").with("template", template))?;
            // The name the file always has: none is asked for.
            let fixed = found.around_name().is_none().then_some(&found.file);
            Ok(json!({ "file": found.file, "fixed": fixed }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/rename", move |params, _context| {
            let params: RenameParams = from_value(params)?;
            let path = this.rename(&label, &params.path, &params.name)?;
            Ok(json!({ "path": path }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/move", move |params, _context| {
            let params: MoveParams = from_value(params)?;
            let paths = this.move_to(&label, &params.paths, &params.folder)?;
            to_value(&json!({ "paths": paths }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/copy", move |params, _context| {
            let params: MoveParams = from_value(params)?;
            let paths = this.copy_to(&label, &params.paths, &params.folder)?;
            to_value(&json!({ "paths": paths }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/trash", move |params, _context| {
            let params: PathsParams = from_value(params)?;
            this.trash(&label, &params.paths)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/image", move |params, _context| {
            let params: PathParams = from_value(params)?;
            let (media, bytes) = this.image(&label, &params.path)?;
            Ok(json!({ "type": media, "data": BASE64.encode(bytes) }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/savePicture", move |params, _context| {
            #[derive(Deserialize)]
            struct Params {
                document: PathBuf,
                name: String,
                data: String,
            }
            let params: Params = from_value(params)?;
            let bytes = BASE64.decode(&params.data).map_err(|e| {
                Error::new("file.unreadable")
                    .with("path", params.name.as_str())
                    .with("reason", e.to_string())
            })?;
            let path = this.save_picture(&label, &params.document, &params.name, &bytes)?;
            Ok(json!({ "path": path }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/reveal", move |params, _context| {
            let params: PathParams = from_value(params)?;
            this.reveal(&label, &params.path)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("files/openOutside", move |params, _context| {
            let params: PathParams = from_value(params)?;
            this.open_outside(&label, &params.path)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

/// Where a copy of `path` goes in `folder`: under its own name, or with `-copy`, `-copy-2`, …
/// before the extension while that is taken.
fn free_name(folder: &Path, path: &Path) -> Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| Error::new("files.project-root"))?;
    let taken = |to: &Path| to.symlink_metadata().is_ok();
    let first = folder.join(name);
    if !taken(&first) {
        return Ok(first);
    }
    let name = name.to_string_lossy();
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && !path.is_dir() => name.split_at(dot),
        _ => (name.as_ref(), ""),
    };
    let mut count = 1;
    loop {
        let number = if count == 1 {
            String::new()
        } else {
            format!("-{count}")
        };
        let to = folder.join(format!("{stem}-copy{number}{extension}"));
        if !taken(&to) {
            return Ok(to);
        }
        count += 1;
    }
}

/// Copies the file or folder `from` to `to`, which is not there yet. Links stay links where
/// the system lets everyone make them.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    #[cfg(unix)]
    if kind.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    if kind.is_file() || (kind.is_symlink() && from.is_file()) {
        fs::copy(from, to)?;
    }
    Ok(())
}

/// `path` under `root` as `/`-separated segments.
/// The name of `folder` as code can use it: its letters, digits and `_` alone.
fn identifier(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    let name = name.trim_start_matches(|c: char| c.is_ascii_digit());
    if name.is_empty() {
        "main".to_string()
    } else {
        name.to_lowercase()
    }
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether `to` is `from` written with other letter case, on a system that ignores case.
fn same_file_differently_cased(from: &Path, to: &Path) -> bool {
    from != to
        && from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
        && devforge_base::path::canonical(to).is_ok_and(|to| to == from)
}

#[cfg(test)]
#[path = "files_test.rs"]
mod tests;
