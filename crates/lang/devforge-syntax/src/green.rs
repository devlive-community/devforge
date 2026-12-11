//! The green tree: immutable, position-free and shareable.

use std::fmt;
use std::sync::Arc;

use devforge_text::{TextRange, TextSize};

use crate::kind::SyntaxKind;

/// A leaf: a kind and the exact source text it covers.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GreenToken(Arc<TokenData>);

#[derive(PartialEq, Eq, Hash)]
struct TokenData {
    kind: SyntaxKind,
    text: Box<str>,
}

impl GreenToken {
    pub fn new(kind: SyntaxKind, text: &str) -> Self {
        // Checked here once, so that lengths can be added up without checks later.
        TextSize::of(text);
        Self(Arc::new(TokenData {
            kind,
            text: text.into(),
        }))
    }

    pub fn kind(&self) -> SyntaxKind {
        self.0.kind
    }

    pub fn text(&self) -> &str {
        &self.0.text
    }

    pub fn text_len(&self) -> TextSize {
        TextSize::of(&self.0.text)
    }

    /// True when both are the very same shared token.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn addr(&self) -> usize {
        Arc::as_ptr(&self.0) as *const () as usize
    }
}

impl fmt::Debug for GreenToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} {:?}", self.kind(), self.text())
    }
}

/// An inner node: a kind and its children, in source order.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GreenNode(Arc<NodeData>);

#[derive(PartialEq, Eq, Hash)]
struct NodeData {
    kind: SyntaxKind,
    text_len: TextSize,
    children: Box<[GreenChild]>,
}

/// A child of a [`GreenNode`] and where it starts, relative to its parent.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct GreenChild {
    offset: TextSize,
    element: GreenElement,
}

impl GreenChild {
    /// Where the child starts, counted from the start of its parent.
    pub fn offset(&self) -> TextSize {
        self.offset
    }

    /// The child's range, counted from the start of its parent.
    pub fn range(&self) -> TextRange {
        TextRange::at(self.offset, self.element.text_len())
    }

    pub fn element(&self) -> &GreenElement {
        &self.element
    }
}

impl fmt::Debug for GreenChild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.element.fmt(f)
    }
}

/// A child of a green node: a node or a token.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum GreenElement {
    Node(GreenNode),
    Token(GreenToken),
}

impl GreenElement {
    pub fn kind(&self) -> SyntaxKind {
        match self {
            Self::Node(node) => node.kind(),
            Self::Token(token) => token.kind(),
        }
    }

    pub fn text_len(&self) -> TextSize {
        match self {
            Self::Node(node) => node.text_len(),
            Self::Token(token) => token.text_len(),
        }
    }

    pub fn as_node(&self) -> Option<&GreenNode> {
        match self {
            Self::Node(node) => Some(node),
            Self::Token(_) => None,
        }
    }

    pub fn as_token(&self) -> Option<&GreenToken> {
        match self {
            Self::Node(_) => None,
            Self::Token(token) => Some(token),
        }
    }

    pub(crate) fn addr(&self) -> usize {
        match self {
            Self::Node(node) => node.addr(),
            Self::Token(token) => token.addr(),
        }
    }
}

impl fmt::Debug for GreenElement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(node) => node.fmt(f),
            Self::Token(token) => token.fmt(f),
        }
    }
}

impl From<GreenNode> for GreenElement {
    fn from(node: GreenNode) -> Self {
        Self::Node(node)
    }
}

impl From<GreenToken> for GreenElement {
    fn from(token: GreenToken) -> Self {
        Self::Token(token)
    }
}

impl GreenNode {
    /// # Panics
    /// When the children's text together is longer than 4 GiB.
    pub fn new(kind: SyntaxKind, children: impl IntoIterator<Item = GreenElement>) -> Self {
        let mut text_len = 0u32;
        let children = children
            .into_iter()
            .map(|element| {
                let offset = TextSize::new(text_len);
                text_len = text_len
                    .checked_add(element.text_len().raw())
                    .expect("syntax tree text longer than 4 GiB");
                GreenChild { offset, element }
            })
            .collect();
        Self(Arc::new(NodeData {
            kind,
            text_len: TextSize::new(text_len),
            children,
        }))
    }

    pub fn kind(&self) -> SyntaxKind {
        self.0.kind
    }

    pub fn text_len(&self) -> TextSize {
        self.0.text_len
    }

    pub fn children(&self) -> &[GreenChild] {
        &self.0.children
    }

    /// The index of the child whose range holds `offset` (relative to this node), counting a
    /// child's start but not its end. `None` at or past the end.
    pub fn child_index_at(&self, offset: TextSize) -> Option<usize> {
        let children = self.children();
        // Children are sorted by start; the last starting at or before `offset` is the only
        // one that can hold it (empty children before it hold nothing).
        let index = children
            .partition_point(|child| child.offset <= offset)
            .checked_sub(1)?;
        children[index].range().contains(offset).then_some(index)
    }

    /// The source text this node covers.
    pub fn text(&self) -> String {
        let mut text = String::with_capacity(self.text_len().to_usize());
        self.write_text(&mut text);
        text
    }

    pub(crate) fn write_text(&self, out: &mut String) {
        for child in self.children() {
            match &child.element {
                GreenElement::Node(node) => node.write_text(out),
                GreenElement::Token(token) => out.push_str(token.text()),
            }
        }
    }

    /// This node with the child at `index` replaced by `element`.
    ///
    /// # Panics
    /// When `index` is out of range.
    pub fn replace_child(&self, index: usize, element: GreenElement) -> Self {
        self.splice_children(index..index + 1, [element])
    }

    /// This node with the children in `range` replaced by `elements`.
    ///
    /// # Panics
    /// When `range` is out of bounds.
    pub fn splice_children(
        &self,
        range: std::ops::Range<usize>,
        elements: impl IntoIterator<Item = GreenElement>,
    ) -> Self {
        let mut children: Vec<GreenElement> = self
            .children()
            .iter()
            .map(|child| child.element.clone())
            .collect();
        children.splice(range, elements);
        Self::new(self.kind(), children)
    }

    /// True when both are the very same shared node.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn addr(&self) -> usize {
        Arc::as_ptr(&self.0) as *const () as usize
    }
}

impl fmt::Debug for GreenNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}@{:?} ", self.kind(), self.text_len())?;
        f.debug_list().entries(self.children()).finish()
    }
}

#[cfg(test)]
#[path = "green_test.rs"]
mod tests;
