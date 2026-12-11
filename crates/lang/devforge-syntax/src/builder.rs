//! Building a green tree from the start and end of nodes and the tokens between.

use std::fmt;

use crate::cache::NodeCache;
use crate::green::{GreenElement, GreenNode};
use crate::kind::SyntaxKind;

/// A place in the builder to wrap later: what was added after it can become the children of a
/// node started there with [`GreenNodeBuilder::start_node_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkpoint(usize);

enum Cache<'a> {
    Own(Box<NodeCache>),
    Borrowed(&'a mut NodeCache),
}

/// Builds a green tree in source order: start a node, add its tokens and nodes, finish it.
pub struct GreenNodeBuilder<'a> {
    cache: Cache<'a>,
    /// Nodes started and not finished: their kind and where their children start in `children`.
    parents: Vec<(SyntaxKind, usize)>,
    children: Vec<GreenElement>,
}

impl Default for GreenNodeBuilder<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> GreenNodeBuilder<'a> {
    /// A builder with a cache of its own.
    pub fn new() -> Self {
        Self::with_cache_in(Cache::Own(Box::default()))
    }

    /// A builder sharing tokens and small nodes through `cache`, which may outlive it and serve
    /// other trees too.
    pub fn with_cache(cache: &'a mut NodeCache) -> Self {
        Self::with_cache_in(Cache::Borrowed(cache))
    }

    fn with_cache_in(cache: Cache<'a>) -> Self {
        Self {
            cache,
            parents: Vec::new(),
            children: Vec::new(),
        }
    }

    fn cache(&mut self) -> &mut NodeCache {
        match &mut self.cache {
            Cache::Own(cache) => cache,
            Cache::Borrowed(cache) => cache,
        }
    }

    /// Adds a token to the node being built.
    pub fn token(&mut self, kind: SyntaxKind, text: &str) {
        let token = self.cache().token(kind, text);
        self.children.push(token.into());
    }

    /// Adds an existing subtree, as it is, to the node being built.
    pub fn node(&mut self, node: GreenNode) {
        self.children.push(node.into());
    }

    /// Starts a node; what follows, up to the matching [`Self::finish_node`], is its children.
    pub fn start_node(&mut self, kind: SyntaxKind) {
        self.parents.push((kind, self.children.len()));
    }

    /// Finishes the node started last.
    ///
    /// # Panics
    /// When no node is started.
    pub fn finish_node(&mut self) {
        let (kind, first) = self.parents.pop().expect("finish_node without start_node");
        let children = self.children.split_off(first);
        let node = self.cache().node(kind, children);
        self.children.push(node.into());
    }

    /// The place to wrap from later.
    pub fn checkpoint(&self) -> Checkpoint {
        Checkpoint(self.children.len())
    }

    /// Starts a node whose children begin at `checkpoint`: what was added since becomes its
    /// first children. This is how a parser wraps what it read before it knew what it was
    /// (`a` becoming the left side of `a + b`).
    ///
    /// # Panics
    /// When `checkpoint` lies before the start of the node being built, or past its end.
    pub fn start_node_at(&mut self, checkpoint: Checkpoint, kind: SyntaxKind) {
        let Checkpoint(at) = checkpoint;
        assert!(at <= self.children.len(), "checkpoint past the end");
        if let Some(&(_, first)) = self.parents.last() {
            assert!(at >= first, "checkpoint before the node being built");
        }
        self.parents.push((kind, at));
    }

    /// The finished tree.
    ///
    /// # Panics
    /// When a node is still open, or the top level holds anything but one node.
    pub fn finish(mut self) -> GreenNode {
        assert!(self.parents.is_empty(), "finish with nodes still open");
        assert_eq!(self.children.len(), 1, "a tree needs exactly one root node");
        match self.children.pop() {
            Some(GreenElement::Node(node)) => node,
            _ => panic!("a tree's root must be a node"),
        }
    }
}

impl fmt::Debug for GreenNodeBuilder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GreenNodeBuilder")
            .field("open", &self.parents.len())
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "builder_test.rs"]
mod tests;
