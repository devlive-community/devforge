use crate::cache::NodeCache;
use crate::kind::{LanguageId, SyntaxKind};
use crate::{GreenElement, GreenNodeBuilder};

const LANG: LanguageId = LanguageId::new(1);
const ROOT: SyntaxKind = SyntaxKind::new(LANG, 1);
const BINARY: SyntaxKind = SyntaxKind::new(LANG, 2);
const NAME: SyntaxKind = SyntaxKind::new(LANG, 3);
const PLUS: SyntaxKind = SyntaxKind::new(LANG, 4);
const SPACE: SyntaxKind = SyntaxKind::new(LANG, 5);

#[test]
fn wraps_what_came_before_a_checkpoint() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(ROOT);
    let before = builder.checkpoint();
    builder.token(NAME, "a");
    builder.start_node_at(before, BINARY);
    builder.token(SPACE, " ");
    builder.token(PLUS, "+");
    builder.token(NAME, "b");
    builder.finish_node();
    builder.finish_node();
    let root = builder.finish();
    assert_eq!(root.text(), "a +b");
    assert_eq!(root.children().len(), 1);
    let binary = root.children()[0].element().as_node().expect("binary");
    assert_eq!(binary.kind(), BINARY);
    assert_eq!(binary.children().len(), 4);
}

#[test]
fn a_cache_shares_tokens_and_small_nodes() {
    let mut cache = NodeCache::new();
    let mut build = |text: &str| {
        let mut builder = GreenNodeBuilder::with_cache(&mut cache);
        builder.start_node(ROOT);
        for word in text.split(' ') {
            builder.start_node(BINARY);
            builder.token(NAME, word);
            builder.finish_node();
        }
        builder.finish_node();
        builder.finish()
    };
    let first = build("a b a");
    let second = build("a b");
    let node = |root: &crate::GreenNode, index: usize| match root.children()[index].element() {
        GreenElement::Node(node) => node.clone(),
        GreenElement::Token(_) => panic!("a node"),
    };
    assert!(node(&first, 0).ptr_eq(&node(&first, 2)));
    assert!(node(&first, 1).ptr_eq(&node(&second, 1)));
    // Two words, their two wrappers and the two roots, which are small too.
    assert_eq!(cache.len(), 6);
    cache.clear();
    assert!(cache.is_empty());
}

#[test]
fn large_nodes_are_not_kept() {
    let mut cache = NodeCache::new();
    let long = "x".repeat(200);
    let mut builder = GreenNodeBuilder::with_cache(&mut cache);
    builder.start_node(ROOT);
    builder.token(NAME, &long);
    builder.finish_node();
    builder.finish();
    // The token is shared; the node over 128 bytes is not.
    assert_eq!(cache.len(), 1);
}

#[test]
#[should_panic(expected = "checkpoint before the node being built")]
fn a_checkpoint_cannot_reach_out_of_its_node() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(ROOT);
    let outside = builder.checkpoint();
    builder.token(NAME, "a");
    builder.start_node(BINARY);
    builder.token(NAME, "b");
    builder.start_node_at(outside, BINARY);
}
