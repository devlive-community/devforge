//! Sharing equal tokens and small nodes.

use std::collections::HashMap;
use std::fmt;

use devforge_text::TextSize;

use crate::green::{GreenElement, GreenNode, GreenToken};
use crate::kind::SyntaxKind;

/// Nodes with more children than this are never shared.
const MAX_CHILDREN: usize = 3;

/// Nodes covering more text than this are never shared, so the cache never keeps a large
/// subtree alive.
const MAX_NODE_LEN: TextSize = TextSize::new(128);

/// Makes equal tokens, and equal small nodes, one shared value. Most of a file's tokens are
/// keywords, punctuation, names and whitespace that repeat, so a tree built through a cache
/// takes far less memory. A cache can serve many trees, one after another or (behind a lock)
/// several at once.
#[derive(Default)]
pub struct NodeCache {
    tokens: HashMap<SyntaxKind, HashMap<Box<str>, GreenToken>>,
    nodes: HashMap<NodeKey, GreenNode>,
}

/// A small node's kind and the identities of its children. Children are themselves shared
/// values when they come from the cache, and the cache keeps them alive, so their addresses
/// stay theirs.
#[derive(PartialEq, Eq, Hash)]
struct NodeKey {
    kind: SyntaxKind,
    len: u8,
    children: [usize; MAX_CHILDREN],
}

impl NodeCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The shared token for `kind` and `text`.
    pub fn token(&mut self, kind: SyntaxKind, text: &str) -> GreenToken {
        let texts = self.tokens.entry(kind).or_default();
        if let Some(token) = texts.get(text) {
            return token.clone();
        }
        let token = GreenToken::new(kind, text);
        texts.insert(text.into(), token.clone());
        token
    }

    /// The node for `kind` and `children`: a shared one when it is small, else a new one.
    pub fn node(&mut self, kind: SyntaxKind, children: Vec<GreenElement>) -> GreenNode {
        if children.len() > MAX_CHILDREN {
            return GreenNode::new(kind, children);
        }
        let len: u32 = children.iter().map(|child| child.text_len().raw()).sum();
        if len > MAX_NODE_LEN.raw() {
            return GreenNode::new(kind, children);
        }
        let mut addrs = [0; MAX_CHILDREN];
        for (addr, child) in addrs.iter_mut().zip(&children) {
            *addr = child.addr();
        }
        let key = NodeKey {
            kind,
            // At most `MAX_CHILDREN`, checked above.
            len: children.len() as u8,
            children: addrs,
        };
        self.nodes
            .entry(key)
            .or_insert_with(|| GreenNode::new(kind, children))
            .clone()
    }

    /// How many distinct tokens and nodes the cache holds.
    pub fn len(&self) -> usize {
        self.tokens.values().map(HashMap::len).sum::<usize>() + self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lets go of everything shared so far. Trees already built keep their parts.
    pub fn clear(&mut self) {
        self.tokens.clear();
        self.nodes.clear();
    }
}

impl fmt::Debug for NodeCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeCache")
            .field(
                "tokens",
                &self.tokens.values().map(HashMap::len).sum::<usize>(),
            )
            .field("nodes", &self.nodes.len())
            .finish()
    }
}
