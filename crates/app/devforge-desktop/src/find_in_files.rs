//! Find in files: a text or regular expression searched line by line through the files of the
//! window's project, optionally under one folder and only in files whose name fits a mask.
//!
//! Files open in an editor are searched as they are there, unsaved changes included; the
//! others are read from disk. Binary files, files that are not UTF-8 and files above the size
//! limit are skipped. Results stream to the caller in batches as they are found; the search
//! stops when it is cancelled or the match limit is reached.
//!
//! When the project's indexes are complete, the trigram index tells which files can hold a
//! match at all and only those are read; files open in an editor and files the index does
//! not know yet are always read. While the indexes are incomplete every file is read.
//!
//! `search/replacement` works the matches out as a change set, which the page shows and applies
//! as it does a refactoring's (see [`crate::refactorings`]).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, Result};
use devforge_index::TrigramQuery;
use devforge_protocol::Router;
use devforge_refactor::{ChangeSet, FileChange, Operation, TextChange};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::documents::Documents;
use crate::indexing::Indexing;
use crate::project_scan::is_own;
use crate::search::Search;
use crate::sessions::{from_value, to_value};

/// Files above this size are skipped.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// A search stops after this many matches.
pub const MAX_MATCHES: usize = 5_000;
/// Longest preview of a matched line, in UTF-16 units.
const PREVIEW_UNITS: usize = 240;
/// Context kept before the first match when a long line is cut, in characters.
const PREVIEW_LEAD: usize = 40;
/// Files with matches sent together at most.
const BATCH_FILES: usize = 64;
/// Longest wait before found results are sent.
const BATCH_WAIT: Duration = Duration::from_millis(100);
/// Bytes looked at to tell a binary file.
const BINARY_PROBE: usize = 8 * 1024;

/// What to look for and where.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FindQuery {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// File name patterns separated by commas, e.g. `*.java, !*Test.java`.
    pub mask: Option<String>,
    /// Absolute path of a folder in the project to search under.
    pub directory: Option<String>,
    /// Leave out hidden folders and those of dependencies and build output.
    pub own_only: bool,
    /// Absolute paths of the only files and folders to search; all of the project's without.
    pub paths: Option<Vec<String>>,
}

/// What to put in the place of what is found.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ReplaceQuery {
    #[serde(flatten)]
    find: FindQuery,
    /// With a regular expression, `$1` is a group, `$&` the match and `$$` a dollar sign;
    /// `\n`, `\t` and `\\` are a line break, a tab and a backslash.
    replacement: String,
}

/// The changes a replacement makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Replacement {
    pub change_set: ChangeSet,
    /// There are more matches than are replaced at once.
    pub limited: bool,
}

/// One line with matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineMatch {
    /// Zero-based line number.
    pub line: usize,
    /// The line, or the part of a long line around its first match, without leading spaces.
    pub preview: String,
    /// Where the preview starts in the line (UTF-16).
    pub preview_start: usize,
    /// Matched ranges in the line, `[start, end)` in UTF-16.
    pub ranges: Vec<[usize; 2]>,
}

/// A file's matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMatches {
    pub path: String,
    /// Path relative to the project root, with `/`.
    pub relative: String,
    pub lines: Vec<LineMatch>,
}

/// How a search ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub files: usize,
    pub matches: usize,
    /// Files looked at.
    pub searched: usize,
    /// The match limit stopped it.
    pub limited: bool,
    pub cancelled: bool,
}

/// The compiled query.
#[derive(Debug, Clone)]
pub struct Matcher(Regex);

impl Matcher {
    /// `search.pattern.invalid` (`pattern`) when the regular expression does not compile.
    pub fn new(query: &FindQuery) -> Result<Self> {
        let body = if query.regex {
            query.query.clone()
        } else {
            regex::escape(&query.query)
        };
        let pattern = if query.whole_word {
            format!(r"\b(?:{body})\b")
        } else {
            body
        };
        RegexBuilder::new(&pattern)
            .case_insensitive(!query.case_sensitive)
            .size_limit(1 << 22)
            .build()
            .map(Self)
            .map_err(|_| Error::new("search.pattern.invalid").with("pattern", &*query.query))
    }
}

/// File name patterns: a name fits when it matches an included pattern (or none are given)
/// and no excluded one (`!` prefix). `*` is any run of characters, `?` one character; case is
/// ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mask {
    include: Vec<Vec<char>>,
    exclude: Vec<Vec<char>>,
}

impl Mask {
    pub fn parse(text: &str) -> Self {
        let mut mask = Self::default();
        for part in text
            .split([',', ';'])
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            match part.strip_prefix('!') {
                Some(rest) if !rest.trim().is_empty() => {
                    mask.exclude
                        .push(rest.trim().to_lowercase().chars().collect());
                }
                Some(_) => {}
                None => mask.include.push(part.to_lowercase().chars().collect()),
            }
        }
        mask
    }

    pub fn fits(&self, name: &str) -> bool {
        let name: Vec<char> = name.to_lowercase().chars().collect();
        (self.include.is_empty() || self.include.iter().any(|p| glob(p, &name)))
            && !self.exclude.iter().any(|p| glob(p, &name))
    }
}

fn glob(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The preview of `line` and where it starts (UTF-16), given its first match at byte `first`.
fn preview(line: &str, first: usize) -> (String, usize) {
    if utf16_len(line) <= PREVIEW_UNITS {
        let trimmed = line.trim_start();
        let start = utf16_len(&line[..line.len() - trimmed.len()]);
        return (trimmed.trim_end().to_string(), start);
    }
    let lead_chars = line[..first].chars().count().saturating_sub(PREVIEW_LEAD);
    let begin = line
        .char_indices()
        .nth(lead_chars)
        .map_or(line.len(), |(i, _)| i);
    let mut units = 0;
    let mut end = begin;
    for (i, c) in line[begin..].char_indices() {
        if units + c.len_utf16() > PREVIEW_UNITS {
            break;
        }
        units += c.len_utf16();
        end = begin + i + c.len_utf8();
    }
    (line[begin..end].to_string(), utf16_len(&line[..begin]))
}

/// The lines of `text` that `matcher` matches, at most `budget` matches in all.
pub fn find_in_text(matcher: &Matcher, text: &str, budget: usize) -> Vec<LineMatch> {
    let mut found = Vec::new();
    let mut left = budget;
    for (number, raw) in text.split('\n').enumerate() {
        if left == 0 {
            break;
        }
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let mut ranges = Vec::new();
        let mut first = None;
        // UTF-16 position of `at` (bytes) in the line, advanced as matches go right.
        let (mut at, mut units) = (0, 0);
        for hit in matcher.0.find_iter(line) {
            if hit.is_empty() {
                continue;
            }
            units += utf16_len(&line[at..hit.start()]);
            let start = units;
            units += utf16_len(hit.as_str());
            at = hit.end();
            first.get_or_insert(hit.start());
            ranges.push([start, units]);
            left -= 1;
            if left == 0 {
                break;
            }
        }
        if let Some(first) = first {
            let (preview, preview_start) = preview(line, first);
            found.push(LineMatch {
                line: number,
                preview,
                preview_start,
                ranges,
            });
        }
    }
    found
}

/// What `replacement` puts in the place of `found`.
fn filled(replacement: &str, found: &regex::Captures<'_>) -> String {
    let mut text = String::new();
    let mut chars = replacement.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('$', Some('$')) => {
                chars.next();
                text.push('$');
            }
            ('$', Some('&')) => {
                chars.next();
                text.push_str(&found[0]);
            }
            ('$', Some(digit)) if digit.is_ascii_digit() => {
                chars.next();
                let mut group = digit.to_digit(10).unwrap_or(0) as usize;
                // `$12` is the twelfth group when there is one, else the first and a 2.
                if let Some(next) = chars.peek().and_then(|c| c.to_digit(10)) {
                    let longer = group * 10 + next as usize;
                    if group > 0 && longer < found.len() {
                        group = longer;
                        chars.next();
                    }
                }
                if group < found.len() {
                    text.push_str(found.get(group).map_or("", |m| m.as_str()));
                } else {
                    text.push('$');
                    text.push(digit);
                }
            }
            ('\\', Some(escaped @ ('n' | 't' | '\\'))) => {
                chars.next();
                text.push(match escaped {
                    'n' => '\n',
                    't' => '\t',
                    _ => '\\',
                });
            }
            _ => text.push(c),
        }
    }
    text
}

/// The replacements of what `matcher` finds in `text`, at most `budget`.
fn replace_in_text(
    matcher: &Matcher,
    text: &str,
    query: &ReplaceQuery,
    budget: usize,
) -> Vec<TextChange> {
    let mut changes = Vec::new();
    let mut start = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        for found in matcher.0.captures_iter(line) {
            if changes.len() == budget {
                return changes;
            }
            let Some(hit) = found.get(0).filter(|hit| !hit.is_empty()) else {
                continue;
            };
            let new = if query.find.regex {
                filled(&query.replacement, &found)
            } else {
                query.replacement.clone()
            };
            if new != hit.as_str() {
                changes.push(TextChange {
                    id: String::new(),
                    start: start + hit.start(),
                    end: start + hit.end(),
                    old: Some(hit.as_str().to_string()),
                    text: new,
                    category: devforge_refactor::Category::default(),
                });
            }
        }
        start += raw.len();
    }
    changes
}

/// The text of a file on disk, or `None` when it is too big, binary or not UTF-8.
pub(crate) fn read_text(path: &Path) -> Option<String> {
    if std::fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

/// Where a search runs: the project and its files, and how to read one.
pub struct Scope<'a> {
    pub root: &'a Path,
    /// Paths relative to the root, with `/`, and file names.
    pub files: &'a [(String, String)],
    /// The text of an open document, if the file is open.
    pub open_text: &'a dyn Fn(&Path) -> Option<String>,
}

/// `path` relative to `root` with `/`, empty for the root itself; `None` outside it.
fn relative_to(root: &Path, path: &str) -> Option<String> {
    let relative = Path::new(path).strip_prefix(root).ok()?;
    Some(relative.to_string_lossy().replace('\\', "/"))
}

fn is_under(relative: &str, folder: &str) -> bool {
    folder.is_empty()
        || relative
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Hands `read` the files of `scope` that `query` is about, with their texts, until it gives
/// `false`; gives `false` when `token` was cancelled.
fn each_file(
    scope: &Scope<'_>,
    query: &FindQuery,
    token: &CancellationToken,
    read: &mut dyn FnMut(&str, &Path, &str) -> bool,
) -> Result<bool> {
    let mask = query.mask.as_deref().map(Mask::parse).unwrap_or_default();
    let folder = match query.directory.as_deref().filter(|d| !d.is_empty()) {
        Some(directory) => relative_to(scope.root, directory)
            .ok_or_else(|| Error::new("search.directory.outside").with("path", directory))?,
        None => String::new(),
    };
    let only: Option<Vec<String>> = query.paths.as_ref().map(|paths| {
        paths
            .iter()
            .filter_map(|path| relative_to(scope.root, path))
            .collect()
    });
    for (relative, name) in scope.files {
        if token.is_cancelled() {
            return Ok(false);
        }
        if !is_under(relative, &folder)
            || !mask.fits(name)
            || (query.own_only && !is_own(relative))
            || only
                .as_ref()
                .is_some_and(|only| !only.iter().any(|path| is_under(relative, path)))
        {
            continue;
        }
        let path = scope.root.join(relative);
        let Some(text) = (scope.open_text)(&path).or_else(|| read_text(&path)) else {
            continue;
        };
        if !read(relative, &path, &text) {
            break;
        }
    }
    Ok(true)
}

/// The change set that replaces what `query` finds in `scope`.
fn replacement(
    scope: &Scope<'_>,
    query: &ReplaceQuery,
    token: &CancellationToken,
) -> Result<Replacement> {
    let mut result = Replacement {
        change_set: ChangeSet::default(),
        limited: false,
    };
    if query.find.query.is_empty() {
        return Ok(result);
    }
    let matcher = Matcher::new(&query.find)?;
    let mut left = MAX_MATCHES;
    each_file(scope, &query.find, token, &mut |_, path, text| {
        let edits = replace_in_text(&matcher, text, query, left);
        left -= edits.len();
        if !edits.is_empty() {
            result.change_set.changes.push(FileChange {
                id: String::new(),
                path: path.to_path_buf(),
                operation: Operation::Edit { edits },
            });
        }
        left > 0
    })?;
    token.check()?;
    result.limited = left == 0;
    Ok(result)
}

/// Runs `query` over `scope`, handing found files to `emit` in batches.
pub fn find(
    scope: &Scope<'_>,
    query: &FindQuery,
    token: &CancellationToken,
    emit: &mut dyn FnMut(Vec<FileMatches>),
) -> Result<Summary> {
    let mut summary = Summary::default();
    if query.query.is_empty() {
        return Ok(summary);
    }
    let matcher = Matcher::new(query)?;
    let mut batch = Vec::new();
    let mut sent = Instant::now();
    let done = each_file(scope, query, token, &mut |relative, path, text| {
        summary.searched += 1;
        let lines = find_in_text(&matcher, text, MAX_MATCHES - summary.matches);
        if !lines.is_empty() {
            summary.files += 1;
            summary.matches += lines.iter().map(|l| l.ranges.len()).sum::<usize>();
            batch.push(FileMatches {
                path: path.display().to_string(),
                relative: relative.to_string(),
                lines,
            });
        }
        if !batch.is_empty() && (batch.len() >= BATCH_FILES || sent.elapsed() >= BATCH_WAIT) {
            emit(std::mem::take(&mut batch));
            sent = Instant::now();
        }
        summary.limited = summary.matches >= MAX_MATCHES;
        !summary.limited
    })?;
    summary.cancelled = !done;
    if !batch.is_empty() {
        emit(batch);
    }
    Ok(summary)
}

/// The trigrams a match of `query` must hold, or `None` when the query cannot be read.
fn trigram_query(query: &FindQuery) -> Option<TrigramQuery> {
    let body = if query.regex {
        query.query.clone()
    } else {
        regex::escape(&query.query)
    };
    TrigramQuery::regex(&body, query.case_sensitive).ok()
}

/// Serves `search/findInFiles` over the project of a window.
#[derive(Debug)]
pub struct FindInFiles {
    search: Arc<Search>,
    documents: Arc<Documents>,
    indexing: OnceLock<Arc<Indexing>>,
}

impl FindInFiles {
    pub fn new(search: Arc<Search>, documents: Arc<Documents>) -> Self {
        Self {
            search,
            documents,
            indexing: OnceLock::new(),
        }
    }

    /// The projects' indexes, whose trigrams narrow the files read.
    pub fn set_indexing(&self, indexing: Arc<Indexing>) {
        let _ = self.indexing.set(indexing);
    }

    /// Those of `files` (relative to `root`) that can hold a match of `query`, or `None` to
    /// read them all: no indexes, incomplete ones, or a query that pins down no trigram.
    fn narrowed(
        &self,
        root: &Path,
        files: &[(String, String)],
        query: &FindQuery,
    ) -> Option<Vec<(String, String)>> {
        let indexing = self.indexing.get()?;
        let trigrams = trigram_query(query)?;
        if trigrams == TrigramQuery::All {
            return None;
        }
        let open: HashSet<PathBuf> = self
            .documents
            .open_documents()
            .into_iter()
            .map(|document| PathBuf::from(document.path))
            .collect();
        indexing
            .read(root, |index| {
                if index.is_dumb() {
                    return None;
                }
                let candidates = trigrams.candidates(index.indexes()).ok()??;
                Some(
                    files
                        .iter()
                        .filter(|(relative, _)| {
                            let path = root.join(relative);
                            open.contains(&path)
                                || index
                                    .file_id(&path)
                                    .is_none_or(|file| candidates.contains(file.raw()))
                        })
                        .cloned()
                        .collect(),
                )
            })
            .flatten()
    }

    /// Gives `act` the project of `window` with the files that can hold a match of `query`, open
    /// ones read by `text`; `search.project.none` when it has none.
    fn within<T>(
        &self,
        window: &str,
        query: &FindQuery,
        text: &dyn Fn(&Path) -> Option<String>,
        act: impl FnOnce(&Scope<'_>) -> Result<T>,
    ) -> Result<T> {
        let (root, files) = self
            .search
            .project_files(window)
            .ok_or_else(|| Error::new("search.project.none"))?;
        let narrowed = if query.query.is_empty() {
            None
        } else {
            self.narrowed(&root, &files, query)
        };
        act(&Scope {
            root: &root,
            files: narrowed.as_deref().unwrap_or(&files),
            open_text: text,
        })
    }

    /// Runs `query` in the project of `window`; `search.project.none` when it has none.
    pub fn run(
        &self,
        window: &str,
        query: &FindQuery,
        token: &CancellationToken,
        emit: &mut dyn FnMut(Vec<FileMatches>),
    ) -> Result<Summary> {
        let text = |path: &Path| self.documents.text_of(path);
        self.within(window, query, &text, |scope| {
            find(scope, query, token, emit)
        })
    }

    /// The changes that replace what `query` finds in the project of `window`.
    fn replace(
        &self,
        window: &str,
        query: &ReplaceQuery,
        token: &CancellationToken,
    ) -> Result<Replacement> {
        // The very text the change set is applied to: a byte order mark counts there.
        let text = |path: &Path| {
            self.documents
                .text_of(path)
                .or_else(|| read_text(path).and_then(|_| self.documents.disk_text(path)))
        };
        self.within(window, &query.find, &text, |scope| {
            replacement(scope, query, token)
        })
    }

    /// Adds `search/findInFiles` for `window` to `router`: results stream as
    /// `{files: FileMatches[]}` chunks, the answer is the [`Summary`]; and `search/replacement`,
    /// which answers a [`Replacement`].
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("search/findInFiles", move |params, context| {
            let query: FindQuery = from_value(params)?;
            let mut seq = 0;
            let summary = this.run(&label, &query, &context.token, &mut |files| {
                // A chunk that cannot be sent means the page went away; the token stops us.
                let _ = context.stream(seq, json!({ "files": files }), false);
                seq += 1;
            })?;
            to_value(&summary)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("search/replacement", move |params, context| {
            let query: ReplaceQuery = from_value(params)?;
            to_value(&this.replace(&label, &query, &context.token)?)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "find_in_files_test.rs"]
mod tests;
