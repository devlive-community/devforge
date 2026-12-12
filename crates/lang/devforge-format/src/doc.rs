//! The document: what a formatter builds and the printer lays out.

/// A part of a document. Build it with the functions of this crate ([`text`], [`group`]…);
/// the composites remember whether they hold a line that must break, so a group knows at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doc {
    Nil,
    /// Text without line breaks.
    Text(Box<str>),
    /// Text printed as it is, line breaks and all, such as a block comment: its lines are not
    /// indented again. One with a line break breaks the groups around it.
    Literal(Box<str>),
    Line(Line),
    Concat(Vec<Doc>, Breaks),
    /// The lines broken inside are indented one level more.
    Indent(Box<Doc>, Breaks),
    /// The lines broken inside are indented by this many spaces more.
    Align(u16, Box<Doc>, Breaks),
    /// Either every line inside stays flat, or the group breaks; groups inside decide again.
    Group(Box<Doc>, Option<GroupId>, Breaks),
    /// One of two documents, by whether the group named (or else the enclosing one) broke.
    IfBreak {
        broken: Box<Doc>,
        flat: Box<Doc>,
        group: Option<GroupId>,
    },
    /// Printed at the end of the line, before the next line break: a trailing comment.
    LineSuffix(Box<Doc>),
}

/// Whether a part holds a line that must break.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Breaks(pub(crate) bool);

/// A place where a line may break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// A space if its group stays flat, a line break if it breaks.
    Normal,
    /// Nothing if its group stays flat, a line break if it breaks.
    Soft,
    /// Always a line break; the groups around it break.
    Hard,
    /// Always a line break and an empty line after it, as between two methods.
    Blank,
}

/// Names a group so that an [`if_group_breaks`] elsewhere can follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GroupId(pub u32);

impl Doc {
    /// Whether this holds a line that must break, so the groups around it break.
    pub fn breaks(&self) -> bool {
        match self {
            Doc::Line(line) => matches!(line, Line::Hard | Line::Blank),
            Doc::Literal(text) => text.contains('\n'),
            Doc::Concat(_, b) | Doc::Indent(_, b) | Doc::Align(_, _, b) | Doc::Group(_, _, b) => {
                b.0
            }
            Doc::Nil | Doc::Text(_) | Doc::IfBreak { .. } | Doc::LineSuffix(_) => false,
        }
    }
}

// Dropping a deep document needs no deep stack: its parts are taken out and dropped in turn.
impl Drop for Doc {
    fn drop(&mut self) {
        let mut parts = Vec::new();
        take_parts(self, &mut parts);
        while let Some(mut part) = parts.pop() {
            take_parts(&mut part, &mut parts);
        }
    }
}

/// Moves the parts of `doc` to `parts`, leaving it without any.
fn take_parts(doc: &mut Doc, parts: &mut Vec<Doc>) {
    match doc {
        Doc::Concat(list, _) => parts.append(list),
        Doc::Indent(inner, _)
        | Doc::Align(_, inner, _)
        | Doc::Group(inner, _, _)
        | Doc::LineSuffix(inner) => {
            if !matches!(**inner, Doc::Nil | Doc::Text(_) | Doc::Line(_)) {
                parts.push(std::mem::replace(&mut **inner, Doc::Nil));
            }
        }
        Doc::IfBreak { broken, flat, .. } => {
            parts.push(std::mem::replace(&mut **broken, Doc::Nil));
            parts.push(std::mem::replace(&mut **flat, Doc::Nil));
        }
        Doc::Nil | Doc::Text(_) | Doc::Literal(_) | Doc::Line(_) => {}
    }
}

impl From<&str> for Doc {
    fn from(value: &str) -> Self {
        text(value)
    }
}

impl From<String> for Doc {
    fn from(value: String) -> Self {
        text(value)
    }
}

impl<const N: usize> From<[Doc; N]> for Doc {
    fn from(parts: [Doc; N]) -> Self {
        concat(parts)
    }
}

impl From<Vec<Doc>> for Doc {
    fn from(parts: Vec<Doc>) -> Self {
        concat(parts)
    }
}

pub fn nil() -> Doc {
    Doc::Nil
}

/// Text on one line. A line break in it is a mistake of the formatter: use [`literal`] or a
/// [`hard_line`].
pub fn text(text: impl Into<String>) -> Doc {
    let text: String = text.into();
    debug_assert!(!text.contains('\n'), "text with a line break: {text:?}");
    if text.is_empty() {
        Doc::Nil
    } else {
        Doc::Text(text.into())
    }
}

/// Text printed as it is, its line breaks included and its lines not indented again.
pub fn literal(text: impl Into<String>) -> Doc {
    Doc::Literal(text.into().into())
}

pub fn line() -> Doc {
    Doc::Line(Line::Normal)
}

pub fn soft_line() -> Doc {
    Doc::Line(Line::Soft)
}

pub fn hard_line() -> Doc {
    Doc::Line(Line::Hard)
}

pub fn blank_line() -> Doc {
    Doc::Line(Line::Blank)
}

/// The parts one after another.
pub fn concat(parts: impl IntoIterator<Item = Doc>) -> Doc {
    let parts: Vec<Doc> = parts
        .into_iter()
        .filter(|p| !matches!(p, Doc::Nil))
        .collect();
    let breaks = Breaks(parts.iter().any(Doc::breaks));
    match parts.len() {
        0 => Doc::Nil,
        1 => parts.into_iter().next().unwrap_or(Doc::Nil),
        _ => Doc::Concat(parts, breaks),
    }
}

/// `doc` with its broken lines indented one level more.
pub fn indent(doc: impl Into<Doc>) -> Doc {
    let doc = doc.into();
    let breaks = Breaks(doc.breaks());
    Doc::Indent(Box::new(doc), breaks)
}

/// `doc` with its broken lines indented by `spaces` more.
pub fn align(spaces: u16, doc: impl Into<Doc>) -> Doc {
    let doc = doc.into();
    let breaks = Breaks(doc.breaks());
    Doc::Align(spaces, Box::new(doc), breaks)
}

/// A group: flat if it fits in what is left of the line, else broken.
pub fn group(doc: impl Into<Doc>) -> Doc {
    let doc = doc.into();
    let breaks = Breaks(doc.breaks());
    Doc::Group(Box::new(doc), None, breaks)
}

/// A [`group`] that [`if_group_breaks`] can name.
pub fn group_with_id(id: GroupId, doc: impl Into<Doc>) -> Doc {
    let doc = doc.into();
    let breaks = Breaks(doc.breaks());
    Doc::Group(Box::new(doc), Some(id), breaks)
}

/// `broken` where the enclosing group breaks, `flat` where it stays flat, such as a trailing
/// comma only on broken lists.
pub fn if_break(broken: impl Into<Doc>, flat: impl Into<Doc>) -> Doc {
    Doc::IfBreak {
        broken: Box::new(broken.into()),
        flat: Box::new(flat.into()),
        group: None,
    }
}

/// `broken` or `flat` by whether the group `id`, printed before, broke.
pub fn if_group_breaks(id: GroupId, broken: impl Into<Doc>, flat: impl Into<Doc>) -> Doc {
    Doc::IfBreak {
        broken: Box::new(broken.into()),
        flat: Box::new(flat.into()),
        group: Some(id),
    }
}

/// `doc` printed at the end of the line it is on, just before the line breaks.
pub fn line_suffix(doc: impl Into<Doc>) -> Doc {
    Doc::LineSuffix(Box::new(doc.into()))
}

#[cfg(test)]
#[path = "doc_test.rs"]
mod tests;
