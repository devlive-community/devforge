//! Finding a place in a document: by a mark put there, or by its offset.

use crate::guide::Step;
use crate::instance::{Instance, Kind, Property, Span};

/// Where a mark was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marked {
    /// The object that has the mark as a key, or the value that is the mark.
    pub path: Vec<Step>,
    /// The other keys of the object, when the mark is a key.
    pub beside: Option<Vec<String>>,
}

impl Instance {
    /// The value at `path`.
    pub fn follow(&self, path: &[Step]) -> Option<&Instance> {
        path.iter()
            .try_fold(self, |at, step| match (step, &at.kind) {
                (Step::Key(name), Kind::Object(properties)) => {
                    Some(&properties.iter().find(|p| p.key == *name)?.value)
                }
                (Step::Item(index), Kind::Array(items)) => items.get(*index),
                _ => None,
            })
    }

    /// The property the last step of `path` names.
    pub fn property(&self, path: &[Step]) -> Option<&Property> {
        let (Step::Key(name), before) = path.split_last()? else {
            return None;
        };
        match &self.follow(before)?.kind {
            Kind::Object(properties) => properties.iter().find(|p| p.key == *name),
            _ => None,
        }
    }

    /// Where `mark` is a key or a string of the document. A language that has no value yet
    /// where the user types puts a mark there, reads the text again and asks for it.
    pub fn marked(&self, mark: &str) -> Option<Marked> {
        let mut path = Vec::new();
        let beside = self.look(mark, &mut path)?;
        Some(Marked { path, beside })
    }

    #[allow(clippy::option_option)]
    fn look(&self, mark: &str, path: &mut Vec<Step>) -> Option<Option<Vec<String>>> {
        match &self.kind {
            Kind::String(text) if text == mark => return Some(None),
            Kind::Object(properties) => {
                if properties.iter().any(|p| p.key == mark) {
                    let others = properties.iter().filter(|p| p.key != mark);
                    return Some(Some(others.map(|p| p.key.clone()).collect()));
                }
                for property in properties {
                    path.push(Step::Key(property.key.clone()));
                    if let Some(found) = property.value.look(mark, path) {
                        return Some(found);
                    }
                    path.pop();
                }
            }
            Kind::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    path.push(Step::Item(index));
                    if let Some(found) = item.look(mark, path) {
                        return Some(found);
                    }
                    path.pop();
                }
            }
            _ => {}
        }
        None
    }

    /// The property whose key, or the plain value, that stands at `offset`, with its place.
    pub fn standing(&self, offset: usize) -> Option<(Vec<Step>, Span)> {
        let mut path = Vec::new();
        let span = self.stand(offset, &mut path)?;
        Some((path, span))
    }

    fn stand(&self, offset: usize, path: &mut Vec<Step>) -> Option<Span> {
        let holds = |span: Span| span.start <= offset && offset <= span.end;
        match &self.kind {
            Kind::Object(properties) => {
                for property in properties {
                    // What an alias stands for is written elsewhere.
                    if property.key_span == self.span {
                        continue;
                    }
                    path.push(Step::Key(property.key.clone()));
                    if holds(property.key_span) {
                        return Some(property.key_span);
                    }
                    if let Some(found) = property.value.stand(offset, path) {
                        return Some(found);
                    }
                    path.pop();
                }
                None
            }
            Kind::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    if item.span == self.span {
                        continue;
                    }
                    path.push(Step::Item(index));
                    if let Some(found) = item.stand(offset, path) {
                        return Some(found);
                    }
                    path.pop();
                }
                None
            }
            _ => holds(self.span).then_some(self.span),
        }
    }
}

#[cfg(test)]
#[path = "seek_test.rs"]
mod tests;
