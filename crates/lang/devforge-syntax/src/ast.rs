//! Typed views of syntax nodes. Each language generates its node types from its grammar
//! (`cargo xtask codegen`); they all build on [`AstNode`] and the helpers in [`support`].

use std::fmt;
use std::marker::PhantomData;

use crate::kind::SyntaxKind;
use crate::red::SyntaxNode;

/// A syntax node seen as one kind of construct.
pub trait AstNode: Sized {
    /// True when a node of `kind` can be seen as this type.
    fn can_cast(kind: SyntaxKind) -> bool;

    /// The node seen as this type, when its kind fits.
    fn cast(syntax: SyntaxNode) -> Option<Self>;

    fn syntax(&self) -> &SyntaxNode;
}

/// The child nodes of a node that can be seen as `N`, in order.
pub struct AstChildren<N> {
    parent: SyntaxNode,
    next: usize,
    _kind: PhantomData<N>,
}

impl<N> AstChildren<N> {
    fn new(parent: &SyntaxNode) -> Self {
        Self {
            parent: parent.clone(),
            next: 0,
            _kind: PhantomData,
        }
    }
}

impl<N> Clone for AstChildren<N> {
    fn clone(&self) -> Self {
        Self {
            parent: self.parent.clone(),
            next: self.next,
            _kind: PhantomData,
        }
    }
}

impl<N> fmt::Debug for AstChildren<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AstChildren")
            .field("parent", &self.parent)
            .field("next", &self.next)
            .finish()
    }
}

impl<N: AstNode> Iterator for AstChildren<N> {
    type Item = N;

    fn next(&mut self) -> Option<N> {
        let children = self.parent.green().children();
        while self.next < children.len() {
            let index = self.next;
            self.next += 1;
            let child = &children[index];
            if child.element().as_node().is_some() && N::can_cast(child.element().kind()) {
                return self
                    .parent
                    .child_or_token(index)
                    .and_then(|element| element.into_node())
                    .and_then(N::cast);
            }
        }
        None
    }
}

/// What generated accessors are made of.
pub mod support {
    use super::{AstChildren, AstNode};
    use crate::kind::SyntaxKind;
    use crate::red::{SyntaxNode, SyntaxToken};

    /// The first child that can be seen as `N`.
    pub fn child<N: AstNode>(parent: &SyntaxNode) -> Option<N> {
        children(parent).next()
    }

    /// The `n`th (from zero) child that can be seen as `N`: the right side of `a + b` is the
    /// second expression.
    pub fn nth_child<N: AstNode>(parent: &SyntaxNode, n: usize) -> Option<N> {
        children(parent).nth(n)
    }

    /// Every child that can be seen as `N`.
    pub fn children<N: AstNode>(parent: &SyntaxNode) -> AstChildren<N> {
        AstChildren::new(parent)
    }

    /// The first child token of `kind`.
    pub fn token(parent: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
        token_in(parent, &[kind])
    }

    /// The first child token of one of `kinds`.
    pub fn token_in(parent: &SyntaxNode, kinds: &[SyntaxKind]) -> Option<SyntaxToken> {
        parent
            .children_with_tokens()
            .filter_map(|element| element.into_token())
            .find(|token| kinds.contains(&token.kind()))
    }
}

#[cfg(test)]
#[path = "ast_test.rs"]
mod tests;
