//! GitHub Actions: workflows below `.github/workflows` and actions in `action.yml`.

use std::path::{Path, PathBuf};

use devforge_json_schema::{Instance, Kind, Property, Span};
use serde_json::json;

use crate::expression::{Chain, chains, inside};
use crate::model::{Doc, Id, Named, Names, Read, What, entries, get, holds, items, text_of};

/// What an expression can begin with.
pub const CONTEXTS: &[&str] = &[
    "github", "env", "vars", "job", "jobs", "steps", "runner", "secrets", "strategy", "matrix",
    "needs", "inputs",
];
pub const FUNCTIONS: &[&str] = &[
    "contains",
    "startsWith",
    "endsWith",
    "format",
    "join",
    "toJSON",
    "fromJSON",
    "hashFiles",
    "success",
    "always",
    "cancelled",
    "failure",
    "case",
];
const FOLDERS: &[&str] = &[".github", ".gitea", ".forgejo"];
const MAX_WORKFLOWS: usize = 300;

/// Whether the file at `path` is a workflow, by its folder.
pub fn is_workflow(path: &Path) -> bool {
    let folder = path.parent();
    let name = |p: Option<&Path>| Some(p?.file_name()?.to_string_lossy().into_owned());
    is_yaml(path)
        && name(folder).as_deref() == Some("workflows")
        && name(folder.and_then(Path::parent)).is_some_and(|n| FOLDERS.contains(&n.as_str()))
}

pub fn is_yaml(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "yml" || e == "yaml")
}

/// Whether the file at `path` describes an action, by its name.
pub fn is_action(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n == "action.yml" || n == "action.yaml")
}

/// The folder of the repository: what `uses: ./…` begins at.
pub fn repository(path: &Path) -> Option<PathBuf> {
    if is_workflow(path) {
        return path.ancestors().nth(3).map(Path::to_path_buf);
    }
    let is_one = |folder: &&Path| {
        folder.join(".git").exists() || FOLDERS.iter().any(|name| folder.join(name).is_dir())
    };
    path.parent()?
        .ancestors()
        .find(is_one)
        .map(Path::to_path_buf)
}

/// The workflows of the repository.
pub fn workflows(repository: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = FOLDERS
        .iter()
        .filter_map(|name| std::fs::read_dir(repository.join(name).join("workflows")).ok())
        .flat_map(|folder| folder.flatten().map(|entry| entry.path()))
        .filter(|path| is_yaml(path))
        .collect();
    found.sort();
    found.truncate(MAX_WORKFLOWS);
    found
}

/// Whether two names are one: GitHub does not tell upper from lower case.
pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// One input, output or secret of a file others call.
#[derive(Debug, Clone)]
pub struct Offered {
    pub name: String,
    pub span: Span,
    pub about: String,
    pub required: bool,
}

/// What a workflow or an action takes from its caller and gives back.
#[derive(Debug, Clone, Default)]
pub struct Interface {
    pub path: PathBuf,
    pub inputs: Vec<Offered>,
    pub secrets: Vec<Offered>,
    pub outputs: Vec<Offered>,
}

fn offered(doc: &Doc, value: Option<&Instance>) -> Vec<Offered> {
    let one = |p: &Property| {
        let given = get(&p.value, "default").is_some();
        let required = get(&p.value, "required").is_some_and(|r| r.kind == Kind::Bool(true));
        Offered {
            name: p.key.clone(),
            span: doc.word(p.key_span, &p.key),
            about: get(&p.value, "description")
                .and_then(text_of)
                .unwrap_or_default()
                .trim()
                .to_string(),
            required: required && !given,
        }
    };
    value
        .map(entries)
        .unwrap_or_default()
        .iter()
        .map(one)
        .collect()
}

/// What starts the workflow `event`; an event may be written without anything about it.
fn event<'a>(doc: &'a Doc, event: &str) -> Option<&'a Instance> {
    get(doc.root.as_ref().and_then(|r| get(r, "on"))?, event)
}

pub fn interface(doc: &Doc) -> Interface {
    let part = |name: &str| {
        let holder = if is_action(&doc.path) {
            doc.root.as_ref()
        } else {
            event(doc, "workflow_call")
        };
        offered(doc, holder.and_then(|h| get(h, name)))
    };
    Interface {
        path: doc.path.clone(),
        inputs: part("inputs"),
        secrets: part("secrets"),
        outputs: part("outputs"),
    }
}

/// The inputs an expression in this file can ask for.
pub fn own_inputs(doc: &Doc) -> Vec<Offered> {
    let mut found = interface(doc).inputs;
    let asked = event(doc, "workflow_dispatch").and_then(|e| get(e, "inputs"));
    for input in offered(doc, asked) {
        if !found.iter().any(|f| same(&f.name, &input.name)) {
            found.push(input);
        }
    }
    found
}

/// The file `uses: ./…` leads to: a workflow, or the `action.yml` of a folder.
pub fn used_file(repository: &Path, uses: &str) -> Option<PathBuf> {
    let within = uses.strip_prefix("./")?;
    let at = within
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .fold(repository.to_path_buf(), |at, part| at.join(part));
    if is_yaml(&at) {
        return at.is_file().then_some(at);
    }
    let action = |name: &str| Some(at.join(name)).filter(|p| p.is_file());
    action("action.yml").or_else(|| action("action.yaml"))
}

#[derive(Debug, Clone)]
pub struct StepOf<'a> {
    pub value: &'a Instance,
    /// Its name and where that is written.
    pub id: Option<(&'a str, Span)>,
}

/// A job, or the steps of an action, which has none.
#[derive(Debug, Clone)]
pub struct JobOf<'a> {
    pub name: String,
    pub key: Option<Span>,
    pub value: &'a Instance,
    pub steps: Vec<StepOf<'a>>,
    pub needs: Vec<(&'a str, Span)>,
}

impl JobOf<'_> {
    pub fn holds(&self, offset: usize) -> bool {
        holds(self.value.span, offset) || self.key.is_some_and(|key| holds(key, offset))
    }

    /// The names of its matrix with their places; nothing when an expression makes them.
    pub fn matrix(&self) -> Option<Vec<(String, Span)>> {
        let Some(matrix) = get(self.value, "strategy").and_then(|s| get(s, "matrix")) else {
            return Some(Vec::new());
        };
        let Kind::Object(axes) = &matrix.kind else {
            return None;
        };
        let mut found = Vec::new();
        for axis in axes {
            match axis.key.as_str() {
                "exclude" => {}
                "include" => match &axis.value.kind {
                    Kind::Array(rows) => {
                        for row in rows {
                            let Kind::Object(more) = &row.kind else {
                                return None;
                            };
                            found.extend(more.iter().map(|p| (p.key.clone(), p.key_span)));
                        }
                    }
                    _ => return None,
                },
                name => found.push((name.to_string(), axis.key_span)),
            }
        }
        Some(found)
    }
}

/// The jobs of a workflow, or the one an action is.
pub fn jobs(doc: &Doc) -> Vec<JobOf<'_>> {
    let Some(root) = &doc.root else {
        return Vec::new();
    };
    let written = |value| text_of(value).map(|text| (text, doc.word(value.span, text)));
    let steps = |holder| {
        let list = get(holder, "steps").map(items).unwrap_or_default();
        list.into_iter()
            .map(|value| StepOf {
                value,
                id: get(value, "id").and_then(written),
            })
            .collect()
    };
    if is_action(&doc.path) {
        let runs = get(root, "runs").into_iter();
        return runs
            .map(|value| JobOf {
                name: String::new(),
                key: None,
                value,
                steps: steps(value),
                needs: Vec::new(),
            })
            .collect();
    }
    let all = get(root, "jobs").map(entries).unwrap_or_default();
    all.iter()
        .map(|job| JobOf {
            name: job.key.clone(),
            key: Some(doc.word(job.key_span, &job.key)),
            value: &job.value,
            steps: steps(&job.value),
            needs: get(&job.value, "needs")
                .map(items)
                .unwrap_or_default()
                .into_iter()
                .filter_map(written)
                .collect(),
        })
        .collect()
}

/// The expressions in the values of `value`, those of `if` without their brackets too.
pub fn expressions(doc: &Doc, value: &Instance, condition: bool, out: &mut Vec<Span>) {
    match &value.kind {
        Kind::Object(properties) => {
            for property in properties {
                expressions(doc, &property.value, property.key == "if", out);
            }
        }
        Kind::Array(list) => {
            for item in list {
                expressions(doc, item, false, out);
            }
        }
        Kind::String(text) => {
            let found = inside(&doc.text, value.span);
            if condition && found.is_empty() {
                // Quotes around it are YAML's.
                out.push(if text.contains('\n') {
                    value.span
                } else {
                    doc.word(value.span, text)
                });
            }
            out.extend(found);
        }
        _ => {}
    }
}

/// The jobs that `job` waits for, and theirs, that lead back to it.
pub fn circle<'a>(jobs: &'a [JobOf<'a>], job: &'a JobOf<'a>) -> Option<Vec<&'a str>> {
    let mut ways = vec![vec![job.name.as_str()]];
    let mut seen: Vec<&str> = Vec::new();
    while let Some(way) = ways.pop() {
        let last = way.last().copied().unwrap_or_default();
        let Some(at) = jobs.iter().find(|j| same(&j.name, last)) else {
            continue;
        };
        for (next, _) in &at.needs {
            if same(next, &job.name) {
                return Some([way, vec![job.name.as_str()]].concat());
            }
            if !seen.iter().any(|s| same(s, next)) {
                seen.push(next);
                ways.push([way.clone(), vec![*next]].concat());
            }
        }
    }
    None
}

struct Reader<'a> {
    doc: &'a Doc,
    read: Read<'a>,
    repository: Option<PathBuf>,
    jobs: Vec<JobOf<'a>>,
    inputs: Vec<Offered>,
    names: Names,
}

impl Reader<'_> {
    fn id(&self, what: What, scope: &str, name: &str) -> Id {
        Id {
            file: self.doc.path.clone(),
            what,
            scope: scope.to_ascii_lowercase(),
            name: name.to_ascii_lowercase(),
        }
    }

    fn declare(&mut self, id: Id, span: Span) {
        self.names.declared.push(Named { id, span });
    }

    fn uses(&mut self, id: Id, span: Span) {
        self.names.used.push(Named { id, span });
    }

    fn called(&self, uses: &str) -> Option<Interface> {
        let file = used_file(self.repository.as_deref()?, uses)?;
        Doc::load(&file, self.read).map(|doc| interface(&doc))
    }

    /// A job or a step that calls a file of the repository.
    fn call(&mut self, holder: &Instance) {
        let Some(uses) = get(holder, "uses") else {
            return;
        };
        let Some(written) = text_of(uses).filter(|t| t.starts_with("./")) else {
            return;
        };
        if written.contains("${{") || self.repository.is_none() {
            return;
        }
        let span = self.doc.word(uses.span, written);
        let Some(found) = self.called(written) else {
            let params = json!({ "path": written });
            self.names.warning(span, "ci.no-file", params);
            return;
        };
        let file = Id {
            file: found.path.clone(),
            what: What::File,
            scope: String::new(),
            name: String::new(),
        };
        self.uses(file, span);
        let given = |key: &str| get(holder, key).map(entries).unwrap_or_default().to_vec();
        for (key, what, offers) in [
            ("with", What::Input, &found.inputs),
            ("secrets", What::Secret, &found.secrets),
        ] {
            let given = given(key);
            for property in &given {
                let span = self.doc.word(property.key_span, &property.key);
                let known = offers.iter().any(|o| same(&o.name, &property.key));
                // An action in a container takes these too.
                if known {
                    let id = Id {
                        file: found.path.clone(),
                        what,
                        scope: String::new(),
                        name: property.key.to_ascii_lowercase(),
                    };
                    self.uses(id, span);
                } else if !matches!(property.key.as_str(), "args" | "entrypoint") {
                    let params = json!({ "name": property.key, "path": written });
                    let key = if what == What::Input {
                        "ci.unknown-input"
                    } else {
                        "ci.unknown-secret"
                    };
                    self.names.warning(span, key, params);
                }
            }
            // `secrets: inherit` hands over all there are.
            let inherits = get(holder, key).is_some_and(|v| text_of(v).is_some());
            for offer in offers.iter().filter(|o| o.required && !inherits) {
                if !given.iter().any(|p| same(&p.key, &offer.name)) {
                    let params = json!({ "name": offer.name, "path": written });
                    let key = if what == What::Input {
                        "ci.missing-input"
                    } else {
                        "ci.missing-secret"
                    };
                    self.names.warning(span, key, params);
                }
            }
        }
    }

    fn jobs(&mut self) {
        let jobs = self.jobs.clone();
        for job in &jobs {
            if let Some(key) = job.key {
                self.declare(self.id(What::Job, "", &job.name), key);
            }
            for (name, at) in job.matrix().into_iter().flatten() {
                let id = self.id(What::Matrix, &job.name, &name);
                // Rows of `include` say one name again and again.
                if self.names.declared.iter().any(|d| d.id == id) {
                    self.uses(id, self.doc.word(at, &name));
                } else {
                    self.declare(id, self.doc.word(at, &name));
                }
            }
            let outputs = get(job.value, "outputs").filter(|_| job.key.is_some());
            for output in outputs.map(entries).unwrap_or_default() {
                let id = self.id(What::Output, &job.name, &output.key);
                self.declare(id, self.doc.word(output.key_span, &output.key));
            }
            for (at, step) in job.steps.iter().enumerate() {
                if let Some((name, span)) = step.id {
                    let before = |s: &StepOf| s.id.is_some_and(|(n, _)| same(n, name));
                    if job.steps[..at].iter().any(before) {
                        let params = json!({ "name": name });
                        self.names.problem(span, "ci.same-step", params);
                    } else {
                        self.declare(self.id(What::Step, &job.name, name), span);
                    }
                }
                self.call(step.value);
            }
            for (name, span) in &job.needs {
                if name.contains("${{") {
                    continue;
                }
                if jobs.iter().any(|j| same(&j.name, name)) {
                    self.uses(self.id(What::Job, "", name), *span);
                } else {
                    let params = json!({ "name": name });
                    self.names.problem(*span, "ci.no-job", params);
                }
            }
            if let (Some(way), Some(key)) = (circle(&jobs, job), job.key) {
                let params = json!({ "jobs": way.join(" → ") });
                self.names.problem(key, "ci.circle", params);
            }
            if job.key.is_some() {
                self.call(job.value);
            }
        }
    }

    fn chain(&mut self, chain: &Chain) {
        let part = |at: usize| {
            chain
                .parts
                .get(at)
                .map(|(name, span)| (name.as_str(), *span))
        };
        let Some((context, at)) = part(0) else {
            return;
        };
        if chain.called || matches!(context, "true" | "false" | "null") {
            return;
        }
        if !CONTEXTS.iter().any(|c| same(c, context)) {
            let params = json!({ "name": context });
            self.names.problem(at, "ci.no-context", params);
            return;
        }
        let jobs = self.jobs.clone();
        let here = jobs.iter().find(|job| job.holds(at.start));
        let Some((name, span)) = part(1) else {
            return;
        };
        let params = json!({ "name": name });
        match context.to_ascii_lowercase().as_str() {
            "inputs" => self.input(name, span),
            "github" if same(name, "event") => {
                if let (Some((inputs, _)), Some((name, span))) = (part(2), part(3))
                    && same(inputs, "inputs")
                {
                    self.input(name, span);
                }
            }
            context @ ("needs" | "jobs") => {
                let Some(job) = jobs.iter().find(|j| same(&j.name, name)) else {
                    self.names.problem(span, "ci.no-job", params);
                    return;
                };
                self.uses(self.id(What::Job, "", name), span);
                let waited = here.is_none_or(|h| h.needs.iter().any(|(n, _)| same(n, name)));
                if context == "needs" && !waited {
                    self.names.warning(span, "ci.not-needed", params);
                }
                if let (Some((outputs, _)), Some((output, at))) = (part(2), part(3))
                    && same(outputs, "outputs")
                {
                    self.output(job, output, at);
                }
            }
            "steps" => {
                let Some(job) = here else {
                    return;
                };
                let named = |s: &StepOf| s.id.is_some_and(|(n, _)| same(n, name));
                let Some(found) = job.steps.iter().position(named) else {
                    self.names.problem(span, "ci.no-step", params);
                    return;
                };
                self.uses(self.id(What::Step, &job.name, name), span);
                let asks = |s: &StepOf| holds(s.value.span, span.start);
                if job.steps.iter().position(asks).is_some_and(|a| a <= found) {
                    self.names.warning(span, "ci.later-step", params);
                }
                let uses = get(job.steps[found].value, "uses").and_then(text_of);
                if let (Some((outputs, _)), Some((output, at))) = (part(2), part(3))
                    && same(outputs, "outputs")
                    && let Some(called) = uses.and_then(|uses| self.called(uses))
                {
                    self.output_of(&called, name, output, at);
                }
            }
            "matrix" => {
                let Some(job) = here else {
                    return;
                };
                if let Some(names) = job.matrix() {
                    if names.iter().any(|(n, _)| same(n, name)) {
                        self.uses(self.id(What::Matrix, &job.name, name), span);
                    } else {
                        self.names.problem(span, "ci.no-matrix", params);
                    }
                }
            }
            "secrets" => {
                let offers = interface(self.doc).secrets;
                if offers.iter().any(|o| same(&o.name, name)) {
                    self.uses(self.id(What::Secret, "", name), span);
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, name: &str, span: Span) {
        if self.inputs.iter().any(|i| same(&i.name, name)) {
            self.uses(self.id(What::Input, "", name), span);
        } else {
            let params = json!({ "name": name });
            self.names.problem(span, "ci.no-input", params);
        }
    }

    fn output(&mut self, job: &JobOf, name: &str, span: Span) {
        if let Some(uses) = get(job.value, "uses").and_then(text_of) {
            if let Some(called) = self.called(uses) {
                self.output_of(&called, &job.name, name, span);
            }
            return;
        }
        let outputs = get(job.value, "outputs").map(entries).unwrap_or_default();
        if outputs.iter().any(|o| same(&o.key, name)) {
            self.uses(self.id(What::Output, &job.name, name), span);
        } else {
            let params = json!({ "name": name, "of": job.name });
            self.names.problem(span, "ci.no-output", params);
        }
    }

    fn output_of(&mut self, called: &Interface, of: &str, name: &str, span: Span) {
        if called.outputs.iter().any(|o| same(&o.name, name)) {
            let id = Id {
                file: called.path.clone(),
                what: What::Output,
                scope: String::new(),
                name: name.to_ascii_lowercase(),
            };
            self.uses(id, span);
        } else {
            let params = json!({ "name": name, "of": of });
            self.names.problem(span, "ci.no-output", params);
        }
    }
}

/// What the workflow or action `doc` declares and names, and what is wrong with it.
pub fn names(doc: &Doc, read: Read) -> Names {
    let Some(root) = &doc.root else {
        return Names::default();
    };
    let mut reader = Reader {
        doc,
        read,
        repository: repository(&doc.path),
        jobs: jobs(doc),
        inputs: own_inputs(doc),
        names: Names::default(),
    };
    let offers = interface(doc);
    let inputs = reader.inputs.clone();
    for (what, offers) in [
        (What::Input, inputs),
        (What::Secret, offers.secrets),
        (What::Output, offers.outputs),
    ] {
        for offer in offers {
            reader.declare(reader.id(what, "", &offer.name), offer.span);
        }
    }
    // An input both a call and a person can give is declared at both.
    for asked in offered(
        doc,
        event(doc, "workflow_dispatch").and_then(|e| get(e, "inputs")),
    ) {
        if !reader.names.declared.iter().any(|d| d.span == asked.span) {
            reader.uses(reader.id(What::Input, "", &asked.name), asked.span);
        }
    }
    reader.jobs();
    let mut found = Vec::new();
    expressions(doc, root, false, &mut found);
    for span in found {
        for chain in chains(&doc.text, span) {
            reader.chain(&chain);
        }
    }
    reader.names
}

#[cfg(test)]
#[path = "github_test.rs"]
mod tests;
