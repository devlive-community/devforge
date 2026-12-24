//! The words that are spelled right: an English Hunspell dictionary with its affixes applied,
//! and words programmers use. Case is not told apart.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const WORDS: &str = include_str!("../data/en_US.dic");
const AFFIXES: &str = include_str!("../data/en_US.aff");
const TECHNICAL: &str = include_str!("../data/technical.txt");

/// A way an ending or a beginning is put on a word.
struct Affix {
    prefix: bool,
    /// Whether it may be on a word together with one of the other side.
    crosses: bool,
    strip: String,
    add: String,
    /// What the word must end (or begin) with, a set of characters each.
    condition: Vec<(bool, Vec<char>)>,
}

impl Affix {
    fn apply(&self, word: &str) -> Option<String> {
        let chars: Vec<char> = word.chars().collect();
        let from = if self.prefix {
            0
        } else {
            chars.len().checked_sub(self.condition.len())?
        };
        let place = chars.get(from..from + self.condition.len())?;
        let fits = place
            .iter()
            .zip(&self.condition)
            .all(|(c, (not, set))| set.is_empty() || set.contains(c) != *not);
        if !fits {
            return None;
        }
        if self.prefix {
            Some(format!("{}{}", self.add, word.strip_prefix(&self.strip)?))
        } else {
            Some(format!("{}{}", word.strip_suffix(&self.strip)?, self.add))
        }
    }
}

/// `[^aeiou]y` as sets of characters; an empty set is any character.
fn condition(text: &str) -> Vec<(bool, Vec<char>)> {
    let mut sets = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '.' => sets.push((false, Vec::new())),
            '[' => {
                let set: Vec<char> = chars.by_ref().take_while(|c| *c != ']').collect();
                let not = set.first() == Some(&'^');
                sets.push((not, set.into_iter().skip(usize::from(not)).collect()));
            }
            c => sets.push((false, vec![c])),
        }
    }
    // A lone `.` asks nothing, not even for a character.
    if text == "." { Vec::new() } else { sets }
}

fn affixes(text: &str) -> HashMap<char, Vec<Affix>> {
    let mut found: HashMap<char, Vec<Affix>> = HashMap::new();
    let mut crossing: HashSet<char> = HashSet::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [kind @ ("PFX" | "SFX"), flag, rest @ ..] = parts.as_slice() else {
            continue;
        };
        let Some(flag) = flag.chars().next() else {
            continue;
        };
        match rest {
            // The first line of a flag: whether it crosses, and how many follow.
            [cross @ ("Y" | "N"), count] if count.parse::<usize>().is_ok() => {
                if *cross == "Y" {
                    crossing.insert(flag);
                }
            }
            [strip, add, rest @ ..] => found.entry(flag).or_default().push(Affix {
                prefix: *kind == "PFX",
                crosses: crossing.contains(&flag),
                strip: strip.trim_start_matches('0').to_string(),
                add: add.trim_start_matches('0').to_string(),
                condition: condition(rest.first().unwrap_or(&".")),
            }),
            _ => {}
        }
    }
    found
}

/// Every word of `words` with the endings and beginnings its flags allow, in lower case.
fn expand(words: &str, affix_text: &str) -> HashSet<String> {
    let affixes = affixes(affix_text);
    let mut all = HashSet::with_capacity(160_000);
    for line in words.lines().skip(1) {
        let (word, flags) = line.trim().split_once('/').unwrap_or((line.trim(), ""));
        if word.is_empty() {
            continue;
        }
        let of = |prefix: bool| {
            flags
                .chars()
                .filter_map(|flag| affixes.get(&flag))
                .flatten()
                .filter(move |affix| affix.prefix == prefix)
        };
        for before in of(true) {
            if let Some(begun) = before.apply(word) {
                for after in of(false).filter(|after| after.crosses && before.crosses) {
                    all.extend(after.apply(&begun).map(|w| w.to_lowercase()));
                }
                all.insert(begun.to_lowercase());
            }
        }
        all.extend(
            of(false)
                .filter_map(|after| after.apply(word))
                .map(|w| w.to_lowercase()),
        );
        all.insert(word.to_lowercase());
    }
    all
}

fn known() -> &'static HashSet<String> {
    static KNOWN: OnceLock<HashSet<String>> = OnceLock::new();
    KNOWN.get_or_init(|| {
        let mut all = expand(WORDS, AFFIXES);
        all.extend(TECHNICAL.split_whitespace().map(str::to_string));
        all
    })
}

/// What British spelling writes otherwise, as the American dictionary has it.
const BRITISH: [(&str, &str); 7] = [
    ("isation", "ization"),
    ("ise", "ize"),
    ("ising", "izing"),
    ("our", "or"),
    ("ll", "l"),
    ("tre", "ter"),
    ("tred", "tered"),
];

/// Whether the dictionary has `word`, given in lower case, spelled the American or the British
/// way.
pub fn has(word: &str) -> bool {
    known().contains(word)
        || BRITISH.iter().any(|(british, american)| {
            word.contains(british) && known().contains(&word.replacen(british, american, 1))
        })
}

/// The most words suggested for one.
const SUGGESTIONS: usize = 5;

/// Words `word` (in lower case) may have been meant to be, the likeliest first.
pub fn suggestions(word: &str) -> Vec<String> {
    let typed: Vec<char> = word.chars().collect();
    let mut found: Vec<(usize, bool, usize, &str)> = known()
        .iter()
        .filter(|candidate| !candidate.contains('\''))
        .filter_map(|candidate| {
            let chars: Vec<char> = candidate.chars().collect();
            let apart = chars.len().abs_diff(typed.len());
            if apart > 2 {
                return None;
            }
            let distance = distance(&typed, &chars);
            (distance <= 2).then_some((
                distance,
                chars.first() != typed.first(),
                apart,
                candidate.as_str(),
            ))
        })
        .collect();
    found.sort_unstable();
    // Words two changes away are only for those with none nearer.
    let nearest = found.first().map_or(0, |best| best.0);
    found
        .into_iter()
        .filter(|word| word.0 == nearest)
        .take(SUGGESTIONS)
        .map(|word| word.3.to_string())
        .collect()
}

/// How many letters are to be put in, left out, changed or swapped with the next.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut before = vec![0; b.len() + 1];
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j - 1] + same).min(last[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

#[cfg(test)]
#[path = "dictionary_test.rs"]
mod tests;
