use std::collections::HashSet;

use devforge_text::{TextRange, TextSize};

use super::{NodeOrToken, SyntaxNode, SyntaxToken, TokenAtOffset, WalkEvent};
use crate::kind::{LanguageId, SyntaxKind};
use crate::{GreenNode, GreenNodeBuilder, GreenToken};

const LANG: LanguageId = LanguageId::new(1);
const FILE: SyntaxKind = SyntaxKind::new(LANG, 1);
const CALL: SyntaxKind = SyntaxKind::new(LANG, 2);
const ARGS: SyntaxKind = SyntaxKind::new(LANG, 3);
const NAME: SyntaxKind = SyntaxKind::new(LANG, 4);
const PUNCT: SyntaxKind = SyntaxKind::new(LANG, 5);
const SPACE: SyntaxKind = SyntaxKind::new(LANG, 6);

fn name(kind: SyntaxKind) -> String {
    match kind {
        FILE => "FILE",
        CALL => "CALL",
        ARGS => "ARGS",
        NAME => "NAME",
        PUNCT => "PUNCT",
        SPACE => "SPACE",
        _ if kind.is_error() => "ERROR",
        _ => "?",
    }
    .to_string()
}

/// `f(a, b) g()`: two calls, an empty argument list in the second.
fn tree() -> SyntaxNode {
    let mut b = GreenNodeBuilder::new();
    b.start_node(FILE);
    b.start_node(CALL);
    b.token(NAME, "f");
    b.start_node(ARGS);
    b.token(PUNCT, "(");
    b.token(NAME, "a");
    b.token(PUNCT, ",");
    b.token(SPACE, " ");
    b.token(NAME, "b");
    b.token(PUNCT, ")");
    b.finish_node();
    b.finish_node();
    b.token(SPACE, " ");
    b.start_node(CALL);
    b.token(NAME, "g");
    b.start_node(ARGS);
    b.finish_node();
    b.start_node(SyntaxKind::ERROR);
    b.token(PUNCT, "(");
    b.token(PUNCT, ")");
    b.finish_node();
    b.finish_node();
    b.finish_node();
    SyntaxNode::new_root(b.finish())
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

fn texts(tokens: impl Iterator<Item = SyntaxToken>) -> Vec<String> {
    tokens.map(|token| token.text().to_string()).collect()
}

#[test]
fn the_tree_keeps_every_byte() {
    let root = tree();
    assert_eq!(root.text(), "f(a, b) g()");
    assert_eq!(root.to_string(), "f(a, b) g()");
    assert_eq!(root.text_range(), range(0, 11));
    assert_eq!(
        root.debug_tree_with(name),
        "\
FILE@0..11
  CALL@0..7
    NAME@0..1 \"f\"
    ARGS@1..7
      PUNCT@1..2 \"(\"
      NAME@2..3 \"a\"
      PUNCT@3..4 \",\"
      SPACE@4..5 \" \"
      NAME@5..6 \"b\"
      PUNCT@6..7 \")\"
  SPACE@7..8 \" \"
  CALL@8..11
    NAME@8..9 \"g\"
    ARGS@9..9
    ERROR@9..11
      PUNCT@9..10 \"(\"
      PUNCT@10..11 \")\"
"
    );
}

#[test]
fn walks_children_siblings_and_parents() {
    let root = tree();
    let calls: Vec<_> = root.children().collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].next_sibling(), Some(calls[1].clone()));
    assert_eq!(calls[1].prev_sibling(), Some(calls[0].clone()));
    assert_eq!(calls[1].next_sibling(), None);
    assert_eq!(calls[0].index(), 0);
    assert_eq!(calls[1].index(), 2);
    let space = calls[0].next_sibling_or_token().expect("space");
    assert_eq!(space.kind(), SPACE);
    assert_eq!(space.text_range(), range(7, 8));
    assert_eq!(root.first_child(), Some(calls[0].clone()));
    assert_eq!(root.last_child(), Some(calls[1].clone()));
    assert_eq!(
        calls[1].last_child().map(|node| node.kind()),
        Some(SyntaxKind::ERROR)
    );
    let args = calls[0].children().next().expect("args");
    assert_eq!(args.parent(), Some(calls[0].clone()));
    assert_eq!(args.ancestors().count(), 3);
    assert_eq!(args.root(), root);
    assert_eq!(
        root.first_token().map(|t| t.text().to_string()),
        Some("f".into())
    );
    assert_eq!(
        root.last_token().map(|t| t.text().to_string()),
        Some(")".into())
    );
    assert_eq!(
        calls[1].children().next().expect("empty").first_token(),
        None
    );
}

#[test]
fn steps_from_token_to_token_across_nodes() {
    let root = tree();
    let first = root.first_token().expect("first");
    let forward = texts(std::iter::successors(Some(first), SyntaxToken::next_token));
    assert_eq!(
        forward,
        ["f", "(", "a", ",", " ", "b", ")", " ", "g", "(", ")"]
    );
    let last = root.last_token().expect("last");
    let mut backward = texts(std::iter::successors(Some(last), SyntaxToken::prev_token));
    backward.reverse();
    assert_eq!(backward, forward);
}

#[test]
fn walks_in_preorder() {
    let root = tree();
    let kinds: Vec<_> = root.descendants().map(|node| name(node.kind())).collect();
    assert_eq!(kinds, ["FILE", "CALL", "ARGS", "CALL", "ARGS", "ERROR"]);
    let mut depth = 0i32;
    let mut entered = 0;
    for event in root.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(_) => {
                depth += 1;
                entered += 1;
            }
            WalkEvent::Leave(_) => depth -= 1,
        }
        assert!(depth >= 0);
    }
    assert_eq!(depth, 0);
    assert_eq!(entered, 6 + 11);
    // A walk from an inner node stays inside it.
    let args = root.descendants().nth(2).expect("args");
    let inside = args
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token);
    assert_eq!(texts(inside), ["(", "a", ",", " ", "b", ")"]);
}

#[test]
fn finds_tokens_at_offsets() {
    let root = tree();
    let at = |offset: u32| match root.token_at_offset(TextSize::new(offset)) {
        TokenAtOffset::None => "none".to_string(),
        TokenAtOffset::Single(token) => token.text().to_string(),
        TokenAtOffset::Between(left, right) => format!("{}|{}", left.text(), right.text()),
    };
    assert_eq!(at(0), "f");
    assert_eq!(at(1), "f|(");
    assert_eq!(at(9), "g|(");
    assert_eq!(at(11), ")");
    assert_eq!(at(12), "none");
    let between = root.token_at_offset(TextSize::new(4));
    assert_eq!(between.clone().left_biased().map(|t| t.kind()), Some(PUNCT));
    assert_eq!(between.right_biased().map(|t| t.kind()), Some(SPACE));
}

#[test]
fn finds_the_covering_element() {
    let root = tree();
    let kind = |start, end| name(root.covering_element(range(start, end)).kind());
    assert_eq!(kind(2, 3), "NAME");
    assert_eq!(kind(2, 6), "ARGS");
    assert_eq!(kind(0, 7), "CALL");
    assert_eq!(kind(5, 9), "FILE");
    assert_eq!(kind(9, 11), "ERROR");
    // An empty range where two tokens meet goes to the first.
    assert_eq!(
        root.covering_element(range(3, 3))
            .as_token()
            .map(|t| t.text().to_string()),
        Some("a".into())
    );
}

#[test]
fn replacing_shares_everything_off_the_path() {
    let root = tree();
    let b = root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.text() == "b")
        .expect("b");
    let new_root = SyntaxNode::new_root(b.replace_with(GreenToken::new(NAME, "bee")));
    assert_eq!(new_root.text(), "f(a, bee) g()");
    let old_g = root.last_child().expect("g");
    let new_g = new_root.last_child().expect("g");
    assert!(old_g.green().ptr_eq(new_g.green()));
    assert_ne!(old_g, new_g, "the shared call moved");

    let args = new_root.descendants().nth(2).expect("args");
    let emptied = SyntaxNode::new_root(args.replace_with(GreenNode::new(ARGS, [])));
    assert_eq!(emptied.text(), "f g()");
}

#[test]
fn nodes_are_equal_by_place_and_can_go_to_other_threads() {
    let root = tree();
    let first: HashSet<_> = root.descendants().collect();
    let second: HashSet<_> = root.descendants().collect();
    assert_eq!(first.len(), 6);
    assert_eq!(first, second);
    let tokens: HashSet<_> = root
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .collect();
    assert_eq!(tokens.len(), 11);
    let text = std::thread::spawn(move || root.text())
        .join()
        .expect("thread");
    assert_eq!(text, "f(a, b) g()");
}

/// A small, repeatable source of numbers for the generated trees.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn random_tree(rng: &mut Lcg, b: &mut GreenNodeBuilder<'_>, depth: u32, source: &mut String) {
    for _ in 0..rng.below(5) {
        if depth < 4 && rng.below(3) == 0 {
            b.start_node(CALL);
            random_tree(rng, b, depth + 1, source);
            b.finish_node();
        } else {
            let text = ["", "a", "bc", " ", "(", "é", "日本"][rng.below(7) as usize];
            b.token(NAME, text);
            source.push_str(text);
        }
    }
}

#[test]
fn generated_trees_hold_together() {
    let mut rng = Lcg(7);
    for _ in 0..300 {
        let mut b = GreenNodeBuilder::new();
        let mut source = String::new();
        b.start_node(FILE);
        random_tree(&mut rng, &mut b, 0, &mut source);
        b.finish_node();
        let root = SyntaxNode::new_root(b.finish());
        assert_eq!(root.text(), source);
        let tokens: Vec<_> = root
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .collect();
        // Tokens follow each other without gaps, and stepping finds them all.
        let mut end = TextSize::ZERO;
        for token in &tokens {
            assert_eq!(token.text_range().start(), end);
            end = token.text_range().end();
        }
        let stepped = root
            .first_token()
            .map(|first| std::iter::successors(Some(first), SyntaxToken::next_token).count());
        assert_eq!(stepped.unwrap_or(0), tokens.len());
        // The start of every non-empty token finds that token, inside all its ancestors.
        for token in tokens.iter().filter(|token| !token.text().is_empty()) {
            let start = token.text_range().start();
            let found = root.token_at_offset(start).right_biased().expect("token");
            assert_eq!(found, *token);
            for node in token.ancestors() {
                assert!(node.text_range().contains_range(token.text_range()));
            }
        }
    }
}
