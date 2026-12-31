//! Search by meaning: the project's code in pieces ([`devforge_ai::pieces`]), each with the
//! vector an embedding model of the user's makes of it, and the pieces closest to a question.
//!
//! There is no such model unless the user names one (the role [`ROLE`] in `ai.roles`): then the
//! agent has the tool [`TOOL`], and plugins may ask with `ai/searchMeaning`. The code goes to
//! that model's service like every other request, through [`Egress`].
//!
//! The vectors are kept in the cache folder, one database for each project. Before a search the
//! files that changed are read again, and of those only the pieces that changed are sent. The
//! first time that is the whole project: a call sends what it can within its time, keeps it, and
//! says how much is still missing, for the next one to go on.
//!
//! Errors: those of the provider, `ai.meaning-store` (`reason`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, TryLockError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use devforge_ai::pieces::pieces;
use devforge_ai::{Ai, Risk, Route, ToolDef, ToolSpec};
use devforge_base::{CancellationToken, Error, Result};
use devforge_store::open_database;
use devforge_store::rusqlite::{self, Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::ai_egress::{Egress, Exchange};
use crate::ai_ide_tools::walk;
use crate::ai_paths::kept_home;
use crate::ai_tools::{AgentTool, Progress, ProgressState, ToolAnswer, ToolCx};
use crate::sessions::lock;

/// The role whose model makes the vectors.
pub const ROLE: &str = "embedding";
/// The agent's tool.
pub const TOOL: &str = "search_meaning";
/// How long a call of the agent, and one of a plugin, brings the index up to date.
const AGENT_TIME: Duration = Duration::from_secs(60);
pub const PLUGIN_TIME: Duration = Duration::from_secs(15);
/// The pieces sent and then kept together.
const AT_ONCE: usize = 200;
/// The largest file read, and the most of a piece sent.
const MOST_BYTES: u64 = 512 * 1024;
const PIECE_CHARS: usize = 6000;
/// The pieces answered when the caller does not say, and at most.
const HITS: usize = 8;
const MOST_HITS: usize = 20;
/// What is long and says little: written by tools, or data.
const DULL: &[&str] = &[
    ".lock",
    "-lock.json",
    "-lock.yaml",
    ".min.js",
    ".min.css",
    ".min.mjs",
    ".map",
    ".svg",
    ".csv",
    ".tsv",
    ".log",
    ".snap",
    ".sum",
];

/// A piece found, with its code.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    /// Relative to the project, `/` between folders.
    pub path: String,
    /// Its first and last line, from 1.
    pub first: usize,
    pub last: usize,
    /// How close it is, at most 1.
    pub score: f32,
    pub code: String,
}

/// What a search answers.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// The files not in the index yet, and all.
    pub missing: usize,
    pub files: usize,
}

/// The indexes of the projects.
pub struct Meaning {
    ai: Arc<Ai>,
    egress: Arc<Egress>,
    /// Where they are kept; nothing is searched without.
    dir: RwLock<Option<PathBuf>>,
    /// One at a time brings the index of a project up to date.
    busy: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

impl std::fmt::Debug for Meaning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Meaning").finish_non_exhaustive()
    }
}

fn failed(error: &rusqlite::Error) -> Error {
    Error::new("ai.meaning-store").with("reason", error.to_string())
}

fn hash(text: &str) -> String {
    Sha256::digest(text)
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `vector` in a byte for each number: its direction is what counts, and that stays.
fn small(vector: &[f32]) -> Vec<u8> {
    let most = vector.iter().fold(0f32, |most, v| most.max(v.abs()));
    let scale = if most > 0.0 { 127.0 / most } else { 0.0 };
    vector
        .iter()
        // In range by the scale.
        .map(|v| (v * scale).round() as i8 as u8)
        .collect()
}

/// The cosine of two vectors made [`small`]; `None` when they are not of one length.
fn alike(a: &[u8], b: &[u8]) -> Option<f32> {
    if a.len() != b.len() {
        return None;
    }
    let (mut dot, mut left, mut right) = (0i64, 0i64, 0i64);
    for (a, b) in a.iter().zip(b) {
        let (a, b) = (i64::from(*a as i8), i64::from(*b as i8));
        dot += a * b;
        left += a * a;
        right += b * b;
    }
    let length = (left as f64).sqrt() * (right as f64).sqrt();
    (length > 0.0).then_some((dot as f64 / length) as f32)
}

/// A file as it is on the disk now.
struct Listed {
    path: String,
    modified: i64,
    size: i64,
}

/// A piece of a file, its vector there or among those to make.
struct Piece {
    first: usize,
    last: usize,
    hash: String,
    vector: Option<Vec<u8>>,
}

fn open(file: &Path, model: &str) -> Result<Connection> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::new("ai.meaning-store").with("reason", e.to_string()))?;
    }
    open_database(file, |db| {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS about (model TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS files (
                 path TEXT PRIMARY KEY, modified INTEGER NOT NULL, size INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS pieces (
                 path TEXT NOT NULL, first INTEGER NOT NULL, last INTEGER NOT NULL,
                 hash TEXT NOT NULL, vector BLOB NOT NULL
             );
             CREATE INDEX IF NOT EXISTS pieces_path ON pieces (path);",
        )?;
        // Vectors of different models say nothing of each other.
        let same: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM about WHERE model = ?1)",
            [model],
            |row| row.get(0),
        )?;
        if !same {
            db.execute_batch("DELETE FROM pieces; DELETE FROM files; DELETE FROM about;")?;
            db.execute("INSERT INTO about (model) VALUES (?1)", [model])?;
        }
        Ok(())
    })
    .map_err(|e| failed(&e))
}

fn read(root: &Path, path: &str) -> Option<String> {
    let text = String::from_utf8(std::fs::read(root.join(path)).ok()?).ok()?;
    (!text.contains('\0')).then_some(text)
}

/// Lines `first` to `last` of `text`.
fn lines(text: &str, first: usize, last: usize) -> String {
    text.lines()
        .skip(first - 1)
        .take(last + 1 - first)
        .collect::<Vec<_>>()
        .join("\n")
}

/// What stands for a piece: where it is says much about what it is for.
fn told(path: &str, code: &str) -> String {
    format!("{path}\n{code}")
        .chars()
        .take(PIECE_CHARS)
        .collect()
}

impl Meaning {
    pub fn new(ai: Arc<Ai>, egress: Arc<Egress>) -> Self {
        Self {
            ai,
            egress,
            dir: RwLock::new(None),
            busy: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_dir(&self, dir: PathBuf) {
        *self.dir.write().unwrap_or_else(|p| p.into_inner()) = Some(dir);
    }

    fn dir(&self) -> Option<PathBuf> {
        self.dir.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The model the user named, unless AI is off or that provider is not allowed.
    pub fn route(&self, workspace: Option<&Path>) -> Option<Route> {
        self.dir()?;
        let policy = self.egress.policy(workspace).ok()?;
        let route = policy.roles.get(ROLE)?.clone();
        policy.allows(&route.provider).is_ok().then_some(route)
    }

    /// The files of `root` that may go out and are worth it.
    fn listed(root: &Path, token: &CancellationToken) -> Vec<Listed> {
        let ignore = Egress::ignore(root);
        let mut files = Vec::new();
        walk(&ignore, token, root, "", &mut files);
        files
            .into_iter()
            .filter(|(path, name)| {
                let name = name.to_lowercase();
                // What tools keep for themselves tells nothing about the project.
                let own = path.starts_with('.') && !path.starts_with(".github/");
                !own && !DULL.iter().any(|end| name.ends_with(end))
                    && !kept_home(&ignore, root, path)
            })
            .filter_map(|(path, _)| {
                let meta = std::fs::metadata(root.join(&path)).ok()?;
                let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                (meta.len() > 0 && meta.len() <= MOST_BYTES).then(|| Listed {
                    path,
                    modified: i64::try_from(modified.as_nanos()).unwrap_or(i64::MAX),
                    size: i64::try_from(meta.len()).unwrap_or(i64::MAX),
                })
            })
            .collect()
    }

    /// The pieces of the file at `path`, with the vectors the index has of them.
    fn pieces_of(db: &Connection, root: &Path, path: &str) -> Result<(Vec<Piece>, Vec<String>)> {
        let Some(text) = read(root, path) else {
            return Ok((Vec::new(), Vec::new()));
        };
        let kept: HashMap<String, Vec<u8>> = db
            .prepare_cached("SELECT hash, vector FROM pieces WHERE path = ?1")
            .and_then(|mut query| {
                query
                    .query_map([path], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .map_err(|e| failed(&e))?;
        let mut texts = Vec::new();
        let found = pieces(&text)
            .into_iter()
            .filter_map(|(first, last)| {
                let code = lines(&text, first, last);
                if code.trim().is_empty() {
                    return None;
                }
                let text = told(path, &code);
                let hash = hash(&text);
                let vector = kept.get(&hash).cloned();
                if vector.is_none() {
                    texts.push(text);
                }
                Some(Piece {
                    first,
                    last,
                    hash,
                    vector,
                })
            })
            .collect();
        Ok((found, texts))
    }

    /// Makes the vectors of `texts` and keeps `files` with their pieces.
    fn keep(
        &self,
        db: &mut Connection,
        root: &Path,
        route: &Route,
        files: Vec<(Listed, Vec<Piece>)>,
        texts: &[String],
        token: &CancellationToken,
    ) -> Result<()> {
        let mut made = if texts.is_empty() {
            Vec::new()
        } else {
            let exchange = Exchange {
                workspace: Some(root.to_path_buf()),
                role: ROLE.into(),
                files: files
                    .iter()
                    .filter(|(_, pieces)| pieces.iter().any(|p| p.vector.is_none()))
                    .map(|(file, _)| file.path.clone())
                    .collect(),
            };
            self.egress
                .embed(&self.ai, &exchange, route, texts, token)?
        }
        .into_iter();
        let mut store = || -> rusqlite::Result<()> {
            let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for (file, pieces) in &files {
                change.execute("DELETE FROM pieces WHERE path = ?1", [&file.path])?;
                change.execute(
                    "INSERT OR REPLACE INTO files (path, modified, size) VALUES (?1, ?2, ?3)",
                    params![file.path, file.modified, file.size],
                )?;
                for piece in pieces {
                    let vector = match &piece.vector {
                        Some(vector) => vector.clone(),
                        None => small(&made.next().unwrap_or_default()),
                    };
                    change.execute(
                        "INSERT INTO pieces (path, first, last, hash, vector)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            file.path,
                            i64::try_from(piece.first).unwrap_or(i64::MAX),
                            i64::try_from(piece.last).unwrap_or(i64::MAX),
                            piece.hash,
                            vector
                        ],
                    )?;
                }
            }
            change.commit()
        };
        store().map_err(|e| failed(&e))
    }

    /// Reads again what changed, for `time` at most; answers how many files are missing still,
    /// and all.
    fn refresh(
        &self,
        db: &mut Connection,
        root: &Path,
        route: &Route,
        time: Duration,
        token: &CancellationToken,
        tell: &dyn Fn(usize, usize),
    ) -> Result<(usize, usize)> {
        let until = Instant::now() + time;
        let listed = Self::listed(root, token);
        token.check()?;
        let all = listed.len();
        let known: HashMap<String, (i64, i64)> = db
            .prepare("SELECT path, modified, size FROM files")
            .and_then(|mut query| {
                query
                    .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
                    .collect()
            })
            .map_err(|e| failed(&e))?;
        let there: HashSet<&str> = listed.iter().map(|f| f.path.as_str()).collect();
        let gone: Vec<&String> = known
            .keys()
            .filter(|path| !there.contains(path.as_str()))
            .collect();
        if !gone.is_empty() {
            let forget = || -> rusqlite::Result<()> {
                let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                for path in gone {
                    change.execute("DELETE FROM pieces WHERE path = ?1", [path])?;
                    change.execute("DELETE FROM files WHERE path = ?1", [path])?;
                }
                change.commit()
            };
            forget().map_err(|e| failed(&e))?;
        }
        let mut changed = listed
            .into_iter()
            .filter(|file| known.get(&file.path) != Some(&(file.modified, file.size)))
            .collect::<Vec<_>>();
        let mut missing = changed.len();
        let (mut files, mut texts) = (Vec::new(), Vec::new());
        // From the end, which costs nothing to take.
        changed.reverse();
        while let Some(file) = changed.pop() {
            token.check()?;
            let (pieces, more) = Self::pieces_of(db, root, &file.path)?;
            files.push((file, pieces));
            texts.extend(more);
            if texts.len() >= AT_ONCE || changed.is_empty() {
                let done = files.len();
                self.keep(db, root, route, std::mem::take(&mut files), &texts, token)?;
                texts.clear();
                missing -= done;
                tell(all - missing, all);
                if Instant::now() >= until {
                    break;
                }
            }
        }
        Ok((missing, all))
    }

    /// The `limit` pieces of the project at `root` closest to `query`; `None` when the user named
    /// no model. `time` is how long the index may be brought up to date.
    pub fn search(
        &self,
        root: &Path,
        query: &str,
        limit: usize,
        time: Duration,
        token: &CancellationToken,
        tell: &dyn Fn(usize, usize),
    ) -> Result<Option<Found>> {
        let (Some(dir), Some(route)) = (self.dir(), self.route(Some(root))) else {
            return Ok(None);
        };
        let file = dir.join(format!("{}.db", hash(&root.to_string_lossy())));
        let turn = Arc::clone(lock(&self.busy).entry(root.to_path_buf()).or_default());
        let _turn = loop {
            token.check()?;
            match turn.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(guard)) => break guard.into_inner(),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let mut db = open(&file, &format!("{}\n{}", route.provider, route.model))?;
        let (missing, files) = self.refresh(&mut db, root, &route, time, token, tell)?;
        let exchange = Exchange {
            workspace: Some(root.to_path_buf()),
            role: ROLE.into(),
            files: Vec::new(),
        };
        let asked = self
            .egress
            .embed(&self.ai, &exchange, &route, &[query.to_string()], token)?;
        let asked = small(asked.first().map_or(&[][..], Vec::as_slice));
        let hits = Self::closest(&db, root, &asked, limit)?;
        Ok(Some(Found {
            hits,
            missing,
            files,
        }))
    }

    fn closest(db: &Connection, root: &Path, asked: &[u8], limit: usize) -> Result<Vec<Hit>> {
        let mut best: Vec<Hit> = Vec::new();
        let mut collect = || -> rusqlite::Result<()> {
            let mut query = db.prepare("SELECT path, first, last, vector FROM pieces")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let vector = row.get_ref(3)?.as_blob()?;
                let Some(score) = alike(asked, vector) else {
                    continue;
                };
                if best.len() == limit && best.last().is_some_and(|last| last.score >= score) {
                    continue;
                }
                let count = |at: usize| -> rusqlite::Result<usize> {
                    Ok(usize::try_from(row.get::<_, i64>(at)?).unwrap_or(1))
                };
                let hit = Hit {
                    path: row.get(0)?,
                    first: count(1)?,
                    last: count(2)?,
                    score,
                    code: String::new(),
                };
                let at = best.partition_point(|other| other.score >= score);
                best.insert(at, hit);
                best.truncate(limit);
            }
            Ok(())
        };
        collect().map_err(|e| failed(&e))?;
        for hit in &mut best {
            hit.code = read(root, &hit.path)
                .map(|text| lines(&text, hit.first, hit.last))
                .unwrap_or_default();
        }
        Ok(best)
    }
}

/// The agent's tool, there once the user named a model.
#[derive(Debug)]
pub struct SearchMeaning(pub Arc<Meaning>);

#[derive(Deserialize)]
struct Input {
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

fn answer(found: Found) -> ToolAnswer {
    let mut text = found
        .hits
        .iter()
        .map(|hit| {
            format!(
                "## {}:{}-{}\n```\n{}\n```",
                hit.path, hit.first, hit.last, hit.code
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.is_empty() {
        text.push_str("(nothing found)");
    }
    if found.missing > 0 {
        text.push_str(&format!(
            "\n\n({} of {} files are not searched yet: calling this again goes on with them. \
             search_text reads all of them.)",
            found.missing, found.files
        ));
    }
    let mut files: Vec<String> = Vec::new();
    for hit in found.hits {
        if !files.contains(&hit.path) {
            files.push(hit.path);
        }
    }
    ToolAnswer {
        text,
        files,
        ..ToolAnswer::default()
    }
}

impl AgentTool for SearchMeaning {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: TOOL.into(),
                description: "Finds the parts of the project closest in meaning to a description \
                              of what they do, when you do not know what they are called: \"where \
                              orders are priced\", \"retry after a lost connection\". Answers \
                              each with its path, lines and code. Use search_text for exact words \
                              and names."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "minLength": 1 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": MOST_HITS }
                    },
                    "required": ["query"],
                    "additionalProperties": false
                }),
            },
            risk: Risk::Read,
        }
    }

    fn available(&self) -> bool {
        self.0.route(None).is_some()
    }

    fn run(&self, cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer> {
        let Input { query, limit } = serde_json::from_value(input.clone())
            .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))?;
        let tell = |done: usize, all: usize| {
            (cx.tell)(&[Progress {
                title: format!("{done} / {all}"),
                state: if done == all {
                    ProgressState::Done
                } else {
                    ProgressState::Running
                },
                doing: None,
            }]);
        };
        let limit = limit.unwrap_or(HITS).clamp(1, MOST_HITS);
        let found = self
            .0
            .search(cx.root, &query, limit, AGENT_TIME, cx.token, &tell)?
            .ok_or_else(|| Error::new("ai.not-configured").with("role", ROLE))?;
        Ok(answer(found))
    }
}

#[cfg(test)]
#[path = "ai_meaning_test.rs"]
mod tests;
