//! The id index: which files hold a word that may name something, and where in them it stands
//! (in code, in a comment, in a string, or in a file of no known language). Searches for the
//! uses of a name read it to keep to the files that hold the name where uses can be.
//!
//! The index knows no language of its own: it is built with the [`IdSyntax`] of each language
//! (its comments and strings) and the file names that are of it, and reads every file with the
//! one of its language. A word is a run of ASCII letters and digits, of the characters the
//! language adds (`_` unless it says otherwise) and of non-ASCII characters, that does not
//! start with a digit.

use std::path::Path;

use devforge_base::path::file_name_is;
use devforge_base::{FileId, Result};
use sha2::{Digest, Sha256};

use crate::file_index::Entries;
use crate::indexes::{FileIndexer, FileIndexes, IndexInput};

/// The id of the index.
pub const IDS: &str = "ids";
/// The version of how the index reads files; the languages it is built with count too.
const VERSION: u32 = 1;
/// A zero byte in a file's first bytes makes it binary: it holds no word.
const BINARY_PROBE: usize = 8 * 1024;
/// Longer words are left out.
const MAX_WORD: usize = 128;

/// Where a word stands, as bits: a file's value for a word holds each place it stands in.
pub mod place {
    /// In code.
    pub const CODE: u8 = 1;
    /// In a comment.
    pub const COMMENT: u8 = 2;
    /// In a string.
    pub const STRING: u8 = 4;
    /// In a file of no known language.
    pub const TEXT: u8 = 8;
    /// Anywhere.
    pub const ANY: u8 = CODE | COMMENT | STRING | TEXT;
}

/// How comments and strings are written in a language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdSyntax {
    /// What starts a comment that runs to the end of the line, such as `//`.
    pub line_comments: Vec<String>,
    /// What starts and ends a comment, such as `/*` and `*/`.
    pub block_comments: Vec<(String, String)>,
    /// What starts and ends a string, such as `"`; one of a single character also ends at the
    /// end of the line.
    pub strings: Vec<String>,
    /// The character that keeps the next one from ending a string, such as `\`.
    pub escape: Option<u8>,
    /// The ASCII characters besides letters and digits that words hold.
    pub word_chars: Vec<u8>,
}

/// A language as the index reads it: the file names that are of it, and its syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdLanguage {
    /// File name endings, such as `.java`, matched ignoring ASCII case.
    pub extensions: Vec<String>,
    /// Whole file names (`Dockerfile`, or `Dockerfile.*`), matched ignoring ASCII case.
    pub filenames: Vec<String>,
    pub syntax: IdSyntax,
}

impl IdLanguage {
    /// Whether the file at `path` is of the language, by its name.
    pub fn is_of(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        let named = |f: &String| file_name_is(&f.to_ascii_lowercase(), &name);
        let ends = |e: &String| name.ends_with(&e.to_ascii_lowercase());
        self.filenames.iter().any(named) || self.extensions.iter().any(ends)
    }
}

/// Indexes the words of every text file, each with the places it stands in (see [`place`]).
#[derive(Debug, Clone)]
pub struct IdIndexer {
    languages: Vec<Prepared>,
    version: u32,
}

impl IdIndexer {
    /// The index for files of `languages`; a file of two takes the first.
    pub fn new(languages: Vec<IdLanguage>) -> Self {
        let mut hash = Sha256::new();
        hash.update(VERSION.to_le_bytes());
        for language in &languages {
            describe(&mut hash, language);
        }
        let digest = hash.finalize();
        let version = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
        Self {
            languages: languages.into_iter().map(Prepared::new).collect(),
            version,
        }
    }

    /// The syntax of the file at `path`, if it is of a known language.
    fn syntax_of(&self, path: &Path) -> Option<&Prepared> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        self.languages.iter().find(|language| {
            language.filenames.iter().any(|f| file_name_is(f, &name))
                || language
                    .extensions
                    .iter()
                    .any(|e| name.ends_with(e.as_str()))
        })
    }
}

impl FileIndexer for IdIndexer {
    fn id(&self) -> &str {
        IDS
    }

    fn version(&self) -> u32 {
        self.version
    }

    fn accepts(&self, _path: &Path) -> bool {
        true
    }

    /// Reading the words of a text is about as fast as reading them back, and what is kept
    /// would outgrow the index.
    fn cacheable(&self) -> bool {
        false
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        let mut found = Entries::new();
        let probe = &input.content[..input.content.len().min(BINARY_PROBE)];
        if probe.contains(&0) {
            return found;
        }
        let mut add = |word: &[u8], place: u8| {
            let value = found.entry(word.to_vec()).or_insert_with(|| vec![0]);
            value[0] |= place;
        };
        match self.syntax_of(input.path) {
            Some(syntax) => syntax.scan(input.content, &mut add),
            None => words(
                input.content,
                &Prepared::DEFAULT_WORD_CHARS,
                place::TEXT,
                &mut add,
            ),
        }
        found
    }
}

/// The files that hold `id` in one of `places` (bits of [`place`]), with the places it stands
/// in each; none when the indexes have no id index.
pub fn files_with_id(indexes: &FileIndexes, id: &str, places: u8) -> Result<Vec<(FileId, u8)>> {
    if !indexes.has(IDS) {
        return Ok(Vec::new());
    }
    Ok(indexes
        .get(IDS, id.as_bytes())?
        .into_iter()
        .filter_map(|(file, value)| {
            let found = value.first().copied().unwrap_or(0) & places;
            (found != 0).then_some((file, found))
        })
        .collect())
}

/// Feeds what makes `language` read files as it does to `hash`.
fn describe(hash: &mut Sha256, language: &IdLanguage) {
    let mut part = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    let syntax = &language.syntax;
    let lists: [&[String]; 4] = [
        &language.extensions,
        &language.filenames,
        &syntax.line_comments,
        &syntax.strings,
    ];
    for list in lists {
        part(&(list.len() as u64).to_le_bytes());
        for item in list {
            part(item.as_bytes());
        }
    }
    part(&(syntax.block_comments.len() as u64).to_le_bytes());
    for (open, close) in &syntax.block_comments {
        part(open.as_bytes());
        part(close.as_bytes());
    }
    part(&syntax.escape.map_or_else(Vec::new, |e| vec![e]));
    part(&syntax.word_chars);
}

/// What starts something in code that is not code.
#[derive(Debug, Clone)]
enum Opener {
    LineComment,
    BlockComment(Vec<u8>),
    String(Vec<u8>),
}

/// A language ready to scan: its names lowercased, and what opens its comments and strings,
/// longest first.
#[derive(Debug, Clone)]
struct Prepared {
    extensions: Vec<String>,
    filenames: Vec<String>,
    openers: Vec<(Vec<u8>, Opener)>,
    /// Whether a byte starts an opener.
    starts: [bool; 256],
    escape: Option<u8>,
    word_chars: [bool; 256],
}

impl Prepared {
    const DEFAULT_WORD_CHARS: [bool; 256] = word_table(b"_");

    fn new(language: IdLanguage) -> Self {
        let syntax = language.syntax;
        let mut openers: Vec<(Vec<u8>, Opener)> = Vec::new();
        for open in syntax.line_comments {
            openers.push((open.into_bytes(), Opener::LineComment));
        }
        for (open, close) in syntax.block_comments {
            openers.push((open.into_bytes(), Opener::BlockComment(close.into_bytes())));
        }
        for delimiter in syntax.strings {
            let bytes = delimiter.into_bytes();
            openers.push((bytes.clone(), Opener::String(bytes)));
        }
        openers.retain(|(open, _)| !open.is_empty());
        openers.sort_by_key(|(open, _)| std::cmp::Reverse(open.len()));
        let mut starts = [false; 256];
        for (open, _) in &openers {
            starts[open[0] as usize] = true;
        }
        let word_chars = if syntax.word_chars.is_empty() {
            Self::DEFAULT_WORD_CHARS
        } else {
            word_table(&syntax.word_chars)
        };
        let lower = |names: Vec<String>| names.iter().map(|n| n.to_ascii_lowercase()).collect();
        Self {
            extensions: lower(language.extensions),
            filenames: lower(language.filenames),
            openers,
            starts,
            escape: syntax.escape,
            word_chars,
        }
    }

    /// Feeds each word of `content` to `add` with the place it stands in.
    fn scan(&self, content: &[u8], add: &mut impl FnMut(&[u8], u8)) {
        let mut at = 0;
        let mut code_from = 0;
        while at < content.len() {
            let opener = if self.starts[content[at] as usize] {
                self.openers
                    .iter()
                    .find(|(open, _)| content[at..].starts_with(open))
            } else {
                None
            };
            let Some((open, opener)) = opener else {
                at += 1;
                continue;
            };
            // A word running into the opener, as `a` in `a//`, ends there.
            if is_word_byte(&self.word_chars, content[at]) && at > code_from {
                let before = content[at - 1];
                if is_word_byte(&self.word_chars, before) {
                    at += 1;
                    continue;
                }
            }
            words(&content[code_from..at], &self.word_chars, place::CODE, add);
            let inside = at + open.len();
            let (body, end) = match opener {
                Opener::LineComment => {
                    let end = find(content, inside, b"\n").unwrap_or(content.len());
                    ((inside, end), end)
                }
                Opener::BlockComment(close) => match find(content, inside, close) {
                    Some(end) => ((inside, end), end + close.len()),
                    None => ((inside, content.len()), content.len()),
                },
                Opener::String(close) => {
                    let end = self.string_end(content, inside, close);
                    ((inside, end), (end + close.len()).min(content.len()))
                }
            };
            let place = match opener {
                Opener::String(_) => place::STRING,
                _ => place::COMMENT,
            };
            words(&content[body.0..body.1], &self.word_chars, place, add);
            at = end;
            code_from = end;
        }
        words(&content[code_from..], &self.word_chars, place::CODE, add);
    }

    /// Where the string whose text starts at `from` ends: at `close`, at the end of the line
    /// for a delimiter of one character, or at the end of the content.
    fn string_end(&self, content: &[u8], from: usize, close: &[u8]) -> usize {
        let mut at = from;
        while at < content.len() {
            if Some(content[at]) == self.escape {
                at += 2;
                continue;
            }
            if content[at..].starts_with(close) || (close.len() == 1 && content[at] == b'\n') {
                return at;
            }
            at += 1;
        }
        content.len()
    }
}

const fn word_table(extra: &[u8]) -> [bool; 256] {
    let mut table = [false; 256];
    let mut at = 0;
    while at < 256 {
        let byte = at as u8;
        table[at] = byte.is_ascii_alphanumeric() || byte >= 0x80;
        at += 1;
    }
    let mut at = 0;
    while at < extra.len() {
        if extra[at].is_ascii() {
            table[extra[at] as usize] = true;
        }
        at += 1;
    }
    table
}

fn is_word_byte(table: &[bool; 256], byte: u8) -> bool {
    table[byte as usize]
}

/// Feeds the words of `text` to `add` with `place`.
fn words(text: &[u8], table: &[bool; 256], place: u8, add: &mut impl FnMut(&[u8], u8)) {
    let mut at = 0;
    while at < text.len() {
        if !is_word_byte(table, text[at]) {
            at += 1;
            continue;
        }
        let start = at;
        while at < text.len() && is_word_byte(table, text[at]) {
            at += 1;
        }
        let word = &text[start..at];
        if word.len() <= MAX_WORD && is_name(word) {
            add(word, place);
        }
    }
}

/// Whether `word` may name something: whole UTF-8, starting with no digit, and starting with a
/// letter when not with ASCII.
fn is_name(word: &[u8]) -> bool {
    match word[0] {
        b'0'..=b'9' => false,
        byte if byte.is_ascii() => true,
        _ => std::str::from_utf8(word)
            .ok()
            .and_then(|text| text.chars().next())
            .is_some_and(char::is_alphabetic),
    }
}

/// Where `needle` first stands in `content` from `from`.
fn find(content: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= content.len() {
        return None;
    }
    content[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| at + from)
}

#[cfg(test)]
#[path = "ids_test.rs"]
mod tests;
