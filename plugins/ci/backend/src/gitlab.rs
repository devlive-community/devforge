//! GitLab CI: `.gitlab-ci.yml` and the files of the repository it includes.

use std::path::{Path, PathBuf};

use devforge_json_schema::{Instance, Kind, Span};
use serde_json::json;

use crate::github::is_yaml;
use crate::model::{Doc, Id, Named, Names, Read, What, entries, get, holds, items, text_of};

pub const MAIN: &str = ".gitlab-ci.yml";
/// What is not a job at the top of a file.
const WORDS: &[&str] = &[
    "default",
    "include",
    "stages",
    "variables",
    "workflow",
    "image",
    "services",
    "cache",
    "before_script",
    "after_script",
    "spec",
];
/// The stages there are when none are named, and the two there always are.
const STAGES: &[&str] = &["build", "test", "deploy"];
const ALWAYS: &[&str] = &[".pre", ".post"];
const MAX_FILES: usize = 200;
/// Folders that hold no part of a pipeline, but many files.
const SKIPPED: &[&str] = &[".git", "node_modules", "target", "build", "dist", "vendor"];

/// The files that make one pipeline.
#[derive(Debug, Clone)]
pub struct Pipeline {
    pub root: PathBuf,
    pub docs: Vec<Doc>,
    /// Whether every file it includes is here: only then is a name nothing declares a mistake.
    pub complete: bool,
}

/// The files of the repository `path` stands for, which may hold `*`.
pub fn local_files(root: &Path, path: &str) -> Vec<PathBuf> {
    let path = path.trim_start_matches('/');
    let Some(star) = path.find('*') else {
        let file = root.join(path);
        return if file.is_file() {
            vec![file]
        } else {
            Vec::new()
        };
    };
    let folder = path[..star].rfind('/').map_or("", |at| &path[..at]);
    let mut found = Vec::new();
    let mut pending = vec![root.join(folder)];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let at = entry.path();
            let skipped = entry.file_name();
            let skipped = SKIPPED.iter().any(|s| skipped == *s);
            if kind.is_dir() && !skipped && pending.len() < MAX_FILES {
                pending.push(at);
            } else if kind.is_file() && is_yaml(&at) && found.len() < MAX_FILES {
                let within = at.strip_prefix(root).unwrap_or(&at);
                let parts: Vec<_> = within.iter().map(|p| p.to_string_lossy()).collect();
                if matches(path.as_bytes(), parts.join("/").as_bytes()) {
                    found.push(at);
                }
            }
        }
    }
    found.sort();
    found
}

/// Whether `pattern` fits: `*` stands for anything but `/`, `**` for anything.
fn matches(pattern: &[u8], text: &[u8]) -> bool {
    match pattern {
        [] => text.is_empty(),
        [b'*', b'*', rest @ ..] => (0..=text.len()).any(|at| matches(rest, &text[at..])),
        [b'*', rest @ ..] => {
            let end = text.iter().position(|c| *c == b'/').unwrap_or(text.len());
            (0..=end).any(|at| matches(rest, &text[at..]))
        }
        [first, rest @ ..] => text.first() == Some(first) && matches(rest, &text[1..]),
    }
}

/// The files `value`, an `include`, names in this repository; whether there are others.
fn included(value: &Instance) -> (Vec<(&str, Span)>, bool) {
    let mut found = Vec::new();
    let mut others = false;
    for item in items(value) {
        let local = match &item.kind {
            Kind::Object(_) => get(item, "local"),
            _ => Some(item),
        };
        match local.and_then(|l| Some((text_of(l)?, l.span))) {
            Some((path, span)) if !path.contains("://") && !path.contains('$') => {
                found.push((path, span));
            }
            _ => others = true,
        }
    }
    (found, others)
}

/// The pipeline the file at `path` belongs to, with that file as `doc`; nothing when it is not
/// one of GitLab's.
pub fn pipeline(doc: &Doc, read: Read) -> Option<Pipeline> {
    let path = &doc.path;
    let folder = path.parent()?;
    if path.file_name().is_some_and(|n| n == MAIN) {
        return Some(collect(folder, doc.clone(), read));
    }
    for folder in folder.ancestors().filter(|f| f.join(MAIN).is_file()) {
        let main = Doc::load(&folder.join(MAIN), read)?;
        let mut found = collect(folder, main, read);
        if let Some(at) = found.docs.iter().position(|d| &d.path == path) {
            found.docs[at] = doc.clone();
            return Some(found);
        }
    }
    None
}

fn collect(root: &Path, main: Doc, read: Read) -> Pipeline {
    let mut docs = vec![main];
    let mut complete = true;
    let mut at = 0;
    while at < docs.len() {
        let include = docs[at].root.as_ref().and_then(|r| get(r, "include"));
        let (paths, others) = include.map(included).unwrap_or_default();
        let paths: Vec<String> = paths.into_iter().map(|(p, _)| p.to_string()).collect();
        complete &= !others && docs.len() < MAX_FILES;
        for path in paths {
            let files = local_files(root, &path);
            complete &= !files.is_empty();
            for file in files {
                if docs.len() < MAX_FILES
                    && !docs.iter().any(|d| d.path == file)
                    && let Some(doc) = Doc::load(&file, read)
                {
                    docs.push(doc);
                }
            }
        }
        at += 1;
    }
    Pipeline {
        root: root.to_path_buf(),
        docs,
        complete,
    }
}

/// The jobs of a file, those only others extend among them.
pub fn jobs(doc: &Doc) -> impl Iterator<Item = &devforge_json_schema::Property> {
    let is_job = |p: &&devforge_json_schema::Property| {
        !WORDS.contains(&p.key.as_str()) && matches!(p.value.kind, Kind::Object(_))
    };
    doc.top().iter().filter(is_job)
}

fn id(what: What, name: &str) -> Id {
    Id {
        file: PathBuf::new(),
        what,
        scope: String::new(),
        name: name.to_string(),
    }
}

/// The names in `needs`, but for those of other pipelines.
fn needed(value: &Instance) -> Vec<(&str, Span)> {
    let elsewhere = |v: &Instance| get(v, "pipeline").or_else(|| get(v, "project")).is_some();
    items(value)
        .into_iter()
        .filter(|item| !elsewhere(item))
        .filter_map(|item| {
            let name = get(item, "job").unwrap_or(item);
            Some((text_of(name)?, name.span))
        })
        .collect()
}

impl Pipeline {
    pub fn job_names(&self) -> Vec<&str> {
        let mut found = Vec::new();
        for job in self.docs.iter().flat_map(jobs) {
            if !found.contains(&job.key.as_str()) {
                found.push(&job.key);
            }
        }
        found
    }

    fn named_stages(&self) -> Vec<(usize, &str, Span)> {
        let mut found = Vec::new();
        for (at, doc) in self.docs.iter().enumerate() {
            let list = doc.root.as_ref().and_then(|r| get(r, "stages"));
            for item in list.map(items).unwrap_or_default() {
                if let Some(name) = text_of(item) {
                    found.push((at, name, doc.word(item.span, name)));
                }
            }
        }
        found
    }

    pub fn stages(&self) -> Vec<&str> {
        let named = self.named_stages();
        let own: Vec<&str> = if named.is_empty() {
            STAGES.to_vec()
        } else {
            named.into_iter().map(|(_, name, _)| name).collect()
        };
        own.into_iter().chain(ALWAYS.iter().copied()).collect()
    }

    /// What the file at `at` of the pipeline declares and names, and what is wrong with it.
    pub fn names(&self, at: usize) -> Names {
        let mut names = Names::default();
        let Some(doc) = self.docs.get(at) else {
            return names;
        };
        let known = self.job_names();
        let stages = self.stages();
        let named = self.named_stages();
        for (_, name, span) in named.iter().filter(|(in_doc, ..)| *in_doc == at) {
            names.declared.push(Named {
                id: id(What::Stage, name),
                span: *span,
            });
        }
        self.files(doc, &mut names);
        for job in jobs(doc) {
            names.declared.push(Named {
                id: id(What::Job, &job.key),
                span: doc.word(job.key_span, &job.key),
            });
            let mut uses: Vec<(&str, Span)> = Vec::new();
            for key in ["extends", "dependencies"] {
                let list = get(&job.value, key).map(items).unwrap_or_default();
                uses.extend(list.iter().filter_map(|i| Some((text_of(i)?, i.span))));
            }
            uses.extend(get(&job.value, "needs").map(needed).unwrap_or_default());
            for (name, span) in uses {
                self.job(doc, &known, name, span, &mut names);
            }
            if let Some(value) = get(&job.value, "stage")
                && let Some(stage) = text_of(value).filter(|s| !s.contains('$'))
            {
                let span = doc.word(value.span, stage);
                if stages.contains(&stage) {
                    if !named.is_empty() && !ALWAYS.contains(&stage) {
                        let id = id(What::Stage, stage);
                        names.used.push(Named { id, span });
                    }
                } else if self.complete {
                    let params = json!({ "name": stage });
                    names.problem(span, "ci.no-stage", params);
                }
            }
            self.runs(doc, job, &mut names);
        }
        self.referenced(doc, &known, &mut names);
        self.circles(doc, &mut names);
        names
    }

    fn job(&self, doc: &Doc, known: &[&str], name: &str, span: Span, names: &mut Names) {
        if name.contains('$') {
            return;
        }
        let span = doc.word(span, name);
        if known.contains(&name) {
            let id = id(What::Job, name);
            names.used.push(Named { id, span });
        } else if self.complete {
            let params = json!({ "name": name });
            names.problem(span, "ci.no-job", params);
        }
    }

    fn files(&self, doc: &Doc, names: &mut Names) {
        let mut includes: Vec<&Instance> = Vec::new();
        includes.extend(doc.root.as_ref().and_then(|r| get(r, "include")));
        let triggers = jobs(doc).filter_map(|job| get(&job.value, "trigger"));
        includes.extend(triggers.filter_map(|trigger| get(trigger, "include")));
        for (path, span) in includes.into_iter().flat_map(|i| included(i).0) {
            let span = doc.word(span, path);
            if let Some(file) = local_files(&self.root, path).into_iter().next() {
                let id = Id {
                    file,
                    what: What::File,
                    scope: String::new(),
                    name: String::new(),
                };
                names.used.push(Named { id, span });
            } else {
                let params = json!({ "path": path });
                names.warning(span, "ci.no-file", params);
            }
        }
    }

    /// A job without anything to run; another file may say what.
    fn runs(&self, doc: &Doc, job: &devforge_json_schema::Property, names: &mut Names) {
        const RUN: &[&str] = &["script", "run", "trigger", "extends"];
        let does = |p: &devforge_json_schema::Property| {
            entries(&p.value)
                .iter()
                .any(|e| RUN.contains(&e.key.as_str()))
        };
        let same = |p: &&devforge_json_schema::Property| p.key == job.key;
        if self.complete
            && !job.key.starts_with('.')
            && !self.docs.iter().flat_map(jobs).filter(same).any(does)
        {
            let span = doc.word(job.key_span, &job.key);
            names.problem(span, "ci.nothing-to-run", json!({ "name": job.key }));
        }
    }

    /// The jobs in `!reference [job, key]`.
    fn referenced(&self, doc: &Doc, known: &[&str], names: &mut Names) {
        const TAG: &str = "!reference";
        let mut at = 0;
        while let Some(found) = doc.text[at..].find(TAG) {
            let tag = at + found;
            at = tag + TAG.len();
            let line = doc.text[..tag].rfind('\n').map_or(0, |a| a + 1);
            let rest = &doc.text[at..];
            let open = rest.len() - rest.trim_start().len();
            if doc.text[line..tag].contains('#') || !rest[open..].starts_with('[') {
                continue;
            }
            let inner = &rest[open + 1..];
            let end = inner.find([',', ']', '\n']).unwrap_or(inner.len());
            let name = inner[..end].trim().trim_matches(['"', '\'']);
            if !name.is_empty() {
                let start = at + open + 1;
                let span = Span::new(start, start + end);
                self.job(doc, known, name, span, names);
            }
        }
    }

    /// Jobs that wait for each other, or are made of each other.
    fn circles(&self, doc: &Doc, names: &mut Names) {
        for key in ["needs", "extends"] {
            let of = |name: &str| -> Vec<&str> {
                let all = self.docs.iter().flat_map(jobs).filter(|j| j.key == name);
                let values = all.filter_map(|job| get(&job.value, key));
                values.flat_map(needed).map(|(name, _)| name).collect()
            };
            for job in jobs(doc) {
                let mut ways = vec![vec![job.key.as_str()]];
                let mut seen: Vec<&str> = Vec::new();
                while let Some(way) = ways.pop() {
                    let next = of(way.last().copied().unwrap_or_default());
                    if next.contains(&job.key.as_str()) {
                        let way = [way, vec![job.key.as_str()]].concat();
                        let span = doc.word(job.key_span, &job.key);
                        let params = json!({ "jobs": way.join(" → ") });
                        names.problem(span, "ci.circle", params);
                        break;
                    }
                    for name in next {
                        if !seen.contains(&name) {
                            seen.push(name);
                            ways.push([way.clone(), vec![name]].concat());
                        }
                    }
                }
            }
        }
    }
}

/// The job at `offset`.
pub fn job_at(doc: &Doc, offset: usize) -> Option<&str> {
    jobs(doc)
        .find(|job| holds(job.value.span, offset) || holds(job.key_span, offset))
        .map(|job| job.key.as_str())
}

#[cfg(test)]
#[path = "gitlab_test.rs"]
mod tests;
