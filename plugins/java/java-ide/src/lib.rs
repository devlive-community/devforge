//! What the editor shows of a Java file from its syntax tree alone: the colors of its tokens,
//! where it folds, which brackets pair up, its outline, the ranges a selection grows through
//! and its syntax errors.
//!
//! [`analyze`] answers in the shape of the platform's language structure (byte offsets, every
//! range a `[start, end]`), so a plugin can send it as it is.

mod augment;
mod braces;
mod diagnostics;
mod folding;
mod highlight;
mod injection;
mod javadoc;
mod navigate;
mod outline;
mod ranges;
mod templates;

use devforge_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, TextRange};
use serde::Serialize;

pub use augment::{
    AnnotationView, AugmentRequest, FieldView, MethodView, TypeMembers, TypeView, written,
};
pub use braces::pairs;
pub use diagnostics::{Diagnostic, diagnostics};
pub use folding::folds;
pub use highlight::{Highlight, highlights};
pub use injection::{Injection, Injector, injections};
pub use navigate::{AnnotationModel, MethodModel, TypeModel, VariableModel};
pub use navigate::{
    ClassMember, Completion, Completions, Deleting, Edit, ExtractChoice, ExtractKind,
    ExtractTarget, Extracting, GenerateAction, GenerateMember, Generated, GeneratedEdit,
    HierarchyNode, Hover, InlayHint, Inlining, MemberMove, MemberTarget, Moving, MovingMembers,
    NewParameter, NewSignature, Place, Project, QuickFix, Rename, RenameConflict, RenameEdit,
    RenameTarget, Renaming, Signature, SignatureHelp, SignatureInfo, SignatureParameter, Signing,
    SourceFile,
};
pub use outline::{OutlineNode, outline};
pub use ranges::ranges;
pub use templates::{surround_contexts, template_contexts};

/// A range of bytes, sent as `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(into = "(u32, u32)")]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl From<Span> for (u32, u32) {
    fn from(span: Span) -> Self {
        (span.start, span.end)
    }
}

impl From<TextRange> for Span {
    fn from(range: TextRange) -> Self {
        Self {
            start: range.start().raw(),
            end: range.end().raw(),
        }
    }
}

/// Two brackets that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Pair {
    pub open: Span,
    pub close: Span,
}

/// The structure of one Java file, as the platform's `analyze` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub pairs: Vec<Pair>,
    pub highlights: Vec<Highlight>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
    /// Pieces of other languages, where injectors ask for them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub injections: Vec<Injection>,
}

/// The structure of the Java source `text`.
pub fn analyze(text: &str) -> Structure {
    analyze_with(text, &[])
}

/// [`analyze`], with the pieces of other languages `injectors` ask for.
pub fn analyze_with(text: &str, injectors: &[Injector]) -> Structure {
    let parse = devforge_java_parser::parse(text);
    let root = parse.syntax();
    let pairs = pairs(&root);
    Structure {
        folds: folds(&root),
        highlights: highlights(&root),
        outline: outline(&root),
        ranges: ranges(&root, &pairs),
        diagnostics: diagnostics(&root, &parse.errors),
        injections: injections(&root, injectors),
        pairs,
    }
}

/// Whitespace and comments.
fn is_trivia(kind: SyntaxKind) -> bool {
    use devforge_java_syntax::kinds::{BLOCK_COMMENT, DOC_COMMENT, LINE_COMMENT, WHITESPACE};
    matches!(
        kind,
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    )
}

/// The tokens directly under `node`, in order.
fn child_tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    node.children_with_tokens().filter_map(|e| e.into_token())
}

/// The first and last tokens of `node` that are not comments or whitespace; `None` when it
/// holds nothing else.
fn bounds(node: &SyntaxNode) -> Option<(SyntaxToken, SyntaxToken)> {
    let range = node.text_range();
    let mut first = node.first_token()?;
    while is_trivia(first.kind()) {
        first = first
            .next_token()
            .filter(|t| t.text_range().end() <= range.end())?;
    }
    let mut last = node.last_token()?;
    while is_trivia(last.kind()) {
        last = last
            .prev_token()
            .filter(|t| t.text_range().start() >= first.text_range().start())?;
    }
    Some((first, last))
}

/// The range of `node` without the comments and whitespace at its ends; `None` when it holds
/// nothing else.
fn trimmed(node: &SyntaxNode) -> Option<TextRange> {
    let (first, last) = bounds(node)?;
    Some(TextRange::new(
        first.text_range().start(),
        last.text_range().end(),
    ))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
