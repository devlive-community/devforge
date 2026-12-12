use devforge_text::{TextRange, TextSize};

use super::{GreenElement, GreenNode, GreenToken};
use crate::kind::{LanguageId, SyntaxKind};

const LANG: LanguageId = LanguageId::new(1);
const ROOT: SyntaxKind = SyntaxKind::new(LANG, 1);
const WORD: SyntaxKind = SyntaxKind::new(LANG, 2);
const EMPTY: SyntaxKind = SyntaxKind::new(LANG, 3);

fn token(text: &str) -> GreenElement {
    GreenToken::new(WORD, text).into()
}

#[test]
fn nodes_add_up_their_children() {
    let node = GreenNode::new(ROOT, [token("ab"), token(""), token("cde")]);
    assert_eq!(node.text_len(), TextSize::new(5));
    assert_eq!(node.text(), "abcde");
    let ranges: Vec<_> = node.children().iter().map(|child| child.range()).collect();
    assert_eq!(
        ranges,
        [
            TextRange::new(0.into(), 2.into()),
            TextRange::new(2.into(), 2.into()),
            TextRange::new(2.into(), 5.into()),
        ]
    );
}

#[test]
fn finds_the_child_holding_an_offset() {
    let inner = GreenNode::new(EMPTY, []);
    let node = GreenNode::new(ROOT, [token("ab"), inner.into(), token("cde"), token("")]);
    let at = |offset: u32| node.child_index_at(TextSize::new(offset));
    assert_eq!(at(0), Some(0));
    assert_eq!(at(1), Some(0));
    // The empty node between holds nothing; the next child starts here.
    assert_eq!(at(2), Some(2));
    assert_eq!(at(4), Some(2));
    assert_eq!(at(5), None);
    assert_eq!(
        GreenNode::new(ROOT, []).child_index_at(TextSize::ZERO),
        None
    );
}

#[test]
fn replacing_a_child_shares_the_others() {
    let left = GreenNode::new(EMPTY, [token("left")]);
    let node = GreenNode::new(ROOT, [left.clone().into(), token("x")]);
    let replaced = node.replace_child(1, token("yy"));
    assert_eq!(replaced.text(), "leftyy");
    assert!(
        replaced.children()[0]
            .element()
            .as_node()
            .expect("node")
            .ptr_eq(&left)
    );
    let spliced = node.splice_children(0..1, [token("a"), token("b")]);
    assert_eq!(spliced.text(), "abx");
    assert_eq!(spliced.children().len(), 3);
    // Green trees compare by structure.
    assert_eq!(
        node,
        GreenNode::new(
            ROOT,
            [GreenNode::new(EMPTY, [token("left")]).into(), token("x")]
        )
    );
    assert!(!node.ptr_eq(&node.replace_child(1, token("x"))));
}

/// A chain of nodes `depth` deep, each holding the next and a token.
fn chain(depth: usize) -> GreenNode {
    let mut node = GreenNode::new(ROOT, [token("x")]);
    for _ in 0..depth {
        node = GreenNode::new(ROOT, [GreenElement::Node(node), token("y")]);
    }
    node
}

#[test]
fn deep_trees_need_no_deep_stack() {
    // Deep enough to overflow any recursion over it.
    let depth = 200_000;
    let a = chain(depth);
    let b = chain(depth);
    assert_eq!(a.text().len(), depth + 1);
    assert!(a == b);
    let hash = |node: &GreenNode| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        node.hash(&mut hasher);
        hasher.finish()
    };
    assert_eq!(hash(&a), hash(&b));
    assert!(a != chain(depth - 1));
    // A cursor at the bottom holds every parent.
    let root = crate::SyntaxNode::new_root(a);
    let bottom = root.descendants().last().expect("bottom");
    drop(root);
    assert_eq!(bottom.ancestors().count(), depth + 1);
    drop(bottom);
    drop(b);
}
