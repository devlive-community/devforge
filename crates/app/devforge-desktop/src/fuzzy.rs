//! Fuzzy matching for search: the query's characters must appear in the candidate in order,
//! ignoring case. Matches score higher when characters are consecutive, start words
//! (`file_name`, `FileName`, `file-name`, `a/b`), or start the candidate.

/// A match: its score (higher is better) and the matched character positions in the
/// candidate, as UTF-16 offsets for highlighting in the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub score: i64,
    pub positions: Vec<usize>,
}

const CONSECUTIVE: i64 = 15;
const WORD_START: i64 = 12;
const FIRST_CHARACTER: i64 = 8;
const MATCH: i64 = 1;
/// Per character skipped before the first match or between matches.
const GAP: i64 = 1;

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\' | '_' | '-' | '.' | ' ' | ':')
}

/// Whether position `i` starts a word.
fn word_start(chars: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let previous = chars[i - 1];
    let current = chars[i];
    is_separator(previous) || (previous.is_lowercase() && current.is_uppercase())
}

/// Matches `query` against `candidate`; `None` if some query character is missing. An empty
/// query matches everything with score 0.
pub fn fuzzy_match(query: &str, candidate: &str) -> Option<Match> {
    Query::new(query).find(candidate)
}

/// A query to match many candidates against.
#[derive(Debug, Clone)]
pub struct Query {
    wanted: Vec<char>,
}

fn lowered(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

impl Query {
    pub fn new(query: &str) -> Self {
        Self {
            wanted: query
                .chars()
                .filter(|c| !c.is_whitespace())
                .map(lowered)
                .collect(),
        }
    }

    /// Matches `candidate` as [`fuzzy_match`] does.
    pub fn find(&self, candidate: &str) -> Option<Match> {
        if self.wanted.is_empty() {
            return Some(Match {
                score: 0,
                positions: Vec::new(),
            });
        }
        // Most candidates are none: told without taking them apart.
        let mut rest = candidate.chars().map(lowered);
        if !self.wanted.iter().all(|w| rest.any(|c| c == *w)) {
            return None;
        }
        aligned(&self.wanted, candidate)
    }
}

fn aligned(wanted: &[char], candidate: &str) -> Option<Match> {
    let chars: Vec<char> = candidate.chars().collect();
    let lower: Vec<char> = chars.iter().copied().map(lowered).collect();

    // Greedy from the left would miss better alignments ("fb" in "foo/bar" should take the
    // word start "b"); choose each next character preferring a word start before the next
    // occurrence of the following one, else the earliest occurrence.
    let mut positions = Vec::with_capacity(wanted.len());
    let mut from = 0;
    for (k, w) in wanted.iter().enumerate() {
        let first = (from..lower.len()).find(|&i| lower[i] == *w)?;
        // Look ahead for a word start of the same character that still leaves room for the rest.
        let rest = &wanted[k + 1..];
        let better = (first..lower.len())
            .filter(|&i| lower[i] == *w && word_start(&chars, i))
            .find(|&i| fits(&lower, i + 1, rest));
        let chosen = match better {
            Some(i) if positions.last().is_none_or(|&p: &usize| p + 1 != first) => i,
            _ => first,
        };
        positions.push(chosen);
        from = chosen + 1;
    }

    let mut score = 0;
    let mut previous: Option<usize> = None;
    for &i in &positions {
        score += MATCH;
        if word_start(&chars, i) {
            score += WORD_START;
        }
        if i == 0 {
            score += FIRST_CHARACTER;
        }
        match previous {
            Some(p) if p + 1 == i => score += CONSECUTIVE,
            Some(p) => score -= GAP * (i - p - 1).min(10) as i64,
            None => score -= GAP * i.min(10) as i64,
        }
        previous = Some(i);
    }
    // Shorter candidates win ties.
    score -= (chars.len() as i64) / 16;

    let mut utf16 = Vec::with_capacity(chars.len() + 1);
    let mut offset = 0;
    for c in &chars {
        utf16.push(offset);
        offset += c.len_utf16();
    }
    Some(Match {
        score,
        positions: positions.into_iter().map(|i| utf16[i]).collect(),
    })
}

/// Whether `rest` appears in order in `lower` from `from`.
fn fits(lower: &[char], from: usize, rest: &[char]) -> bool {
    let mut i = from;
    for w in rest {
        match (i..lower.len()).find(|&j| lower[j] == *w) {
            Some(j) => i = j + 1,
            None => return false,
        }
    }
    true
}

#[cfg(test)]
#[path = "fuzzy_test.rs"]
mod tests;
