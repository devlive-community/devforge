//! Find usages: where what a name stands for is used in the project's sources.
//!
//! The declarations of the name at the offset are found first (the name itself when it is the
//! one declared). Then each file whose text holds the name is read, and each identifier of that
//! text that stands for one of those declarations is a usage. Files without the name are not
//! parsed again: the text decides, as an index of words would.

use std::collections::HashSet;

use devforge_java_syntax::kinds::IDENT;
use devforge_syntax::NodeOrToken;

use super::{Place, Project, SourceFile, ident_at, place};

impl Project {
    /// Where what the name at `offset` (in bytes) of `file` stands for is used in the project's
    /// sources, its declarations first; `file` may be newer than the project's copy of it.
    pub fn usages(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        self.as_of(file, |project| project.usages_in(file, offset))
    }

    pub(super) fn usages_in(&self, file: &SourceFile, offset: usize) -> Vec<Place> {
        let Some(token) = ident_at(&file.root, offset) else {
            return Vec::new();
        };
        let name = token.text().to_string();
        let mut declarations = self.declaration_in(file, offset);
        if declarations.is_empty() {
            // The name declared here: a class, a member, a variable.
            let Some(own) = place(file, token.text_range()) else {
                return Vec::new();
            };
            declarations.push(own);
        }
        let wanted: HashSet<(&std::path::Path, usize)> = declarations
            .iter()
            .map(|d| (d.path.as_path(), d.start))
            .collect();
        let mut found = Vec::new();
        for source in &self.files {
            if !holds_word(&source.text, &name) {
                continue;
            }
            for element in source.root.descendants_with_tokens() {
                let NodeOrToken::Token(token) = element else {
                    continue;
                };
                if token.kind() != IDENT || token.text() != name {
                    continue;
                }
                let start = usize::from(token.text_range().start());
                if wanted.contains(&(source.path.as_path(), start)) {
                    continue;
                }
                let stands_for = self.declaration_in(source, start);
                if stands_for
                    .iter()
                    .any(|d| wanted.contains(&(d.path.as_path(), d.start)))
                {
                    found.extend(place(source, token.text_range()));
                }
            }
        }
        // A name that is no declaration and stands for none has no usages.
        let declared = declarations.iter().any(|d| self.file(&d.path).is_some());
        if !declared || (found.is_empty() && self.declared(&declarations[0]).is_none()) {
            return found;
        }
        let mut places: Vec<Place> = declarations
            .into_iter()
            .filter(|d| self.file(&d.path).is_some())
            .collect();
        places.extend(found);
        places
    }
}

/// Whether `text` holds `word` with no identifier character on either side.
fn holds_word(text: &str, word: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(is_part)
            && !text[at + word.len()..].chars().next().is_some_and(is_part)
    })
}

#[cfg(test)]
#[path = "usages_test.rs"]
mod tests;
