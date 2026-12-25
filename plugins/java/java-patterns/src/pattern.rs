//! Code patterns: Java with variables. `$name$` stands for any one expression, type, statement
//! or name, `$name:regex$` for one whose text the expression describes, and `$name...$` for any
//! number of them, such as all arguments of a call or all statements of a block. A variable
//! written twice stands for the same code both times.
//!
//! A pattern is read as an expression, as statements and as members of a class; each reading
//! that is right Java is looked for. White space and comments do not matter.

use std::collections::BTreeMap;

use devforge_base::{Error, Result};
use devforge_java_syntax::kinds::*;
use devforge_java_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};
use regex::Regex;

use crate::tree::{self, Element, Span};

/// What a variable is called where the parser sees it.
const ONE: &str = "dfOne__";
const MANY: &str = "dfMany__";

#[derive(Debug)]
struct Variable {
    many: bool,
    regex: Option<Regex>,
}

/// The variables of a search, by name.
#[derive(Debug, Default)]
pub struct Variables(BTreeMap<String, Variable>);

/// One way to read a pattern: a node, or some one after the other.
#[derive(Debug)]
struct Reading {
    nodes: Vec<SyntaxNode>,
}

#[derive(Debug)]
pub struct Pattern {
    variables: Variables,
    readings: Vec<Reading>,
}

/// What a variable stands for in a found place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// From the first to the last of its code; empty when it stands for nothing.
    pub span: Span,
    /// Its tokens, to compare it.
    words: Vec<String>,
    /// Whether it needs parentheses as a part of another expression.
    pub compound: bool,
    /// Whether it stands for statements, which end themselves.
    statements: bool,
}

pub type Bindings = BTreeMap<String, Bound>;

/// A place a pattern describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub span: Span,
    pub bindings: Bindings,
    /// Whether it is a part of an expression, so that what replaces it may need parentheses.
    pub operand: bool,
}

/// A piece of a pattern's or a replacement's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Text(&'a str),
    Variable {
        name: &'a str,
        many: bool,
        regex: Option<&'a str>,
    },
}

/// Splits `text` at its variables; what is in quotes stays as it is.
pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let (mut from, mut at) = (0, 0);
    let mut before = ' ';
    while let Some(c) = text[at..].chars().next() {
        if matches!(c, '"' | '\'') {
            let mut escaped = false;
            let end = text[at + 1..].char_indices().find(|(_, d)| {
                let end = *d == c && !escaped || *d == '\n';
                escaped = *d == '\\' && !escaped;
                end
            });
            at = end.map_or(text.len(), |(p, _)| at + 1 + p + 1);
            before = c;
            continue;
        }
        if c == '$'
            && !before.is_alphanumeric()
            && let Some((variable, len)) = variable(&text[at..])
        {
            if from < at {
                found.push(Piece::Text(&text[from..at]));
            }
            found.push(variable);
            at += len;
            from = at;
            before = ' ';
            continue;
        }
        before = c;
        at += c.len_utf8();
    }
    if from < text.len() {
        found.push(Piece::Text(&text[from..]));
    }
    found
}

/// The variable at the start of `text`, and how long it is.
fn variable(text: &str) -> Option<(Piece<'_>, usize)> {
    let len = text[1..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|len| *len > 0)?;
    let name = &text[1..=len];
    let rest = &text[1 + len..];
    let piece = |many, regex| Piece::Variable { name, many, regex };
    if rest.starts_with('$') {
        return Some((piece(false, None), len + 2));
    }
    if rest.starts_with("...$") {
        return Some((piece(true, None), len + 5));
    }
    let regex = rest.strip_prefix(':')?;
    let end = regex.find(['$', '\n']).filter(|end| *end > 0)?;
    regex[end..]
        .starts_with('$')
        .then(|| (piece(false, Some(&regex[..end])), len + 3 + end))
}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self> {
        let mut variables = Variables::default();
        let mut code = String::new();
        for piece in pieces(text.trim()) {
            match piece {
                Piece::Text(text) => code.push_str(text),
                Piece::Variable { name, many, regex } => {
                    code.push_str(if many { MANY } else { ONE });
                    code.push_str(name);
                    let regex = regex
                        .map(|regex| {
                            Regex::new(&format!("^(?:{regex})$")).map_err(|_| {
                                Error::new("patterns.regex-invalid").with("regex", regex)
                            })
                        })
                        .transpose()?;
                    let known = variables
                        .0
                        .entry(name.to_string())
                        .or_insert(Variable { many, regex: None });
                    if known.many != many {
                        return Err(Error::new("patterns.variable-twice").with("name", name));
                    }
                    known.regex = regex.or(known.regex.take());
                }
            }
        }
        if code.trim().is_empty() {
            return Err(Error::new("patterns.empty"));
        }
        let readings = readings(&code);
        if readings.is_empty() {
            return Err(Error::new("patterns.not-java"));
        }
        // Alone, a variable describes everything.
        let all = |reading: &Reading| reading.nodes.iter().all(|node| stands_for(node).is_some());
        if readings.iter().all(all) {
            return Err(Error::new("patterns.everything"));
        }
        Ok(Self {
            variables,
            readings,
        })
    }

    pub fn has(&self, variable: &str) -> bool {
        self.variables.0.contains_key(variable)
    }

    /// The places in the file `root` the pattern describes, in order, none inside another.
    pub fn find(&self, root: &SyntaxNode) -> Vec<Found> {
        let mut found: Vec<Found> = Vec::new();
        let matcher = Matcher {
            variables: &self.variables,
        };
        for node in root.descendants() {
            for reading in &self.readings {
                let [pattern] = reading.nodes.as_slice() else {
                    found.extend(matcher.runs(&reading.nodes, &node));
                    continue;
                };
                let mut bindings = Bindings::new();
                if matcher.node(pattern, &node, &mut bindings) {
                    found.push(Found {
                        span: tree::span(&node),
                        bindings,
                        operand: node
                            .parent()
                            .is_some_and(|p| tree::takes_operands(p.kind())),
                    });
                }
            }
        }
        // The outer one of two, and one of those two readings find.
        found.sort_by_key(|f| (f.span.start, std::cmp::Reverse(f.span.end)));
        let mut end = 0;
        found.retain(|f| {
            let kept = f.span.start >= end;
            if kept {
                end = f.span.end;
            }
            kept
        });
        found
    }
}

/// Parses `code` between `before` and `after`; none when that is not right.
fn parsed(before: &str, code: &str, after: &str) -> Option<SyntaxNode> {
    // A line break, for a pattern that ends with a comment.
    let parse = devforge_java_parser::parse(&format!("{before}{code}\n{after}"));
    parse.errors.is_empty().then(|| parse.syntax())
}

/// Whether `node` is the text from `from` of `len` bytes, white space aside.
fn covers(node: &SyntaxNode, from: usize, code: &str) -> bool {
    let span = tree::span(node);
    span.start >= from
        && code[..span.start - from].trim().is_empty()
        && span.end <= from + code.len()
        && code[span.end - from..].trim().is_empty()
}

/// The ways to read `code`. Parameters need a type and a name, so where it is not right as it
/// is, variables for many are tried as both.
fn readings(code: &str) -> Vec<Reading> {
    let found = plain_readings(code);
    if !found.is_empty() {
        return found;
    }
    let many: Vec<&str> = code
        .match_indices(MANY)
        .map(|(at, _)| {
            let len = code[at..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_');
            &code[at..at + len.count()]
        })
        .collect();
    let mut names = many;
    names.sort_unstable();
    names.dedup();
    // Each set of them, the smaller ones first.
    let mut sets: Vec<usize> = (1..1 << names.len().min(4)).collect();
    sets.sort_by_key(|set: &usize| set.count_ones());
    for set in sets {
        let mut tried = code.to_string();
        for (_, name) in names
            .iter()
            .enumerate()
            .filter(|(at, _)| set & (1 << at) != 0)
        {
            tried = tried.replace(name, &format!("{name} {name}"));
        }
        let found = plain_readings(&tried);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn plain_readings(code: &str) -> Vec<Reading> {
    let mut found = Vec::new();
    let before = "class A { Object a = ";
    if let Some(root) = parsed(before, code, "; }") {
        let node = root
            .descendants()
            .filter(|n| n.parent().is_some_and(|p| p.kind() == VARIABLE_DECLARATOR))
            .find(|n| n.kind() != NAME && covers(n, before.len(), code));
        found.extend(node.map(|node| Reading { nodes: vec![node] }));
    }
    let inside = |before: &str, after: &str, holder: SyntaxKind| {
        let root = parsed(before, code, after)?;
        let holder = root.descendants().find(|n| n.kind() == holder)?;
        // Nothing of the pattern may close what is around it.
        let whole = tree::span(&holder);
        let nodes: Vec<SyntaxNode> = holder.children().collect();
        (whole.end + after.trim_start_matches('}').len() + 1 >= before.len() + code.len()
            && !nodes.is_empty()
            && root
                .descendants()
                .filter(|n| n.kind() == CLASS_DECL)
                .count()
                == 1 + nodes_of(&nodes, CLASS_DECL))
        .then_some(Reading { nodes })
    };
    found.extend(inside("class A { void a() {", "} }", BLOCK));
    found.extend(inside("class A {", "}", CLASS_BODY));
    found
}

fn nodes_of(nodes: &[SyntaxNode], kind: SyntaxKind) -> usize {
    nodes
        .iter()
        .flat_map(SyntaxNode::descendants)
        .filter(|n| n.kind() == kind)
        .count()
}

/// The variable `node` is all of, and whether it stands for many.
fn stands_for(node: &SyntaxNode) -> Option<(String, bool)> {
    let mut words = tree::tokens(node).filter(|t| t.kind() != SEMICOLON);
    let (name, many) = named(&words.next()?)?;
    match node.kind() {
        EXPR_STMT | NAME_EXPR | CLASS_TYPE | NAME => words.next().is_none(),
        // `$all...$` as parameters: see `readings`.
        PARAM => many && words.next().and_then(|t| named(&t)) == Some((name.clone(), true)),
        _ => false,
    }
    .then_some((name, many))
}

fn named(token: &SyntaxToken) -> Option<(String, bool)> {
    let text = token.text();
    let one = text.strip_prefix(ONE).map(|name| (name.to_string(), false));
    one.or_else(|| text.strip_prefix(MANY).map(|name| (name.to_string(), true)))
}

struct Matcher<'a> {
    variables: &'a Variables,
}

impl Matcher<'_> {
    /// Binds `name` to `elements`; false when it stands for something else already.
    fn bind(
        &self,
        pattern: &SyntaxNode,
        name: &str,
        elements: &[Element],
        at: usize,
        bindings: &mut Bindings,
    ) -> bool {
        let spans = || elements.iter().map(tree::element_span);
        let span = Span {
            start: spans().map(|s| s.start).min().unwrap_or(at),
            end: spans().map(|s| s.end).max().unwrap_or(at),
        };
        let words: Vec<String> = elements
            .iter()
            .flat_map(tree::element_tokens)
            .map(|token| token.text().to_string())
            .collect();
        if let Some(regex) = self.variables.0.get(name).and_then(|v| v.regex.as_ref())
            && !regex.is_match(&words.concat())
        {
            return false;
        }
        if let Some(bound) = bindings.get(name) {
            return bound.words == words;
        }
        let compound = matches!(elements, [Element::Node(node)] if tree::is_compound(node.kind()));
        let bound = Bound {
            span,
            words,
            compound,
            statements: pattern.kind() == EXPR_STMT,
        };
        bindings.insert(name.to_string(), bound);
        true
    }

    fn node(&self, pattern: &SyntaxNode, node: &SyntaxNode, bindings: &mut Bindings) -> bool {
        if let Some((name, false)) = stands_for(pattern) {
            let fits = match pattern.kind() {
                // `$name$;`
                EXPR_STMT => tree::is_statement(node.kind()),
                NAME_EXPR => tree::is_expression(node.kind()),
                CLASS_TYPE => tree::is_type(node.kind()),
                kind => kind == node.kind(),
            };
            let one = [Element::Node(node.clone())];
            return fits && self.bind(pattern, &name, &one, 0, bindings);
        }
        if pattern.kind() != node.kind() {
            return false;
        }
        let wanted = tree::elements(pattern);
        let given = tree::elements(node);
        if pattern.kind() == MODIFIERS {
            // In any order, and others may be there.
            return wanted.iter().all(|w| {
                given.iter().any(|g| {
                    let mut tried = bindings.clone();
                    let fits = self.element(w, g, &mut tried);
                    if fits {
                        *bindings = tried;
                    }
                    fits
                })
            });
        }
        self.sequence(&wanted, &given, true, bindings).is_some()
    }

    fn element(&self, pattern: &Element, element: &Element, bindings: &mut Bindings) -> bool {
        match (pattern, element) {
            (Element::Node(pattern), Element::Node(node)) => self.node(pattern, node, bindings),
            (Element::Token(pattern), Element::Token(token)) => {
                pattern.kind() == token.kind() && pattern.text() == token.text()
            }
            _ => false,
        }
    }

    /// Matches `wanted` with the first of `given`, or with all when `whole`; how many it took.
    fn sequence(
        &self,
        wanted: &[Element],
        given: &[Element],
        whole: bool,
        bindings: &mut Bindings,
    ) -> Option<usize> {
        let Some((first, rest)) = wanted.split_first() else {
            return (!whole || given.is_empty()).then_some(0);
        };
        // Modifiers the pattern says nothing about may be there.
        let is_modifiers = |e: &Element| matches!(e, Element::Node(n) if n.kind() == MODIFIERS);
        if given.first().is_some_and(is_modifiers) && !is_modifiers(first) {
            let taken = self.sequence(wanted, &given[1..], whole, bindings)?;
            return Some(1 + taken);
        }
        let many = |element: &Element| match element {
            Element::Node(node) => stands_for(node)
                .filter(|(_, many)| *many)
                .map(|(name, _)| (node.clone(), name)),
            Element::Token(_) => None,
        };
        let is_comma =
            |e: Option<&Element>| matches!(e, Some(Element::Token(t)) if t.kind() == COMMA);
        let mut attempt = |wanted: &[Element], take: usize, many: Option<&(SyntaxNode, String)>| {
            let mut tried = bindings.clone();
            if let Some((node, name)) = many {
                let at = given.first().map_or(0, |e| tree::element_span(e).start);
                if !self.bind(node, name, &given[..take], at, &mut tried) {
                    return None;
                }
            }
            let taken = self.sequence(wanted, &given[take..], whole, &mut tried)?;
            *bindings = tried;
            Some(take + taken)
        };
        if let Some(name) = many(first) {
            // For nothing, with the comma after it.
            if is_comma(rest.first())
                && let Some(taken) = attempt(&rest[1..], 0, Some(&name))
            {
                return Some(taken);
            }
            return (0..=given.len()).find_map(|take| {
                let taken = &given[..take];
                let whole_ones = !is_comma(taken.first()) && !is_comma(taken.last());
                let nodes = taken
                    .iter()
                    .all(|e| matches!(e, Element::Node(_)) || is_comma(Some(e)));
                (whole_ones && nodes)
                    .then(|| attempt(rest, take, Some(&name)))
                    .flatten()
            });
        }
        // For nothing, with the comma before it.
        if is_comma(Some(first))
            && let Some(name) = rest.first().and_then(many)
            && let Some(taken) = attempt(&rest[1..], 0, Some(&name))
        {
            return Some(taken);
        }
        let mut tried = bindings.clone();
        if !self.element(first, given.first()?, &mut tried) {
            return None;
        }
        let taken = self.sequence(rest, &given[1..], whole, &mut tried)?;
        *bindings = tried;
        Some(1 + taken)
    }

    /// The places among the children of `holder` where `wanted` come one after the other.
    fn runs(&self, wanted: &[SyntaxNode], holder: &SyntaxNode) -> Vec<Found> {
        if !matches!(holder.kind(), BLOCK | SWITCH_GROUP | CLASS_BODY | ENUM_BODY) {
            return Vec::new();
        }
        let wanted: Vec<Element> = wanted.iter().cloned().map(Element::Node).collect();
        let given: Vec<Element> = holder.children().map(Element::Node).collect();
        let mut found = Vec::new();
        let mut at = 0;
        while at < given.len() {
            let mut bindings = Bindings::new();
            let taken = self.sequence(&wanted, &given[at..], false, &mut bindings);
            let Some(taken) = taken.filter(|taken| *taken > 0) else {
                at += 1;
                continue;
            };
            let last = &given[at + taken - 1];
            found.push(Found {
                span: Span {
                    start: tree::element_span(&given[at]).start,
                    end: tree::element_span(last).end,
                },
                bindings,
                operand: false,
            });
            at += taken;
        }
        found
    }
}

/// What a found place becomes: `template` with the code its variables stand for in `text`.
#[derive(Debug)]
pub struct Template<'a> {
    pieces: Vec<Piece<'a>>,
    /// It is an expression that needs parentheses as a part of another.
    compound: bool,
}

impl<'a> Template<'a> {
    pub fn parse(template: &'a str, pattern: &Pattern) -> Result<Self> {
        let pieces = pieces(template.trim());
        let mut code = String::new();
        for piece in &pieces {
            match piece {
                Piece::Text(text) => code.push_str(text),
                Piece::Variable { name, .. } => {
                    if !pattern.has(name) {
                        return Err(Error::new("patterns.variable-unknown").with("name", *name));
                    }
                    code.push_str(ONE);
                    code.push_str(name);
                }
            }
        }
        let compound = readings(&code)
            .first()
            .is_some_and(|r| matches!(r.nodes.as_slice(), [n] if tree::is_compound(n.kind())));
        Ok(Self { pieces, compound })
    }

    pub fn fill(&self, text: &str, found: &Found) -> String {
        let line = text[..found.span.start].rfind('\n').map_or(0, |p| p + 1);
        let indent: String = text[line..]
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .collect();
        let mut filled = String::new();
        // The `;` after a variable for statements is not one of the code.
        let mut ended = false;
        for (at, piece) in self.pieces.iter().enumerate() {
            match piece {
                Piece::Text(text) => {
                    let text = if std::mem::take(&mut ended) {
                        text.strip_prefix(';').unwrap_or(text)
                    } else {
                        text
                    };
                    filled.push_str(&text.replace('\n', &format!("\n{indent}")));
                }
                Piece::Variable { name, .. } => {
                    let Some(bound) = found.bindings.get(*name) else {
                        continue;
                    };
                    ended = bound.statements;
                    let code = &text[bound.span.start..bound.span.end];
                    if code.is_empty() {
                        // Its comma goes too.
                        let kept = filled.trim_end().trim_end_matches(',').len();
                        filled.truncate(kept.max(filled.trim_end_matches([',', ' ']).len()));
                        continue;
                    }
                    let next = match self.pieces.get(at + 1) {
                        Some(Piece::Text(text)) => text.trim_start().chars().next(),
                        Some(Piece::Variable { .. }) => Some('$'),
                        None => None,
                    };
                    let before = filled.trim_end();
                    let free = (before.is_empty()
                        || before.ends_with(['(', ',', '{', ';', '['])
                        || before.ends_with("return")
                        || before.ends_with("->")
                        || before.ends_with('=') && !before.ends_with("=="))
                        && next.is_none_or(|c| matches!(c, ')' | ',' | ';' | ']' | '}'));
                    if bound.compound && !free {
                        filled.push_str(&format!("({code})"));
                    } else {
                        filled.push_str(code);
                    }
                }
            }
        }
        if self.compound && found.operand {
            filled = format!("({filled})");
        }
        filled
    }
}

#[cfg(test)]
#[path = "pattern_test.rs"]
mod tests;
