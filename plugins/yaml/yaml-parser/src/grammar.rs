//! The YAML grammar. Block collections are laid out by indentation: a mapping's entries and a
//! sequence's items stand at one column, each first on its line (the first may follow a `-`
//! or `?` on the same line), and what belongs to one is indented more. Flow collections are
//! laid out by their brackets and commas.

use devforge_parser_kit::{CompletedMarker, Marker, Parser};
use devforge_syntax::SyntaxKind;
use devforge_yaml_syntax::kinds::{
    ALIAS, ALIAS_NODE, ANCHOR, BLOCK_MAPPING, BLOCK_SCALAR, BLOCK_SEQUENCE, COLON, COMMA, DASH,
    DIRECTIVE, DOC_END, DOC_START, DOCUMENT, DOUBLE_QUOTED, FLOW_MAPPING, FLOW_PAIR, FLOW_SEQUENCE,
    L_BRACK, L_CURLY, MAPPING_ENTRY, PLAIN, QUESTION, R_BRACK, R_CURLY, SCALAR, SEQUENCE_ITEM,
    SINGLE_QUOTED, TAG,
};

/// How a scalar may go on: over the next lines indented at least so far, over the next lines
/// in a flow collection, or not at all (a key).
#[derive(Debug, Clone, Copy)]
enum Mode {
    Block(usize),
    Flow,
    Key,
}

pub(crate) fn stream(p: &mut Parser<'_>) {
    while !p.at_end() {
        document(p);
    }
}

/// At the end, or where a document starts or ends.
fn at_boundary(p: &Parser<'_>) -> bool {
    p.at_end() || p.at(DOC_START) || p.at(DOC_END) || p.at(DIRECTIVE)
}

fn first_on_line(p: &Parser<'_>, n: usize) -> bool {
    p.nth_column(n).1
}

fn document(p: &mut Parser<'_>) {
    let m = p.start();
    while p.at(DIRECTIVE) {
        p.bump(DIRECTIVE);
    }
    p.eat(DOC_START);
    if !at_boundary(p) {
        block_node(p, 0);
    }
    while !at_boundary(p) {
        rest_of_line(p, "yaml.unexpected");
    }
    p.eat(DOC_END);
    m.complete(p, DOCUMENT);
}

/// Reads the rest of the line as an error.
fn rest_of_line(p: &mut Parser<'_>, code: &'static str) {
    let m = p.start();
    p.error(code);
    p.bump_any();
    while !at_boundary(p) && !first_on_line(p, 0) {
        p.bump_any();
    }
    m.complete(p, SyntaxKind::ERROR);
}

/// After a part of a block collection at `indent`: what is left on its line, and lines
/// indented more that no part takes, are errors.
fn strays(p: &mut Parser<'_>, indent: usize) {
    while !at_boundary(p) {
        let (column, first) = p.nth_column(0);
        if !first {
            rest_of_line(p, "yaml.unexpected");
        } else if column > indent {
            rest_of_line(p, "yaml.bad-indentation");
        } else {
            return;
        }
    }
}

fn too_deep(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    let m = p.start();
    p.error("yaml.too-deep");
    p.bump_any();
    Some(m.complete(p, SyntaxKind::ERROR))
}

fn is_property(kind: SyntaxKind) -> bool {
    kind == ANCHOR || kind == TAG
}

/// How many anchors and tags stand from the current token on.
fn properties(p: &Parser<'_>) -> usize {
    let mut n = 0;
    while is_property(p.nth(n)) {
        n += 1;
    }
    n
}

/// Whether an implicit or explicit key starts `n` tokens ahead: `?`, a `:` with no key, or a
/// scalar, alias or flow collection followed by `:` on the same line.
fn is_key(p: &Parser<'_>, n: usize) -> bool {
    let n = n + {
        let mut k = 0;
        while is_property(p.nth(n + k)) {
            k += 1;
        }
        k
    };
    let colon_at = |at: usize| p.nth_at(at, COLON) && !first_on_line(p, at);
    match p.nth(n) {
        QUESTION => true,
        COLON => true,
        PLAIN | SINGLE_QUOTED | DOUBLE_QUOTED | ALIAS => colon_at(n + 1),
        L_BRACK | L_CURLY => p.partner(n).is_some_and(|d| colon_at(n + d + 1)),
        _ => false,
    }
}

/// A node in block context whose lines stand at column `min` or further; its first token may
/// follow its parent's indicator on the same line.
fn block_node(p: &mut Parser<'_>, min: usize) -> Option<CompletedMarker> {
    p.nested(|p| block_node_here(p, min))
        .unwrap_or_else(|| too_deep(p))
}

fn block_node_here(p: &mut Parser<'_>, min: usize) -> Option<CompletedMarker> {
    if at_boundary(p) {
        return None;
    }
    let (column, first) = p.nth_column(0);
    if first && column < min {
        return None;
    }
    let props = properties(p);
    if props > 0 && first_on_line(p, props) && !p.at_end() {
        // `key: &anchor` and the collection on the lines below.
        let m = p.start();
        for _ in 0..props {
            p.bump_any();
        }
        let (column, first) = p.nth_column(0);
        if at_boundary(p) || (first && column < min) {
            return Some(m.complete(p, SCALAR));
        }
        return Some(collection_or_scalar(p, m, column, min));
    }
    let m = p.start();
    Some(collection_or_scalar(p, m, column, min))
}

fn collection_or_scalar(
    p: &mut Parser<'_>,
    m: Marker,
    column: usize,
    min: usize,
) -> CompletedMarker {
    if p.at(DASH) {
        return block_sequence(p, m, p.nth_column(0).0);
    }
    if is_key(p, 0) {
        return block_mapping(p, m, column);
    }
    match inline_node(p, m, Mode::Block(min)) {
        Some(node) => node,
        None => {
            // Nothing a node starts with: read it as an error so that the parse goes on.
            let m = p.start();
            p.error("yaml.unexpected");
            p.bump_any();
            m.complete(p, SyntaxKind::ERROR)
        }
    }
}

fn block_mapping(p: &mut Parser<'_>, m: Marker, indent: usize) -> CompletedMarker {
    loop {
        mapping_entry(p, indent);
        strays(p, indent);
        if at_boundary(p) || p.nth_column(0).0 != indent {
            break;
        }
        if !is_key(p, 0) {
            if p.at(DASH) {
                break;
            }
            rest_of_line(p, "yaml.expected-key");
            strays(p, indent);
            if at_boundary(p) || p.nth_column(0).0 != indent || !is_key(p, 0) {
                break;
            }
        }
    }
    m.complete(p, BLOCK_MAPPING)
}

fn mapping_entry(p: &mut Parser<'_>, indent: usize) {
    let entry = p.start();
    if p.eat(QUESTION) {
        block_node(p, indent + 1);
        let (column, first) = p.nth_column(0);
        if p.at(COLON) && (!first || column == indent) {
            p.bump(COLON);
            value(p, indent);
        }
    } else {
        if !p.at(COLON) {
            let key = p.start();
            inline_node(p, key, Mode::Key);
        }
        if p.eat(COLON) {
            value(p, indent);
        } else {
            p.error("yaml.expected-colon");
        }
    }
    entry.complete(p, MAPPING_ENTRY);
}

/// The value of an entry at `indent`: on its line, indented more on the next, or a sequence
/// at the entry's own column.
fn value(p: &mut Parser<'_>, indent: usize) {
    if at_boundary(p) {
        return;
    }
    let (column, first) = p.nth_column(0);
    let props = properties(p);
    if !first && props > 0 && p.nth_at(props, DASH) && p.nth_column(props) == (indent, true) {
        // `key: &anchor` and a sequence at the key's own column below.
        let m = p.start();
        for _ in 0..props {
            p.bump_any();
        }
        block_sequence(p, m, indent);
    } else if !first || column > indent {
        block_node(p, indent + 1);
    } else if column == indent && p.at(DASH) {
        let m = p.start();
        block_sequence(p, m, indent);
    }
}

fn block_sequence(p: &mut Parser<'_>, m: Marker, indent: usize) -> CompletedMarker {
    loop {
        let item = p.start();
        p.bump(DASH);
        if !at_boundary(p) {
            let (column, first) = p.nth_column(0);
            if !first || column > indent {
                block_node(p, indent + 1);
            }
        }
        item.complete(p, SEQUENCE_ITEM);
        strays(p, indent);
        if at_boundary(p) || !p.at(DASH) || p.nth_column(0).0 != indent {
            break;
        }
    }
    m.complete(p, BLOCK_SEQUENCE)
}

/// A scalar, alias or flow collection with its anchors and tags, in `m`; none if nothing
/// here starts one.
fn inline_node(p: &mut Parser<'_>, m: Marker, mode: Mode) -> Option<CompletedMarker> {
    let mut props = false;
    while is_property(p.current()) {
        p.bump_any();
        props = true;
    }
    let node = match p.current() {
        L_BRACK => p
            .nested(|p| flow_collection(p, R_BRACK))
            .map(|()| FLOW_SEQUENCE),
        L_CURLY => p
            .nested(|p| flow_collection(p, R_CURLY))
            .map(|()| FLOW_MAPPING),
        ALIAS => {
            p.bump(ALIAS);
            Some(ALIAS_NODE)
        }
        PLAIN => {
            p.bump(PLAIN);
            match mode {
                Mode::Block(min) => plain_lines(p, min),
                Mode::Flow => {
                    while p.at(PLAIN) {
                        p.bump(PLAIN);
                    }
                }
                Mode::Key => {}
            }
            Some(SCALAR)
        }
        SINGLE_QUOTED | DOUBLE_QUOTED | BLOCK_SCALAR => {
            p.bump_any();
            Some(SCALAR)
        }
        _ if props => Some(SCALAR),
        _ => None,
    };
    match node {
        Some(kind) => Some(m.complete(p, kind)),
        None if matches!(p.current(), L_BRACK | L_CURLY) => {
            // Too deep to read: the bracket is an error.
            p.error("yaml.too-deep");
            p.bump_any();
            Some(m.complete(p, SyntaxKind::ERROR))
        }
        None => {
            m.abandon(p);
            None
        }
    }
}

/// The next lines of a plain scalar in block context: lines indented at least `min` that
/// hold no key, whatever they start with (`- `, a quote, `&`), are its text.
fn plain_lines(p: &mut Parser<'_>, min: usize) {
    loop {
        let (column, first) = p.nth_column(0);
        let text = matches!(
            p.current(),
            PLAIN | SINGLE_QUOTED | DOUBLE_QUOTED | DASH | QUESTION | ANCHOR | ALIAS | TAG
        );
        if !first || column < min || !text || is_key(p, 0) || at_boundary(p) {
            return;
        }
        p.bump_any();
        while !at_boundary(p) && !first_on_line(p, 0) {
            p.bump_any();
        }
    }
}

/// `[a, b]` or `{a: 1, b}`, from its opening bracket.
fn flow_collection(p: &mut Parser<'_>, close: SyntaxKind) {
    p.bump_any();
    loop {
        if p.eat(close) {
            return;
        }
        if at_boundary(p) {
            p.error("yaml.unclosed-flow");
            return;
        }
        let read = flow_item(p);
        if p.eat(COMMA) || p.at(close) || at_boundary(p) {
            continue;
        }
        p.error("yaml.expected-comma");
        // What no item starts with, a bracket closing another collection among them, is an
        // error of its own.
        if !read || matches!(p.current(), R_BRACK | R_CURLY) {
            let m = p.start();
            p.bump_any();
            m.complete(p, SyntaxKind::ERROR);
        }
    }
}

/// An item of a flow collection: a node, or a pair `key: value`. False if nothing was read.
fn flow_item(p: &mut Parser<'_>) -> bool {
    if p.at(QUESTION) || p.at(COLON) {
        let pair = p.start();
        if p.eat(QUESTION) {
            let key = p.start();
            inline_node(p, key, Mode::Flow);
        }
        if p.eat(COLON) {
            let value = p.start();
            inline_node(p, value, Mode::Flow);
        }
        pair.complete(p, FLOW_PAIR);
        return true;
    }
    let key = p.start();
    let Some(key) = inline_node(p, key, Mode::Flow) else {
        return false;
    };
    if p.at(COLON) {
        let pair = key.precede(p);
        p.bump(COLON);
        let value = p.start();
        inline_node(p, value, Mode::Flow);
        pair.complete(p, FLOW_PAIR);
    }
    true
}
