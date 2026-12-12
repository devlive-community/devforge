//! The red tree: cursors over a green tree, with parents and absolute offsets.

use std::fmt;
use std::sync::Arc;

use devforge_text::{TextRange, TextSize};

use crate::green::{GreenElement, GreenNode, GreenToken};
use crate::kind::SyntaxKind;

/// A node or a token.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NodeOrToken<N, T> {
    Node(N),
    Token(T),
}

impl<N, T> NodeOrToken<N, T> {
    pub fn as_node(&self) -> Option<&N> {
        match self {
            Self::Node(node) => Some(node),
            Self::Token(_) => None,
        }
    }

    pub fn as_token(&self) -> Option<&T> {
        match self {
            Self::Node(_) => None,
            Self::Token(token) => Some(token),
        }
    }

    pub fn into_node(self) -> Option<N> {
        match self {
            Self::Node(node) => Some(node),
            Self::Token(_) => None,
        }
    }

    pub fn into_token(self) -> Option<T> {
        match self {
            Self::Node(_) => None,
            Self::Token(token) => Some(token),
        }
    }
}

/// A node or a token of a red tree.
pub type SyntaxElement = NodeOrToken<SyntaxNode, SyntaxToken>;

/// Entering or leaving an element in a walk of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalkEvent<T> {
    Enter(T),
    Leave(T),
}

/// The tokens at an offset: none outside the tree, two where two tokens meet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenAtOffset<T> {
    None,
    Single(T),
    /// The token ending at the offset, and the one starting there.
    Between(T, T),
}

impl<T> TokenAtOffset<T> {
    /// The token ending at the offset when two meet there.
    pub fn left_biased(self) -> Option<T> {
        match self {
            Self::None => None,
            Self::Single(token) | Self::Between(token, _) => Some(token),
        }
    }

    /// The token starting at the offset when two meet there.
    pub fn right_biased(self) -> Option<T> {
        match self {
            Self::None => None,
            Self::Single(token) | Self::Between(_, token) => Some(token),
        }
    }
}

/// A node of a red tree. Cheap to clone; can be sent to and shared with other threads.
///
/// Two nodes are equal when they are the same green node at the same offset, which holds for
/// the same node reached twice, and also for the nodes of two trees that share a subtree at the
/// same place.
#[derive(Clone)]
pub struct SyntaxNode(Arc<NodeData>);

struct NodeData {
    parent: Option<SyntaxNode>,
    index: usize,
    offset: TextSize,
    green: GreenNode,
}

impl Drop for NodeData {
    fn drop(&mut self) {
        // A cursor deep in a tree holds a chain of parents as long as the tree is deep: let go
        // of it in a loop, not by recursion.
        let mut parent = self.parent.take();
        while let Some(node) = parent {
            parent = Arc::into_inner(node.0).and_then(|mut data| data.parent.take());
        }
    }
}

/// A token of a red tree.
#[derive(Clone)]
pub struct SyntaxToken {
    parent: SyntaxNode,
    index: usize,
    offset: TextSize,
    green: GreenToken,
}

impl SyntaxNode {
    /// The red root of `green`, starting at offset zero.
    pub fn new_root(green: GreenNode) -> Self {
        Self(Arc::new(NodeData {
            parent: None,
            index: 0,
            offset: TextSize::ZERO,
            green,
        }))
    }

    pub fn kind(&self) -> SyntaxKind {
        self.0.green.kind()
    }

    pub fn green(&self) -> &GreenNode {
        &self.0.green
    }

    pub fn text_range(&self) -> TextRange {
        TextRange::at(self.0.offset, self.0.green.text_len())
    }

    /// The source text the node covers.
    pub fn text(&self) -> String {
        self.0.green.text()
    }

    pub fn parent(&self) -> Option<SyntaxNode> {
        self.0.parent.clone()
    }

    /// Where the node is among its parent's children, tokens counted.
    pub fn index(&self) -> usize {
        self.0.index
    }

    /// The node and then its parents, up to the root.
    pub fn ancestors(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        std::iter::successors(Some(self.clone()), SyntaxNode::parent)
    }

    /// The root of the tree.
    pub fn root(&self) -> SyntaxNode {
        self.ancestors().last().unwrap_or_else(|| self.clone())
    }

    /// The child, node or token, at `index`.
    pub fn child_or_token(&self, index: usize) -> Option<SyntaxElement> {
        let child = self.0.green.children().get(index)?;
        let offset = self.0.offset + child.offset();
        Some(match child.element() {
            GreenElement::Node(green) => NodeOrToken::Node(SyntaxNode(Arc::new(NodeData {
                parent: Some(self.clone()),
                index,
                offset,
                green: green.clone(),
            }))),
            GreenElement::Token(green) => NodeOrToken::Token(SyntaxToken {
                parent: self.clone(),
                index,
                offset,
                green: green.clone(),
            }),
        })
    }

    /// The children, nodes and tokens, in order.
    pub fn children_with_tokens(&self) -> impl Iterator<Item = SyntaxElement> + use<> {
        let node = self.clone();
        (0..self.0.green.children().len()).filter_map(move |index| node.child_or_token(index))
    }

    /// The child nodes, in order.
    pub fn children(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        let node = self.clone();
        (0..self.0.green.children().len()).filter_map(move |index| {
            node.0.green.children()[index].element().as_node()?;
            node.child_or_token(index)?.into_node()
        })
    }

    pub fn first_child_or_token(&self) -> Option<SyntaxElement> {
        self.child_or_token(0)
    }

    pub fn last_child_or_token(&self) -> Option<SyntaxElement> {
        self.child_or_token(self.0.green.children().len().checked_sub(1)?)
    }

    pub fn first_child(&self) -> Option<SyntaxNode> {
        self.children().next()
    }

    pub fn last_child(&self) -> Option<SyntaxNode> {
        let children = self.0.green.children();
        let index = children
            .iter()
            .rposition(|child| child.element().as_node().is_some())?;
        self.child_or_token(index)?.into_node()
    }

    pub fn next_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.parent()?.child_or_token(self.0.index + 1)
    }

    pub fn prev_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.parent()?.child_or_token(self.0.index.checked_sub(1)?)
    }

    pub fn next_sibling(&self) -> Option<SyntaxNode> {
        let parent = self.parent()?;
        let children = parent.0.green.children();
        let index = (self.0.index + 1..children.len())
            .find(|&index| children[index].element().as_node().is_some())?;
        parent.child_or_token(index)?.into_node()
    }

    pub fn prev_sibling(&self) -> Option<SyntaxNode> {
        let parent = self.parent()?;
        let children = parent.0.green.children();
        let index = (0..self.0.index)
            .rev()
            .find(|&index| children[index].element().as_node().is_some())?;
        parent.child_or_token(index)?.into_node()
    }

    /// The first token under the node, if it has any.
    pub fn first_token(&self) -> Option<SyntaxToken> {
        self.descendants_with_tokens()
            .find_map(NodeOrToken::into_token)
    }

    /// The last token under the node, if it has any.
    pub fn last_token(&self) -> Option<SyntaxToken> {
        for index in (0..self.0.green.children().len()).rev() {
            match self.child_or_token(index)? {
                NodeOrToken::Token(token) => return Some(token),
                NodeOrToken::Node(node) => {
                    if let Some(token) = node.last_token() {
                        return Some(token);
                    }
                }
            }
        }
        None
    }

    /// Every element under the node, in source order, entered and left.
    pub fn preorder_with_tokens(&self) -> PreorderWithTokens {
        PreorderWithTokens {
            root: self.clone(),
            next: Some(WalkEvent::Enter(NodeOrToken::Node(self.clone()))),
        }
    }

    /// Every node under the node, entered and left; tokens are skipped.
    pub fn preorder(&self) -> impl Iterator<Item = WalkEvent<SyntaxNode>> + use<> {
        self.preorder_with_tokens().filter_map(|event| match event {
            WalkEvent::Enter(NodeOrToken::Node(node)) => Some(WalkEvent::Enter(node)),
            WalkEvent::Leave(NodeOrToken::Node(node)) => Some(WalkEvent::Leave(node)),
            _ => None,
        })
    }

    /// The node and every node under it, in source order.
    pub fn descendants(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.preorder().filter_map(|event| match event {
            WalkEvent::Enter(node) => Some(node),
            WalkEvent::Leave(_) => None,
        })
    }

    /// The node and every node and token under it, in source order.
    pub fn descendants_with_tokens(&self) -> impl Iterator<Item = SyntaxElement> + use<> {
        self.preorder_with_tokens().filter_map(|event| match event {
            WalkEvent::Enter(element) => Some(element),
            WalkEvent::Leave(_) => None,
        })
    }

    /// The token holding `offset` (absolute), counting its start but not its end. Empty
    /// tokens hold nothing.
    fn token_holding(&self, offset: TextSize) -> Option<SyntaxToken> {
        let mut node = self.clone();
        loop {
            let relative = offset.checked_sub(node.0.offset)?;
            let index = node.0.green.child_index_at(relative)?;
            match node.child_or_token(index)? {
                NodeOrToken::Node(child) => node = child,
                NodeOrToken::Token(token) => return Some(token),
            }
        }
    }

    /// The tokens touching `offset` (absolute): two where one ends and the next starts.
    pub fn token_at_offset(&self, offset: TextSize) -> TokenAtOffset<SyntaxToken> {
        let range = self.text_range();
        if !range.contains_inclusive(offset) {
            return TokenAtOffset::None;
        }
        let right = self.token_holding(offset);
        let left = (offset > range.start())
            .then(|| self.token_holding(offset - TextSize::new(1)))
            .flatten();
        match (left, right) {
            (Some(left), Some(right)) if left == right => TokenAtOffset::Single(left),
            (Some(left), Some(right)) => TokenAtOffset::Between(left, right),
            (Some(token), None) | (None, Some(token)) => TokenAtOffset::Single(token),
            (None, None) => TokenAtOffset::None,
        }
    }

    /// The smallest element whose range holds all of `range`. An empty range where two
    /// elements meet goes to the first of them.
    ///
    /// # Panics
    /// When `range` is not within the node.
    pub fn covering_element(&self, range: TextRange) -> SyntaxElement {
        assert!(
            self.text_range().contains_range(range),
            "range {range:?} outside node {:?}",
            self.text_range()
        );
        let mut node = self.clone();
        loop {
            let inner = node.children_with_tokens().find(|child| {
                let child_range = child.text_range();
                !child_range.is_empty() && child_range.contains_range(range)
            });
            match inner {
                Some(NodeOrToken::Node(child)) => node = child,
                Some(NodeOrToken::Token(token)) => return NodeOrToken::Token(token),
                None => return NodeOrToken::Node(node),
            }
        }
    }

    /// The green root of the tree with this node's green node replaced by `replacement`. Every
    /// subtree outside the path to the root is shared with the old tree.
    pub fn replace_with(&self, replacement: GreenNode) -> GreenNode {
        match self.parent() {
            None => replacement,
            Some(parent) => {
                let green = parent
                    .green()
                    .replace_child(self.0.index, replacement.into());
                parent.replace_with(green)
            }
        }
    }

    /// The tree under the node as indented text, one element a line, with kinds named by
    /// `name`. Meant for tests and logs.
    pub fn debug_tree_with(&self, name: impl Fn(SyntaxKind) -> String) -> String {
        let mut out = String::new();
        let mut depth = 0usize;
        for event in self.preorder_with_tokens() {
            match event {
                WalkEvent::Enter(element) => {
                    out.push_str(&"  ".repeat(depth));
                    out.push_str(&name(element.kind()));
                    out.push_str(&format!("@{:?}", element.text_range()));
                    if let NodeOrToken::Token(token) = &element {
                        out.push_str(&format!(" {:?}", token.text()));
                    }
                    out.push('\n');
                    if element.as_node().is_some() {
                        depth += 1;
                    }
                }
                WalkEvent::Leave(NodeOrToken::Node(_)) => depth -= 1,
                WalkEvent::Leave(NodeOrToken::Token(_)) => {}
            }
        }
        out
    }

    /// [`Self::debug_tree_with`] naming kinds by their numbers.
    pub fn debug_tree(&self) -> String {
        self.debug_tree_with(|kind| format!("{kind:?}"))
    }
}

impl PartialEq for SyntaxNode {
    fn eq(&self, other: &Self) -> bool {
        self.0.offset == other.0.offset && self.0.green.ptr_eq(&other.0.green)
    }
}

impl Eq for SyntaxNode {}

impl std::hash::Hash for SyntaxNode {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.offset.hash(state);
        self.0.green.addr().hash(state);
    }
}

impl fmt::Debug for SyntaxNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}@{:?}", self.kind(), self.text_range())
    }
}

impl fmt::Display for SyntaxNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .try_for_each(|token| f.write_str(token.text()))
    }
}

impl SyntaxToken {
    pub fn kind(&self) -> SyntaxKind {
        self.green.kind()
    }

    pub fn text(&self) -> &str {
        self.green.text()
    }

    pub fn green(&self) -> &GreenToken {
        &self.green
    }

    pub fn text_range(&self) -> TextRange {
        TextRange::at(self.offset, self.green.text_len())
    }

    pub fn parent(&self) -> SyntaxNode {
        self.parent.clone()
    }

    /// Where the token is among its parent's children, nodes counted.
    pub fn index(&self) -> usize {
        self.index
    }

    /// The token's parent and its parents, up to the root.
    pub fn ancestors(&self) -> impl Iterator<Item = SyntaxNode> + use<> {
        self.parent.ancestors()
    }

    pub fn next_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.parent.child_or_token(self.index + 1)
    }

    pub fn prev_sibling_or_token(&self) -> Option<SyntaxElement> {
        self.parent.child_or_token(self.index.checked_sub(1)?)
    }

    /// The next token of the tree, in source order.
    pub fn next_token(&self) -> Option<SyntaxToken> {
        let mut at = NodeOrToken::Token(self.clone());
        loop {
            match at.next_sibling_or_token() {
                Some(NodeOrToken::Token(token)) => return Some(token),
                Some(NodeOrToken::Node(node)) => match node.first_token() {
                    Some(token) => return Some(token),
                    None => at = NodeOrToken::Node(node),
                },
                None => at = NodeOrToken::Node(at.parent()?),
            }
        }
    }

    /// The previous token of the tree, in source order.
    pub fn prev_token(&self) -> Option<SyntaxToken> {
        let mut at = NodeOrToken::Token(self.clone());
        loop {
            match at.prev_sibling_or_token() {
                Some(NodeOrToken::Token(token)) => return Some(token),
                Some(NodeOrToken::Node(node)) => match node.last_token() {
                    Some(token) => return Some(token),
                    None => at = NodeOrToken::Node(node),
                },
                None => at = NodeOrToken::Node(at.parent()?),
            }
        }
    }

    /// The green root of the tree with this token replaced by `replacement`.
    pub fn replace_with(&self, replacement: GreenToken) -> GreenNode {
        let green = self
            .parent
            .green()
            .replace_child(self.index, replacement.into());
        self.parent.replace_with(green)
    }
}

impl PartialEq for SyntaxToken {
    fn eq(&self, other: &Self) -> bool {
        self.offset == other.offset
            && self.index == other.index
            && self.parent == other.parent
            && self.green.ptr_eq(&other.green)
    }
}

impl Eq for SyntaxToken {}

impl std::hash::Hash for SyntaxToken {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.offset.hash(state);
        self.index.hash(state);
        self.parent.hash(state);
    }
}

impl fmt::Debug for SyntaxToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?}@{:?} {:?}",
            self.kind(),
            self.text_range(),
            self.text()
        )
    }
}

impl fmt::Display for SyntaxToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl SyntaxElement {
    pub fn kind(&self) -> SyntaxKind {
        match self {
            Self::Node(node) => node.kind(),
            Self::Token(token) => token.kind(),
        }
    }

    pub fn text_range(&self) -> TextRange {
        match self {
            Self::Node(node) => node.text_range(),
            Self::Token(token) => token.text_range(),
        }
    }

    pub fn parent(&self) -> Option<SyntaxNode> {
        match self {
            Self::Node(node) => node.parent(),
            Self::Token(token) => Some(token.parent()),
        }
    }

    pub fn next_sibling_or_token(&self) -> Option<SyntaxElement> {
        match self {
            Self::Node(node) => node.next_sibling_or_token(),
            Self::Token(token) => token.next_sibling_or_token(),
        }
    }

    pub fn prev_sibling_or_token(&self) -> Option<SyntaxElement> {
        match self {
            Self::Node(node) => node.prev_sibling_or_token(),
            Self::Token(token) => token.prev_sibling_or_token(),
        }
    }
}

impl From<SyntaxNode> for SyntaxElement {
    fn from(node: SyntaxNode) -> Self {
        Self::Node(node)
    }
}

impl From<SyntaxToken> for SyntaxElement {
    fn from(token: SyntaxToken) -> Self {
        Self::Token(token)
    }
}

/// A walk over a node and everything under it; see [`SyntaxNode::preorder_with_tokens`].
#[derive(Debug)]
pub struct PreorderWithTokens {
    root: SyntaxNode,
    next: Option<WalkEvent<SyntaxElement>>,
}

impl Iterator for PreorderWithTokens {
    type Item = WalkEvent<SyntaxElement>;

    fn next(&mut self) -> Option<Self::Item> {
        let current = self.next.take()?;
        self.next = match &current {
            WalkEvent::Enter(NodeOrToken::Node(node)) => Some(match node.first_child_or_token() {
                Some(child) => WalkEvent::Enter(child),
                None => WalkEvent::Leave(NodeOrToken::Node(node.clone())),
            }),
            WalkEvent::Enter(token @ NodeOrToken::Token(_)) => {
                Some(WalkEvent::Leave(token.clone()))
            }
            WalkEvent::Leave(element) => {
                if element.as_node() == Some(&self.root) {
                    None
                } else {
                    match element.next_sibling_or_token() {
                        Some(next) => Some(WalkEvent::Enter(next)),
                        None => element
                            .parent()
                            .map(|parent| WalkEvent::Leave(parent.into())),
                    }
                }
            }
        };
        Some(current)
    }
}

#[cfg(test)]
#[path = "red_test.rs"]
mod tests;
