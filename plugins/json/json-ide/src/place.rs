//! Where the caret stands in a JSON file, for what a schema offers there. While one types, the
//! file has no value yet at that place; so a mark is put there and the text read again, which
//! says where the mark ended up.

use devforge_json_schema::{Span, Step};
use devforge_json_syntax::kinds::{
    COLON, COMMA, COMMENT, L_BRACK, L_CURLY, NUMBER, R_BRACK, R_CURLY, STRING, WHITESPACE, WORD,
};
use devforge_syntax::{NodeOrToken, SyntaxToken};

use crate::instance;

/// What stands for the text to come: a character no file has.
const MARK: &str = "\u{e000}";

/// The place at an offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// What is typed there already.
    pub span: Span,
    /// The object of a key, or the value itself.
    pub path: Vec<Step>,
    /// The other keys of the object, when this is the place of a key.
    pub beside: Option<Vec<String>>,
    /// Whether the key has its `:` already.
    pub followed: bool,
    /// Whether another entry or item follows, without a comma before it.
    pub comma: bool,
}

fn span(token: &SyntaxToken) -> Span {
    let range = token.text_range();
    Span::new(range.start().into(), range.end().into())
}

/// The place at `offset` of `text`; nothing in comments and between an entry and its comma.
pub fn at(text: &str, offset: usize) -> Option<Place> {
    let root = devforge_json_parser::parse(text).syntax();
    let mut here = Span::new(offset, offset);
    // The brackets open at the offset, and the last token before it that means something.
    let mut open = Vec::new();
    let mut before = None;
    let mut after = None;
    for token in root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
    {
        let at = span(&token);
        let kind = token.kind();
        let touches = at.start <= offset && offset <= at.end;
        match kind {
            COMMENT
                if at.start < offset
                    && (offset < at.end || token.text().starts_with("//") && touches) =>
            {
                return None;
            }
            WHITESPACE | COMMENT => continue,
            STRING | NUMBER | WORD if touches => {
                here = at;
                continue;
            }
            _ => {}
        }
        if at.start >= offset {
            after = Some(kind);
            break;
        }
        match kind {
            L_CURLY | L_BRACK => open.push(kind),
            R_CURLY | R_BRACK => {
                open.pop();
            }
            _ => {}
        }
        before = Some(kind);
    }
    let follows = matches!(after, Some(STRING | NUMBER | WORD | L_CURLY | L_BRACK));
    let written = match (open.last(), before) {
        (Some(&L_CURLY), Some(L_CURLY | COMMA)) if after == Some(COLON) => format!("\"{MARK}\""),
        (Some(&L_CURLY), Some(L_CURLY | COMMA)) => {
            format!("\"{MARK}\": 0{}", if follows { "," } else { "" })
        }
        (Some(&L_CURLY), Some(COLON)) | (Some(&L_BRACK), Some(L_BRACK | COMMA)) | (None, None) => {
            format!("\"{MARK}\"{}", if follows { "," } else { "" })
        }
        _ => return None,
    };
    let edited = format!("{}{written}{}", &text[..here.start], &text[here.end..]);
    let root = devforge_json_parser::parse(&edited).syntax();
    let found = instance::root(&root)?.marked(MARK)?;
    Some(Place {
        span: here,
        path: found.path,
        beside: found.beside,
        followed: after == Some(COLON),
        comma: follows,
    })
}

/// The key or value that stands at `offset`, with its place.
pub fn standing(text: &str, offset: usize) -> Option<(Vec<Step>, Span)> {
    let root = devforge_json_parser::parse(text).syntax();
    instance::root(&root)?.standing(offset)
}

/// Where the `"$ref"` at `offset` leads within the file.
pub fn reference(text: &str, offset: usize) -> Option<Span> {
    let parsed = devforge_json_parser::parse(text).syntax();
    let root = instance::root(&parsed)?;
    let (path, _) = root.standing(offset)?;
    if path.last() != Some(&Step::Key("$ref".to_string())) {
        return None;
    }
    let devforge_json_schema::Kind::String(target) = &root.follow(&path)?.kind else {
        return None;
    };
    let mut steps = Vec::new();
    let mut at = &root;
    for part in target.strip_prefix("#/")?.split('/') {
        let name = part.replace("~1", "/").replace("~0", "~");
        steps.push(match (&at.kind, name.parse::<usize>()) {
            (devforge_json_schema::Kind::Array(_), Ok(index)) => Step::Item(index),
            _ => Step::Key(name),
        });
        at = root.follow(&steps)?;
    }
    Some(
        root.property(&steps)
            .map_or(at.span, |found| found.key_span),
    )
}

#[cfg(test)]
#[path = "place_test.rs"]
mod tests;
