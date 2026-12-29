//! Completion, places, hover and renaming, for the files of both services.

use std::path::{Path, PathBuf};

use devforge_json_schema::{Span, Step};
use devforge_yaml_api::place;
use serde_json::{Value, json};

use crate::expression::{chains, inside, typed};
use crate::github::{self, CONTEXTS, FUNCTIONS, Interface, JobOf, Offered, same};
use crate::gitlab::{self, Pipeline};
use crate::model::{Doc, Id, Names, Read, What, entries, finding, get, holds, items, text_of};

const GITHUB: &[&str] = &[
    "action",
    "action_path",
    "actor",
    "api_url",
    "base_ref",
    "event",
    "event_name",
    "head_ref",
    "job",
    "ref",
    "ref_name",
    "ref_protected",
    "ref_type",
    "repository",
    "repository_id",
    "repository_owner",
    "repositoryUrl",
    "retention_days",
    "run_attempt",
    "run_id",
    "run_number",
    "server_url",
    "sha",
    "token",
    "triggering_actor",
    "workflow",
    "workflow_ref",
    "workflow_sha",
    "workspace",
];
const RUNNER: &[&str] = &[
    "arch",
    "debug",
    "environment",
    "name",
    "os",
    "temp",
    "tool_cache",
];
const STRATEGY: &[&str] = &["fail-fast", "job-index", "job-total", "max-parallel"];
const JOB: &[&str] = &["container", "services", "status"];
/// How many lines of what a name stands for are shown.
const SHOWN: usize = 14;

/// The file asked about, and the others it is read with.
#[derive(Debug)]
pub enum World {
    GitHub(Doc),
    GitLab(Doc, Pipeline),
}

/// The world of the file at `path`; nothing when it is not a CI service's.
pub fn world(path: &Path, text: &str, read: Read) -> Option<World> {
    if github::is_workflow(path) || github::is_action(path) {
        return Some(World::GitHub(Doc::new(path, text.to_string())));
    }
    if !github::is_yaml(path) {
        return None;
    }
    let near = path.parent()?.ancestors();
    if !near.into_iter().any(|f| f.join(gitlab::MAIN).is_file()) && !path.ends_with(gitlab::MAIN) {
        return None;
    }
    let doc = Doc::new(path, text.to_string());
    let pipeline = gitlab::pipeline(&doc, read)?;
    Some(World::GitLab(doc, pipeline))
}

impl World {
    pub fn doc(&self) -> &Doc {
        match self {
            World::GitHub(doc) | World::GitLab(doc, _) => doc,
        }
    }

    fn names(&self, read: Read) -> Names {
        match self {
            World::GitHub(doc) => github::names(doc, read),
            World::GitLab(doc, pipeline) => {
                let at = pipeline.docs.iter().position(|d| d.path == doc.path);
                at.map(|at| pipeline.names(at)).unwrap_or_default()
            }
        }
    }

    /// Every file that can name what this one does, this one first.
    fn all(&self, read: Read) -> Vec<(Doc, Names)> {
        let mut found = vec![(self.doc().clone(), self.names(read))];
        match self {
            World::GitHub(doc) => {
                let repository = github::repository(&doc.path);
                let mut paths = repository
                    .map(|r| github::workflows(&r))
                    .unwrap_or_default();
                let mut at = 0;
                loop {
                    let called = found[at..].iter().flat_map(|(_, names)| &names.used);
                    let files = called.filter(|n| n.id.what == What::File);
                    paths.extend(files.map(|n| n.id.file.clone()));
                    at = found.len();
                    for path in std::mem::take(&mut paths) {
                        if !found.iter().any(|(d, _)| d.path == path)
                            && let Some(doc) = Doc::load(&path, read)
                        {
                            let names = github::names(&doc, read);
                            found.push((doc, names));
                        }
                    }
                    if at == found.len() {
                        break;
                    }
                }
            }
            World::GitLab(doc, pipeline) => {
                for (at, other) in pipeline.docs.iter().enumerate() {
                    if other.path != doc.path {
                        found.push((other.clone(), pipeline.names(at)));
                    }
                }
            }
        }
        found
    }

    /// What is named at `offset`, and where.
    fn symbol(&self, read: Read, offset: usize) -> Option<(Id, Span)> {
        let names = self.names(read);
        let all = names.declared.iter().chain(&names.used);
        let near = all.filter(|n| holds(n.span, offset));
        let found = near.min_by_key(|n| n.span.end - n.span.start)?;
        Some((found.id.clone(), found.span))
    }

    /// Where `id` is declared.
    fn declared(&self, read: Read, id: &Id) -> Vec<(Doc, Span)> {
        if id.what == What::File {
            let doc = Doc::load(&id.file, read);
            return doc.map(|d| (d, Span::new(0, 0))).into_iter().collect();
        }
        let files = match self {
            World::GitHub(doc) if doc.path == id.file => vec![(doc.clone(), self.names(read))],
            World::GitHub(_) => Doc::load(&id.file, read)
                .map(|doc| {
                    let names = github::names(&doc, read);
                    (doc, names)
                })
                .into_iter()
                .collect(),
            World::GitLab(..) => self.all(read),
        };
        let mut found = Vec::new();
        for (doc, names) in files {
            for named in names.declared.iter().filter(|n| &n.id == id) {
                found.push((doc.clone(), named.span));
            }
        }
        found
    }

    /// Every place that names `id`, in each file that does.
    fn places(&self, read: Read, id: &Id) -> Vec<(PathBuf, String, Vec<Span>)> {
        let mut found = Vec::new();
        for (doc, names) in self.all(read) {
            let all = names.declared.iter().chain(&names.used);
            let mut spans: Vec<Span> = all.filter(|n| &n.id == id).map(|n| n.span).collect();
            spans.sort_unstable();
            spans.dedup();
            if !spans.is_empty() {
                found.push((doc.path, doc.text, spans));
            }
        }
        found
    }
}

/// The findings of the file, as the platform's file checkers answer them.
pub fn check(world: &World, read: Read) -> Value {
    let text = &world.doc().text;
    let problems = world.names(read).problems;
    let findings: Vec<Value> = problems.iter().map(|p| finding(text, p)).collect();
    json!({ "findings": findings })
}

fn at(path: &Path, span: Span) -> Value {
    json!({ "path": path, "start": span.start, "end": span.end })
}

pub fn definition(world: &World, read: Read, offset: usize) -> Value {
    let Some((id, _)) = world.symbol(read, offset) else {
        return json!([]);
    };
    let places = world.declared(read, &id);
    places
        .iter()
        .map(|(doc, span)| at(&doc.path, *span))
        .collect()
}

pub fn references(world: &World, read: Read, offset: usize) -> Value {
    let Some((id, _)) = world.symbol(read, offset) else {
        return json!([]);
    };
    let places = world.places(read, &id);
    let of = |(path, _, spans): &(PathBuf, String, Vec<Span>)| {
        spans.iter().map(|span| at(path, *span)).collect::<Vec<_>>()
    };
    places.iter().flat_map(of).collect()
}

/// The lines from the one `from` is in, and those further in below it.
fn excerpt(text: &str, from: usize) -> String {
    let start = text[..from].rfind('\n').map_or(0, |at| at + 1);
    let depth = |line: &str| line.len() - line.trim_start().len();
    let mut lines = text[start..].lines();
    let first = lines.next().unwrap_or_default();
    let base = depth(first);
    let mut shown = vec![first.trim_start()];
    for line in lines {
        if !line.trim().is_empty() && depth(line) <= base {
            break;
        }
        if shown.len() == SHOWN {
            shown.push("…");
            break;
        }
        shown.push(line.get(base..).unwrap_or_default());
    }
    shown.join("\n").trim_end().to_string()
}

pub fn hover(world: &World, read: Read, offset: usize) -> Value {
    let Some((id, span)) = world.symbol(read, offset) else {
        return Value::Null;
    };
    if matches!(id.what, What::File | What::Stage) {
        return Value::Null;
    }
    let declared = world.declared(read, &id);
    let Some((doc, place)) = declared.first() else {
        return Value::Null;
    };
    if doc.path == world.doc().path && *place == span {
        return Value::Null;
    }
    let mut from = place.start;
    if id.what == What::Step {
        // Its name is one of its lines: all of the step is shown.
        let jobs = github::jobs(doc);
        let steps = jobs.iter().flat_map(|job| &job.steps);
        let mut values = steps.map(|step| step.value.span);
        from = values.find(|s| holds(*s, from)).map_or(from, |s| s.start);
    }
    let code = excerpt(&doc.text, from);
    json!({
        "markdown": format!("````yaml\n{code}\n````"),
        "start": span.start,
        "end": span.end,
    })
}

pub fn prepare_rename(world: &World, read: Read, offset: usize) -> Value {
    match world.symbol(read, offset) {
        Some((id, span)) if id.what != What::File => {
            json!({ "start": span.start, "end": span.end, "name": world.doc().of(span) })
        }
        _ => Value::Null,
    }
}

fn is_name(world: &World, name: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    match world {
        World::GitHub(_) => {
            name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(plain)
        }
        // Also between brackets, where a comma ends it.
        World::GitLab(..) => {
            devforge_yaml_api::is_plain_text(name) && !name.contains([',', '[', ']', '{', '}', '$'])
        }
    }
}

/// The change set that names what is at `offset` `name`; `{problem}` or null.
pub fn rename(world: &World, read: Read, offset: usize, name: &str) -> Value {
    let Some((id, span)) = world
        .symbol(read, offset)
        .filter(|(id, _)| id.what != What::File)
    else {
        return Value::Null;
    };
    if !is_name(world, name) {
        let github = matches!(world, World::GitHub(_));
        let key = if github {
            "rename.invalid-name"
        } else {
            "rename.invalid-text"
        };
        return json!({ "problem": key });
    }
    let old = world.doc().of(span);
    let next = Id {
        name: match world {
            World::GitHub(_) => name.to_ascii_lowercase(),
            World::GitLab(..) => name.to_string(),
        },
        ..id.clone()
    };
    let conflict = |severity: &str, key: &str, name: &str, doc: &Doc, span: Span| {
        json!({
            "severity": severity, "key": key, "params": { "name": name },
            "path": doc.path, "start": span.start, "end": span.end,
        })
    };
    let mut conflicts = Vec::new();
    if next != id
        && let Some((doc, span)) = world.declared(read, &next).first()
    {
        conflicts.push(conflict("error", "rename.exists", name, doc, *span));
    }
    if let (World::GitHub(_), Some((doc, span))) = (world, world.declared(read, &id).first()) {
        match id.what {
            // Rules of the repository name the checks a change must pass.
            What::Job => {
                conflicts.push(conflict("warning", "rename.checks", old, doc, *span));
            }
            What::Input | What::Secret => {
                conflicts.push(conflict("warning", "rename.callers", old, doc, *span));
            }
            _ => {}
        }
    }
    let mut changes = Vec::new();
    for (path, text, spans) in world.places(read, &id) {
        let written = |s: &Span| text.get(s.start..s.end).unwrap_or_default().to_string();
        // An alias stands for a name written elsewhere.
        let edits: Vec<Value> = spans
            .iter()
            .filter(|s| same(&written(s), old))
            .map(|s| {
                json!({
                    "start": s.start, "end": s.end, "old": written(s), "text": name,
                    "category": "code",
                })
            })
            .collect();
        changes.push(json!({ "path": path, "kind": "edit", "edits": edits }));
    }
    json!({
        "title": "rename.title",
        "titleParams": { "from": old, "to": name },
        "changes": changes,
        "conflicts": conflicts,
    })
}

/// What is offered in place of `span`.
struct Offers {
    span: Span,
    /// The quote the text there begins with.
    quote: &'static str,
    items: Vec<Value>,
}

impl Offers {
    fn new(text: &str, span: Span) -> Self {
        let written = text.get(span.start..span.end).unwrap_or_default();
        let quote = match written.chars().next() {
            Some('"') => "\"",
            Some('\'') => "'",
            _ => "",
        };
        Self {
            span,
            quote,
            items: Vec::new(),
        }
    }

    fn add(&mut self, label: &str, kind: &str, detail: &str, after: &str) {
        if self.items.iter().any(|i| i["label"] == label) {
            return;
        }
        let quote = self.quote;
        let first = detail.lines().next().unwrap_or_default();
        self.items.push(json!({
            "label": label, "kind": kind, "detail": first,
            "insert": format!("{quote}{label}{quote}{after}"),
            "start": self.span.start, "end": self.span.end,
        }));
    }

    fn all<'a>(&mut self, labels: impl IntoIterator<Item = &'a str>, kind: &str) {
        for label in labels {
            self.add(label, kind, "", "");
        }
    }

    fn offered(&mut self, offers: &[Offered], after: &str) {
        for offer in offers {
            self.add(&offer.name, "property", &offer.about, after);
        }
    }
}

pub fn complete(world: &World, read: Read, offset: usize) -> Vec<Value> {
    if !world.doc().text.is_char_boundary(offset) {
        return Vec::new();
    }
    match world {
        World::GitHub(doc) => github_items(doc, read, offset),
        World::GitLab(doc, pipeline) => gitlab_items(doc, pipeline, offset),
    }
}

/// Where the expression `offset` is in begins.
fn expression_at(text: &str, offset: usize) -> Option<usize> {
    let before = &text[..offset];
    let line = before.rfind('\n').map_or(0, |at| at + 1);
    if before[line..].trim_start().starts_with('#') {
        return None;
    }
    let open = before.rfind("${{");
    if let Some(open) = open.filter(|at| !before[*at..].contains("}}")) {
        // One that was never closed ends with its line.
        let closed = text[open..].find("}}");
        let ends = closed.is_some_and(|end| !text[open + 3..open + end].contains("${{"));
        if open >= line || ends {
            return Some(open + 3);
        }
    }
    let written = before[line..].trim_start().trim_start_matches("- ");
    let condition = written.strip_prefix("if:")?;
    (!condition.contains("${{")).then(|| offset - condition.len())
}

fn github_items(doc: &Doc, read: Read, offset: usize) -> Vec<Value> {
    let repository = github::repository(&doc.path);
    let jobs = github::jobs(doc);
    let line = doc.text[..offset].matches('\n').count();
    // While something is typed its job may end before it: then it is of the last one above.
    let here = jobs.iter().find(|job| job.holds(offset)).or_else(|| {
        let above = |job: &&JobOf| job.value.span.start <= offset;
        jobs.iter().rfind(above).filter(|_| line > 0)
    });
    let called = |uses: &str| -> Option<Interface> {
        let file = github::used_file(repository.as_deref()?, uses)?;
        Doc::load(&file, read).map(|doc| github::interface(&doc))
    };
    if let Some(start) = expression_at(&doc.text, offset) {
        let Some((before, from)) = typed(&doc.text, start, offset) else {
            return Vec::new();
        };
        let mut offers = Offers::new("", Span::new(from, offset));
        let before: Vec<&str> = before.iter().map(String::as_str).collect();
        expression_items(doc, read, here, &before, offset, &called, &mut offers);
        return offers.items;
    }
    let Some(place) = place::at(&doc.text, offset) else {
        return Vec::new();
    };
    let mut offers = Offers::new(&doc.text, place.span);
    if let Some((path, present)) = &place.key
        && let Some((Step::Key(key), holder)) = path.split_last()
        && matches!(key.as_str(), "with" | "secrets")
    {
        let holder = doc.root.as_ref().and_then(|r| r.follow(holder));
        let uses = holder.and_then(|h| get(h, "uses")).and_then(text_of);
        if let Some(called) = uses.and_then(called) {
            let all = if key == "with" {
                called.inputs
            } else {
                called.secrets
            };
            let left = |o: &Offered| !present.iter().any(|p| same(p, &o.name));
            let left: Vec<Offered> = all.into_iter().filter(left).collect();
            offers.offered(&left, if place.followed { "" } else { ": " });
        }
        return offers.items;
    }
    let keys = keys(place.value.as_deref());
    match keys.as_slice() {
        ["jobs", name, "needs"] => {
            let own = jobs.iter().find(|j| j.name == *name);
            let has = |other: &JobOf| {
                let mut needs = own.iter().flat_map(|j| &j.needs);
                needs.any(|(n, at)| same(n, &other.name) && !holds(*at, offset))
            };
            // One that waits for this job itself cannot be waited for.
            let waits = |other: &JobOf| {
                let mut both = jobs.clone();
                if let Some(at) = both.iter_mut().find(|j| j.name == *name) {
                    at.needs = vec![(other.name.as_str(), Span::default())];
                }
                let own = both.iter().find(|j| j.name == *name);
                own.is_some_and(|own| github::circle(&both, own).is_some())
            };
            for job in &jobs {
                if job.name != *name && !has(job) && !waits(job) {
                    let title = get(job.value, "name").and_then(text_of);
                    offers.add(&job.name, "reference", title.unwrap_or_default(), "");
                }
            }
        }
        ["jobs", _, "uses"] => {
            for path in repository.iter().flat_map(|r| github::workflows(r)) {
                let calls = Doc::load(&path, read).filter(is_called);
                if let (Some(other), Some(name)) = (calls, relative(repository.as_deref(), &path))
                    && path != doc.path
                {
                    let title = other.root.as_ref().and_then(|r| get(r, "name"));
                    let title = title.and_then(text_of).unwrap_or_default();
                    offers.add(&name, "file", title, "");
                }
            }
        }
        ["jobs", _, "steps", "uses"] | ["runs", "steps", "uses"] => {
            for path in repository.iter().flat_map(|r| actions(r)) {
                let folder = path.parent().unwrap_or(&path);
                if let Some(name) = relative(repository.as_deref(), folder)
                    && path != doc.path
                {
                    let other = Doc::load(&path, read);
                    let root = other.as_ref().and_then(|o| o.root.as_ref());
                    let title = root.and_then(|r| get(r, "name")).and_then(text_of);
                    offers.add(&name, "file", title.unwrap_or_default(), "");
                }
            }
        }
        _ => {}
    }
    offers.items
}

fn keys(path: Option<&[Step]>) -> Vec<&str> {
    let key = |step: &'_ Step| matches!(step, Step::Key(_));
    let steps = path.unwrap_or_default().iter().filter(|s| key(s));
    steps
        .filter_map(|step| match step {
            Step::Key(name) => Some(name.as_str()),
            Step::Item(_) => None,
        })
        .collect()
}

fn is_called(doc: &Doc) -> bool {
    let on = doc.root.as_ref().and_then(|r| get(r, "on"));
    on.is_some_and(|on| {
        let named = items(on).into_iter().filter_map(text_of);
        get(on, "workflow_call").is_some() || named.into_iter().any(|n| n == "workflow_call")
    })
}

fn relative(repository: Option<&Path>, path: &Path) -> Option<String> {
    let within = path.strip_prefix(repository?).ok()?;
    let parts: Vec<_> = within.iter().map(|p| p.to_string_lossy()).collect();
    Some(format!("./{}", parts.join("/")))
}

/// The actions the repository keeps: in folders of `.github/actions`, or one of its own.
fn actions(repository: &Path) -> Vec<PathBuf> {
    let kept = [".github/actions", ".gitea/actions", ".forgejo/actions"];
    let folders = kept
        .iter()
        .filter_map(|k| std::fs::read_dir(repository.join(k)).ok());
    let mut folders: Vec<PathBuf> = folders
        .flat_map(|folder| folder.flatten().map(|e| e.path()))
        .take(300)
        .collect();
    folders.sort();
    folders.push(repository.to_path_buf());
    let files = |f: &PathBuf| [f.join("action.yml"), f.join("action.yaml")];
    let files = folders
        .iter()
        .filter_map(|f| files(f).into_iter().find(|p| p.is_file()));
    files.collect()
}

/// What a step's script hands on: `echo "name=…" >> $GITHUB_OUTPUT`.
fn handed_on(script: &str) -> Vec<&str> {
    let lines = script.lines().filter(|line| line.contains("GITHUB_OUTPUT"));
    let named = |line: &'_ str| -> Option<(usize, usize)> {
        let end = line.find('=')?;
        let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        let start = line[..end].rfind(|c| !part(c)).map_or(0, |at| at + 1);
        (start < end).then_some((start, end))
    };
    lines
        .filter_map(|line| named(line).map(|(start, end)| &line[start..end]))
        .collect()
}

#[allow(clippy::too_many_lines)]
fn expression_items(
    doc: &Doc,
    read: Read,
    here: Option<&JobOf>,
    before: &[&str],
    offset: usize,
    called: &dyn Fn(&str) -> Option<Interface>,
    offers: &mut Offers,
) {
    let jobs = github::jobs(doc);
    let uses = |value| get(value, "uses").and_then(text_of);
    match before {
        [] => {
            offers.all(
                CONTEXTS.iter().copied().filter(|c| *c != "jobs"),
                "variable",
            );
            offers.all(FUNCTIONS.iter().copied(), "function");
        }
        ["github"] => offers.all(GITHUB.iter().copied(), "property"),
        ["github", "event"] => offers.all(["inputs"], "property"),
        ["runner"] => offers.all(RUNNER.iter().copied(), "property"),
        ["strategy"] => offers.all(STRATEGY.iter().copied(), "property"),
        ["job"] => offers.all(JOB.iter().copied(), "property"),
        ["inputs"] | ["github", "event", "inputs"] => {
            offers.offered(&github::own_inputs(doc), "");
        }
        ["matrix"] => {
            for (name, _) in here.and_then(JobOf::matrix).into_iter().flatten() {
                offers.add(&name, "property", "", "");
            }
        }
        ["env"] => {
            let step = here.into_iter().flat_map(|job| &job.steps);
            let step = step
                .filter(|s| holds(s.value.span, offset))
                .map(|s| s.value);
            let holders = step.chain(here.map(|j| j.value)).chain(doc.root.as_ref());
            for entry in holders.filter_map(|h| get(h, "env")).flat_map(entries) {
                let value = text_of(&entry.value).unwrap_or_default();
                offers.add(&entry.key, "variable", value, "");
            }
        }
        [context @ ("secrets" | "vars")] => {
            if *context == "secrets" {
                offers.offered(&github::interface(doc).secrets, "");
                offers.add("GITHUB_TOKEN", "property", "", "");
            }
            // The repository's own are not known here, but for those its workflows name.
            let others = github::repository(&doc.path).map(|r| github::workflows(&r));
            let others = others.into_iter().flatten().filter(|p| *p != doc.path);
            let others: Vec<String> = others.filter_map(|p| read(&p)).collect();
            for text in std::iter::once(&doc.text).chain(&others) {
                for span in inside(text, Span::new(0, text.len())) {
                    for chain in chains(text, span) {
                        if let [(of, _), (name, at), ..] = chain.parts.as_slice()
                            && same(of, context)
                            && !(holds(*at, offset) && std::ptr::eq(text, &raw const doc.text))
                        {
                            offers.add(name, "property", "", "");
                        }
                    }
                }
            }
        }
        ["needs"] => {
            for (name, _) in here.into_iter().flat_map(|job| &job.needs) {
                offers.add(name, "reference", "", "");
            }
        }
        ["jobs"] => offers.all(jobs.iter().map(|j| j.name.as_str()), "reference"),
        ["needs" | "jobs", _] => offers.all(["outputs", "result"], "property"),
        ["needs" | "jobs", name, "outputs"] => {
            if let Some(job) = jobs.iter().find(|j| same(&j.name, name)) {
                if let Some(called) = uses(job.value).and_then(called) {
                    offers.offered(&called.outputs, "");
                }
                for output in get(job.value, "outputs").map(entries).unwrap_or_default() {
                    let value = text_of(&output.value).unwrap_or_default();
                    offers.add(&output.key, "property", value, "");
                }
            }
        }
        ["steps"] => {
            let steps = here.into_iter().flat_map(|job| &job.steps);
            // Outside the steps, as in a job's outputs, all of them have run.
            for step in steps.take_while(|s| !holds(s.value.span, offset)) {
                if let Some((name, _)) = step.id {
                    let title = get(step.value, "name").and_then(text_of);
                    offers.add(name, "reference", title.unwrap_or_default(), "");
                }
            }
        }
        ["steps", _] => offers.all(["outputs", "outcome", "conclusion"], "property"),
        ["steps", name, "outputs"] => {
            let mut steps = here.into_iter().flat_map(|job| &job.steps);
            let named =
                |s: &&_| matches!(s, github::StepOf { id: Some((n, _)), .. } if same(n, name));
            if let Some(step) = steps.find(named) {
                if let Some(called) = uses(step.value).and_then(called) {
                    offers.offered(&called.outputs, "");
                }
                let script = get(step.value, "run").and_then(text_of).unwrap_or_default();
                offers.all(handed_on(script), "property");
            }
        }
        _ => {}
    }
}

fn gitlab_items(doc: &Doc, pipeline: &Pipeline, offset: usize) -> Vec<Value> {
    let Some(place) = place::at(&doc.text, offset) else {
        return Vec::new();
    };
    let mut offers = Offers::new(&doc.text, place.span);
    let keys = keys(place.value.as_deref());
    let own = gitlab::job_at(doc, offset).or_else(|| keys.first().copied());
    let others = |hidden: bool| {
        let names = pipeline.job_names().into_iter();
        names.filter(move |n| Some(*n) != own && (hidden || !n.starts_with('.')))
    };
    match keys.as_slice() {
        [_, "stage"] => offers.all(pipeline.stages(), "value"),
        [_, "extends"] => {
            // What is made to be extended comes first.
            offers.all(others(true).filter(|n| n.starts_with('.')), "reference");
            offers.all(others(true), "reference");
        }
        [_, "needs" | "dependencies"] | [_, "needs", "job"] => {
            offers.all(others(false), "reference");
        }
        ["include"]
        | ["include", "local"]
        | [_, "trigger", "include"]
        | [_, "trigger", "include", "local"] => {
            let files = ["**.yml", "**.yaml"].into_iter();
            for path in files.flat_map(|p| gitlab::local_files(&pipeline.root, p)) {
                let shown = relative(Some(&pipeline.root), &path).unwrap_or_default();
                if path != doc.path && !shown.ends_with(gitlab::MAIN) {
                    offers.add(shown.trim_start_matches('.'), "file", "", "");
                }
            }
        }
        _ => {}
    }
    offers.items
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
