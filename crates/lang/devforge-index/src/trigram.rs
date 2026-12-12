//! The trigram index: for each run of three bytes, the files whose text holds it. A search
//! for a text or a regular expression asks it which files can match at all, and reads only
//! those.
//!
//! Trigrams are taken from the bytes of a file's text with ASCII letters lowercased, so one
//! index serves searches that ignore case and searches that do not (the files it gives are
//! then read and matched exactly). Files with a zero byte in their first 8 KiB count as
//! binary and give none.
//!
//! A query is a tree of trigrams: [`TrigramQuery::literal`] needs every trigram of the text;
//! [`TrigramQuery::regex`] needs the trigrams of the texts every match must contain, with
//! alternatives where the expression has them. What it cannot pin down (a class of
//! characters, an optional part, a text shorter than three bytes) asks nothing, so the files
//! it gives always include every file that matches.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use devforge_base::{Error, Result};
use regex_syntax::hir::{Class, Hir, HirKind};
use roaring::RoaringBitmap;

use crate::file_index::Entries;
use crate::indexes::{FileIndexer, FileIndexes, IndexInput};

/// The id of the trigram index.
pub const TRIGRAMS: &str = "trigrams";
/// Bytes looked at to tell a binary file.
const BINARY_PROBE: usize = 8 * 1024;

/// Reads the trigrams of text files.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrigramIndexer;

impl FileIndexer for TrigramIndexer {
    fn id(&self) -> &str {
        TRIGRAMS
    }

    fn version(&self) -> u32 {
        1
    }

    fn accepts(&self, _path: &Path) -> bool {
        true
    }

    /// Taking the trigrams of a text is about as fast as reading them back.
    fn cacheable(&self) -> bool {
        false
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        trigrams(input.content)
            .into_iter()
            .map(|trigram| (trigram.to_vec(), Vec::new()))
            .collect()
    }
}

/// The trigrams of `content` in order, none for a binary file.
pub fn trigrams(content: &[u8]) -> Vec<[u8; 3]> {
    let probe = &content[..content.len().min(BINARY_PROBE)];
    if probe.contains(&0) {
        return Vec::new();
    }
    let mut codes: Vec<u32> = content
        .windows(3)
        .map(|w| {
            u32::from(w[0].to_ascii_lowercase()) << 16
                | u32::from(w[1].to_ascii_lowercase()) << 8
                | u32::from(w[2].to_ascii_lowercase())
        })
        .collect();
    codes.sort_unstable();
    codes.dedup();
    codes
        .into_iter()
        .map(|code| [(code >> 16) as u8, (code >> 8) as u8, code as u8])
        .collect()
}

/// Which files a search can match in: the trigrams their text must hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrigramQuery {
    /// Any file.
    All,
    Trigram([u8; 3]),
    /// Files matching every part.
    And(Vec<TrigramQuery>),
    /// Files matching any part.
    Or(Vec<TrigramQuery>),
}

impl TrigramQuery {
    /// Files that can hold `text`.
    pub fn literal(text: &str) -> Self {
        Self::of_bytes(text.as_bytes())
    }

    /// Files that can hold a match of the regular expression `pattern`;
    /// `index.regex-invalid` (`reason`) when it is not one.
    pub fn regex(pattern: &str, case_sensitive: bool) -> Result<Self> {
        let hir = regex_syntax::ParserBuilder::new()
            .case_insensitive(!case_sensitive)
            .build()
            .parse(pattern)
            .map_err(|e| Error::new("index.regex-invalid").with("reason", e.to_string()))?;
        Ok(Self::of_hir(&hir))
    }

    fn of_bytes(bytes: &[u8]) -> Self {
        let set: BTreeSet<[u8; 3]> = bytes
            .windows(3)
            .map(|w| {
                [
                    w[0].to_ascii_lowercase(),
                    w[1].to_ascii_lowercase(),
                    w[2].to_ascii_lowercase(),
                ]
            })
            .collect();
        Self::and(set.into_iter().map(Self::Trigram).collect())
    }

    fn of_hir(hir: &Hir) -> Self {
        match hir.kind() {
            HirKind::Literal(literal) => Self::of_bytes(&literal.0),
            HirKind::Class(class) => match single(class) {
                Some(bytes) => Self::of_bytes(&bytes),
                None => Self::All,
            },
            HirKind::Capture(capture) => Self::of_hir(&capture.sub),
            HirKind::Repetition(repetition) if repetition.min > 0 => Self::of_hir(&repetition.sub),
            HirKind::Alternation(branches) => Self::or(branches.iter().map(Self::of_hir).collect()),
            HirKind::Concat(parts) => {
                // Literal parts in a row make one text; the trigrams across them count too.
                let mut needs = Vec::new();
                let mut run = Vec::new();
                for part in parts {
                    match literal_bytes(part) {
                        Some(bytes) => run.extend_from_slice(&bytes),
                        None => {
                            needs.push(Self::of_bytes(&std::mem::take(&mut run)));
                            needs.push(Self::of_hir(part));
                        }
                    }
                }
                needs.push(Self::of_bytes(&run));
                Self::and(needs)
            }
            _ => Self::All,
        }
    }

    fn and(parts: Vec<Self>) -> Self {
        let mut flat = Vec::new();
        for part in parts {
            match part {
                Self::All => {}
                Self::And(inner) => flat.extend(inner),
                other => flat.push(other),
            }
        }
        flat.dedup();
        match flat.len() {
            0 => Self::All,
            1 => flat.pop().unwrap_or(Self::All),
            _ => Self::And(flat),
        }
    }

    fn or(parts: Vec<Self>) -> Self {
        let mut flat = Vec::new();
        for part in parts {
            match part {
                Self::All => return Self::All,
                Self::Or(inner) => flat.extend(inner),
                other => flat.push(other),
            }
        }
        match flat.len() {
            0 => Self::All,
            1 => flat.pop().unwrap_or(Self::All),
            _ => Self::Or(flat),
        }
    }

    /// The files that can match, from the trigram index of `indexes`; `None` for any file.
    pub fn candidates(&self, indexes: &FileIndexes) -> Result<Option<RoaringBitmap>> {
        let mut seen = HashMap::new();
        self.files(&mut |trigram| {
            if let Some(files) = seen.get(trigram) {
                return Ok(Clone::clone(files));
            }
            let files: RoaringBitmap = indexes
                .get(TRIGRAMS, trigram)?
                .into_iter()
                .map(|(file, _)| file.raw())
                .collect();
            seen.insert(*trigram, files.clone());
            Ok(files)
        })
    }

    /// The files that can match, `lookup` giving the files of a trigram; `None` for any file.
    pub fn files(
        &self,
        lookup: &mut impl FnMut(&[u8; 3]) -> Result<RoaringBitmap>,
    ) -> Result<Option<RoaringBitmap>> {
        Ok(match self {
            Self::All => None,
            Self::Trigram(trigram) => Some(lookup(trigram)?),
            Self::And(parts) => {
                let mut result: Option<RoaringBitmap> = None;
                for part in parts {
                    if let Some(files) = part.files(lookup)? {
                        let narrowed = match result {
                            Some(so_far) => so_far & files,
                            None => files,
                        };
                        if narrowed.is_empty() {
                            return Ok(Some(narrowed));
                        }
                        result = Some(narrowed);
                    }
                }
                result
            }
            Self::Or(parts) => {
                let mut result = RoaringBitmap::new();
                for part in parts {
                    match part.files(lookup)? {
                        Some(files) => result |= files,
                        None => return Ok(None),
                    }
                }
                Some(result)
            }
        })
    }
}

/// The bytes a part of a concatenation stands for, when it stands for exactly one text.
fn literal_bytes(hir: &Hir) -> Option<Vec<u8>> {
    match hir.kind() {
        HirKind::Literal(literal) => Some(literal.0.to_vec()),
        HirKind::Class(class) => single(class),
        _ => None,
    }
}

/// The one text a class matches in the index: a single character, or a letter in both
/// cases (which the index does not tell apart, when it is ASCII).
fn single(class: &Class) -> Option<Vec<u8>> {
    match class {
        Class::Unicode(unicode) => {
            let mut chars = Vec::new();
            for range in unicode.ranges() {
                if range.end() as u32 - range.start() as u32 > 2 {
                    return None;
                }
                for code in range.start() as u32..=range.end() as u32 {
                    chars.push(char::from_u32(code)?);
                }
            }
            if let [only] = chars[..] {
                return Some(only.to_string().into_bytes());
            }
            let lower: BTreeSet<char> = chars
                .iter()
                .map(|c| c.to_lowercase().next().unwrap_or(*c))
                .collect();
            match lower.into_iter().collect::<Vec<_>>()[..] {
                [folded] if folded.is_ascii() => Some(vec![folded as u8]),
                _ => None,
            }
        }
        Class::Bytes(bytes) => {
            let all: BTreeSet<u8> = bytes
                .ranges()
                .iter()
                .flat_map(|r| r.start()..=r.end())
                .map(|b| b.to_ascii_lowercase())
                .collect();
            match all.into_iter().collect::<Vec<_>>()[..] {
                [only] => Some(vec![only]),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
#[path = "trigram_test.rs"]
mod tests;
