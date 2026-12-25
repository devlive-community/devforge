//! Code that is in the project more than once: runs of statements and of members that are the
//! same, white space and comments aside.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use devforge_java_syntax::kinds::*;
use devforge_java_syntax::{SyntaxKind, SyntaxNode};

use crate::tree::{self, Span};

/// A statement or a member.
#[derive(Debug, Clone, Copy)]
pub struct Item {
    hash: u64,
    /// How many words it has.
    size: usize,
    span: Span,
}

/// The items of a file: a list for each block and class.
pub type Lists = Vec<Vec<Item>>;

/// Reads the items of the file `root`; `alike` has names and values not matter.
pub fn read(root: &SyntaxNode, alike: bool) -> Lists {
    root.descendants()
        .filter(|node| matches!(node.kind(), BLOCK | SWITCH_GROUP | CLASS_BODY | ENUM_BODY))
        .map(|node| {
            node.children()
                .filter_map(|child| item(&child, alike))
                .collect()
        })
        .filter(|list: &Vec<Item>| !list.is_empty())
        .collect()
}

fn is_value(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        INT_LITERAL
            | LONG_LITERAL
            | FLOAT_LITERAL
            | DOUBLE_LITERAL
            | CHAR_LITERAL
            | STRING_LITERAL
            | TEXT_BLOCK
    )
}

fn item(node: &SyntaxNode, alike: bool) -> Option<Item> {
    let mut hasher = DefaultHasher::new();
    let mut size = 0;
    for token in tree::tokens(node) {
        size += 1;
        token.kind().hash(&mut hasher);
        if !(alike && (token.kind() == IDENT || is_value(token.kind()))) {
            token.text().hash(&mut hasher);
        }
    }
    (size > 0).then(|| Item {
        hash: hasher.finish(),
        size,
        span: tree::span(node),
    })
}

/// A place of code that is in others too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// The number of its file.
    pub file: usize,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// How many words it has.
    pub size: usize,
    pub places: Vec<Place>,
}

struct Entry {
    /// What it is, as a number; one of its own for the end of a list.
    id: usize,
    file: usize,
    item: Item,
}

/// The code of at least `least` words that is in `files` more than once, the largest first. Of
/// code that lies mostly inside other such code only what is in more places is told.
pub fn find(files: &[Lists], least: usize) -> Vec<Group> {
    let mut ids: HashMap<u64, usize> = HashMap::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut ends = usize::MAX;
    for (file, lists) in files.iter().enumerate() {
        for list in lists {
            for item in list {
                let next = ids.len();
                let id = *ids.entry(item.hash).or_insert(next);
                entries.push(Entry {
                    id,
                    file,
                    item: *item,
                });
            }
            let span = Span { start: 0, end: 0 };
            let item = Item {
                hash: 0,
                size: 0,
                span,
            };
            entries.push(Entry {
                id: ends,
                file,
                item,
            });
            ends -= 1;
        }
    }
    let mut found = repeated(&entries, least);
    found.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.places.cmp(&b.places)));
    let mut told: BTreeMap<usize, Vec<Span>> = BTreeMap::new();
    found.retain(|group| {
        // Mostly: runs of code much like itself are found again a line further on.
        let inside = |place: &Place| {
            let spans = told.get(&place.file).into_iter().flatten();
            let Span { start, end } = place.span;
            let most = spans
                .map(|s| s.end.min(end).saturating_sub(s.start.max(start)))
                .max();
            most.is_some_and(|most| most * 2 > end - start)
        };
        if group.places.iter().all(inside) {
            return false;
        }
        for place in &group.places {
            told.entry(place.file).or_default().push(place.span);
        }
        true
    });
    found
}

/// The longest runs that are there more than once, by the order of all that follows each entry.
fn repeated(entries: &[Entry], least: usize) -> Vec<Group> {
    let mut order: Vec<usize> = (0..entries.len()).collect();
    let after = |at: usize| entries[at..].iter().map(|entry| entry.id);
    order.sort_by(|a, b| after(*a).cmp(after(*b)));
    // How many entries each has in common with the one before it in that order. No run goes on
    // over the end of a list, as each end is another.
    let shared = |a: usize, b: usize| after(a).zip(after(b)).take_while(|(a, b)| a == b).count();
    let mut common: Vec<usize> = order
        .windows(2)
        .map(|pair| shared(pair[0], pair[1]))
        .collect();
    common.push(0);

    let mut found = Vec::new();
    // Runs that are being read: how long, and where in the order they begin.
    let mut open: Vec<(usize, usize)> = Vec::new();
    for (at, &length) in common.iter().enumerate() {
        let mut start = at;
        while let Some(&(longer, from)) = open.last()
            && longer > length
        {
            open.pop();
            start = from;
            found.extend(group(entries, &order[from..=at], longer, least));
        }
        if length > 0 && open.last().is_none_or(|(shorter, _)| *shorter < length) {
            open.push((length, start));
        }
    }
    found
}

/// The run of `length` entries that begins at each of `starts`.
fn group(entries: &[Entry], starts: &[usize], length: usize, least: usize) -> Option<Group> {
    let run = |at: usize| &entries[at..at + length];
    let size = run(*starts.first()?)
        .iter()
        .map(|entry| entry.item.size)
        .sum();
    if size < least {
        return None;
    }
    // When the same comes before all of them, the longer run is told.
    let before: HashSet<Option<usize>> = starts
        .iter()
        .map(|at| at.checked_sub(1).map(|before| entries[before].id))
        .collect();
    if before.len() == 1 && !before.contains(&None) {
        return None;
    }
    let mut places: Vec<Place> = starts
        .iter()
        .map(|&at| {
            let run = run(at);
            Place {
                file: run[0].file,
                span: Span {
                    start: run[0].item.span.start,
                    end: run[length - 1].item.span.end,
                },
            }
        })
        .collect();
    places.sort_unstable();
    // `a(); a(); a();` holds itself.
    let mut last: Option<Place> = None;
    places.retain(|place| {
        let apart = last.is_none_or(|l| l.file != place.file || l.span.end <= place.span.start);
        if apart {
            last = Some(*place);
        }
        apart
    });
    (places.len() > 1).then_some(Group { size, places })
}

#[cfg(test)]
#[path = "duplicates_test.rs"]
mod tests;
