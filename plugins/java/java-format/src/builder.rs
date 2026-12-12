//! The document of a Java syntax tree.
//!
//! Every node lays out its children one after another; what goes between two of them, a
//! [`Sep`], depends on the node and on the two tokens that meet there. Comments are children
//! like any other: a line break the text had around one is kept, and a line comment always
//! ends its line.

use devforge_format::{
    Doc, align, concat, group, hard_line, indent, line, literal, soft_line, text,
};
use devforge_java_syntax::kinds::{
    ANNOTATION, ANNOTATION_ARGS, ANNOTATION_TYPE_DECL, ARGUMENTS, ARRAY_INIT, BINARY_EXPR, BLOCK,
    BLOCK_COMMENT, CLASS_BODY, CLASS_DECL, COLON, COMMA, CONDITIONAL_EXPR, CONSTRUCTOR_DECL,
    DO_STMT, DOC_COMMENT, ELEMENT_ARRAY, ELSE_KW, EMPTY_STMT, ENUM_BODY, ENUM_DECL, EXTENDS_CLAUSE,
    FOR_EACH_STMT, FOR_STMT, IF_STMT, IMPLEMENTS_CLAUSE, INTERFACE_DECL, L_CURLY, L_PAREN,
    LABELED_STMT, LAMBDA_EXPR, LAMBDA_PARAMS, LINE_COMMENT, METHOD_DECL, MODIFIERS, MODULE_DECL,
    NEW_EXPR, PARAM_LIST, PERMITS_CLAUSE, QUESTION, R_CURLY, R_PAREN, RECORD_DECL, RECORD_HEADER,
    RECORD_PATTERN, RESOURCE_LIST, SEMICOLON, SOURCE_FILE, SWITCH_BLOCK, SWITCH_EXPR, SWITCH_GROUP,
    TEXT_BLOCK, THROWS_CLAUSE, WHILE_KW, WHILE_STMT, WHITESPACE,
};
use devforge_java_syntax::kinds::{ASSIGN_EXPR, VARIABLE_DECLARATOR};
use devforge_syntax::{NodeOrToken, SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

use crate::JavaStyle;
use crate::spacing;

/// What goes between two parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    None,
    Space,
    /// A space, or a line break where the group breaks.
    Line,
    /// Nothing, or a line break where the group breaks.
    Soft,
    /// A line break.
    Hard,
    /// A line break, and the empty lines the text had there, up to the style's limit.
    Lines,
    /// [`Sep::Lines`] where the text had a line break, else a space.
    Keep,
    /// The next part on a line of its own, one level in: the body of an `if` that is not a
    /// block.
    Body,
}

/// Two parts that meet, and the tokens that meet there.
struct Pair<'e> {
    prev: &'e SyntaxElement,
    next: &'e SyntaxElement,
    last: SyntaxToken,
    first: SyntaxToken,
}

/// The document of the file under `root`.
pub fn build(root: &SyntaxNode, style: &JavaStyle) -> Doc {
    Builder { style }.node(root)
}

struct Builder<'a> {
    style: &'a JavaStyle,
}

impl Builder<'_> {
    fn node(&self, node: &SyntaxNode) -> Doc {
        let items = elements(node);
        match node.kind() {
            SOURCE_FILE => self.seq(&items, |_| Sep::Lines),
            BLOCK | CLASS_BODY | SWITCH_BLOCK | ENUM_BODY | MODULE_DECL => {
                self.braced(node, &items)
            }
            ARRAY_INIT | ELEMENT_ARRAY => self.array(node, &items),
            ARGUMENTS | PARAM_LIST | RECORD_HEADER | ANNOTATION_ARGS | LAMBDA_PARAMS
            | RESOURCE_LIST | RECORD_PATTERN => self.list(node, &items),
            BINARY_EXPR | CONDITIONAL_EXPR => self.chain(node, &items),
            SWITCH_GROUP => self.switch_group(node, &items),
            VARIABLE_DECLARATOR | ASSIGN_EXPR => self.assignment(node, &items),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL | ANNOTATION_TYPE_DECL
            | METHOD_DECL | CONSTRUCTOR_DECL => self.declaration(node, &items),
            _ => self.seq(&items, |pair| self.default_sep(node, pair)),
        }
    }

    fn element(&self, element: &SyntaxElement) -> Doc {
        match element {
            NodeOrToken::Node(node) => self.node(node),
            NodeOrToken::Token(token) => token_doc(token),
        }
    }

    /// The parts one after another, `choose` saying what goes between two.
    fn seq(&self, items: &[SyntaxElement], choose: impl Fn(&Pair<'_>) -> Sep) -> Doc {
        let mut parts = Vec::with_capacity(items.len() * 2);
        for (i, item) in items.iter().enumerate() {
            let doc = self.element(item);
            let pair = i.checked_sub(1).and_then(|p| pair(&items[p], item));
            let Some(pair) = pair else {
                parts.push(doc);
                continue;
            };
            match self.with_comments(&pair, choose(&pair)) {
                Sep::Body => parts.push(indent(concat([hard_line(), doc]))),
                sep => {
                    parts.push(self.sep_doc(sep, &pair));
                    parts.push(doc);
                }
            }
        }
        concat(parts)
    }

    /// What goes between `prev` and `next`, chosen `sep` where no comment decides otherwise.
    fn join(&self, prev: &SyntaxElement, next: &SyntaxElement, sep: Sep) -> Doc {
        match pair(prev, next) {
            Some(pair) => match self.with_comments(&pair, sep) {
                Sep::Body => hard_line(),
                sep => self.sep_doc(sep, &pair),
            },
            None => Doc::Nil,
        }
    }

    /// `sep`, unless a comment between the two decides: a line comment ends its line, and a
    /// comment keeps the line break or the space the text had around it.
    fn with_comments(&self, pair: &Pair<'_>, sep: Sep) -> Sep {
        let breaking = matches!(sep, Sep::Hard | Sep::Lines | Sep::Body);
        if pair.last.kind() == LINE_COMMENT {
            return if breaking { sep } else { Sep::Hard };
        }
        if !is_comment(pair.last.kind()) && !is_comment(pair.first.kind()) {
            return sep;
        }
        if newlines(&pair.last, &pair.first) > 0 {
            if breaking { sep } else { Sep::Lines }
        } else if sep == Sep::Body && !is_comment(pair.first.kind()) {
            sep
        } else if pair.last.text_range().end() < pair.first.text_range().start() {
            Sep::Space
        } else {
            Sep::None
        }
    }

    fn sep_doc(&self, sep: Sep, pair: &Pair<'_>) -> Doc {
        match sep {
            Sep::None => Doc::Nil,
            Sep::Space => text(" "),
            Sep::Line => line(),
            Sep::Soft => soft_line(),
            Sep::Hard | Sep::Body => hard_line(),
            Sep::Lines => self.lines(newlines(&pair.last, &pair.first)),
            Sep::Keep => match newlines(&pair.last, &pair.first) {
                0 => text(" "),
                breaks => self.lines(breaks),
            },
        }
    }

    /// A line break, and as many empty lines as the text's `breaks` line breaks made, up to
    /// the style's limit.
    fn lines(&self, breaks: usize) -> Doc {
        let empty = breaks
            .saturating_sub(1)
            .min(usize::from(self.style.keep_blank_lines));
        concat((0..=empty).map(|_| hard_line()))
    }

    /// Indented as a wrapped line is.
    fn cont(&self, doc: Doc) -> Doc {
        if self.style.use_tabs {
            let levels = (self.style.continuation_indent / self.style.indent.max(1)).max(1);
            (0..levels).fold(doc, |doc, _| indent(doc))
        } else {
            align(u16::from(self.style.continuation_indent), doc)
        }
    }

    fn default_sep(&self, node: &SyntaxNode, pair: &Pair<'_>) -> Sep {
        let spaced = spacing::space(&pair.last, &pair.first);
        if ends_with_annotation(pair.prev) && spaced {
            // An annotation stays on the line of what it annotates, or on its own.
            return Sep::Keep;
        }
        if let Some(body) = body(node, &statement_after(pair.next)) {
            if node.kind() == LABELED_STMT {
                return Sep::Keep;
            }
            return match body.kind() {
                BLOCK => Sep::Space,
                EMPTY_STMT => Sep::None,
                IF_STMT if pair.last.kind() == ELSE_KW => Sep::Space,
                _ => Sep::Body,
            };
        }
        let after_body =
            pair.first.kind() == ELSE_KW || pair.first.kind() == WHILE_KW && node.kind() == DO_STMT;
        if after_body && pair.prev.as_token().is_none() {
            // `} else`, but a body on a line of its own ends its line.
            return if pair.prev.kind() == BLOCK {
                Sep::Space
            } else {
                Sep::Hard
            };
        }
        if spaced { Sep::Space } else { Sep::None }
    }

    /// `name = value`: the value goes on the next line when it does not fit on this one, unless
    /// it breaks anyway, as a lambda with a block does, or is a chain of operators.
    fn assignment(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let default = |pair: &Pair<'_>| self.default_sep(node, pair);
        let operator = items
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, e)| {
                e.as_token().is_some_and(|t| !is_comment(t.kind())) && is_assign(e.kind())
            })
            .map(|(i, _)| i);
        let Some(operator) = operator.filter(|&i| i + 1 < items.len()) else {
            return self.seq(items, default);
        };
        let head = self.seq(&items[..=operator], default);
        let value = self.seq(&items[operator + 1..], default);
        let (eq, first) = (&items[operator], &items[operator + 1]);
        // A chain of operators wraps itself, its first operand staying here.
        let chain =
            matches!(first.kind(), BINARY_EXPR | CONDITIONAL_EXPR) && items.len() == operator + 2;
        if value.breaks() || is_comment(first.kind()) || chain {
            concat([head, self.join(eq, first, Sep::Space), value])
        } else {
            concat([
                head,
                group(self.cont(concat([self.join(eq, first, Sep::Line), value]))),
            ])
        }
    }

    /// A declaration: its header wraps before `extends`, `implements`, `permits` and `throws`
    /// when too long; its modifiers and its body stay out of that.
    fn declaration(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let default = |pair: &Pair<'_>| self.default_sep(node, pair);
        let start = items
            .iter()
            .position(|e| !is_comment(e.kind()) && e.kind() != MODIFIERS)
            .unwrap_or(items.len());
        let end = items
            .iter()
            .rposition(|e| {
                e.as_node().is_some() && matches!(e.kind(), CLASS_BODY | ENUM_BODY | BLOCK)
            })
            .unwrap_or(items.len())
            .max(start);
        let mut parts = vec![self.seq(&items[..start], default)];
        if start == end {
            parts.push(self.join_default(node, items, start));
            parts.push(self.seq(&items[start..], default));
            return concat(parts);
        }
        parts.push(self.join_default(node, items, start));
        let header = self.seq(&items[start..end], |pair| {
            let clause = matches!(
                pair.next.kind(),
                EXTENDS_CLAUSE | IMPLEMENTS_CLAUSE | PERMITS_CLAUSE | THROWS_CLAUSE
            );
            if clause && pair.next.as_node().is_some() {
                Sep::Line
            } else {
                default(pair)
            }
        });
        parts.push(group(self.cont(header)));
        if end < items.len() {
            parts.push(self.join_default(node, items, end));
            parts.push(self.seq(&items[end..], default));
        }
        concat(parts)
    }

    /// What goes before `items[at]`, by the node's usual rules.
    fn join_default(&self, node: &SyntaxNode, items: &[SyntaxElement], at: usize) -> Doc {
        let Some(prev) = at.checked_sub(1).and_then(|p| items.get(p)) else {
            return Doc::Nil;
        };
        let Some(next) = items.get(at) else {
            return Doc::Nil;
        };
        match pair(prev, next) {
            Some(pair) => {
                let sep = self.with_comments(&pair, self.default_sep(node, &pair));
                if sep == Sep::Body {
                    hard_line()
                } else {
                    self.sep_doc(sep, &pair)
                }
            }
            None => Doc::Nil,
        }
    }

    /// A node with a body in braces: its members one a line, one level in.
    fn braced(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let open = items
            .iter()
            .position(|e| e.kind() == L_CURLY && e.as_token().is_some());
        let close = items
            .iter()
            .rposition(|e| e.kind() == R_CURLY && e.as_token().is_some());
        let (Some(open), Some(close)) = (open, close) else {
            return self.seq(items, |pair| self.default_sep(node, pair));
        };
        let head = self.seq(&items[..open], |pair| self.default_sep(node, pair));
        let mut parts = vec![head];
        if open > 0 {
            parts.push(self.join(&items[open - 1], &items[open], Sep::Space));
        }
        parts.push(token_doc_of(&items[open]));
        let inner = &items[open + 1..close];
        if let (Some(first), Some(last)) = (inner.first(), inner.last()) {
            let body = if node.kind() == ENUM_BODY {
                self.seq(inner, enum_sep)
            } else {
                self.seq(inner, |_| Sep::Lines)
            };
            parts.push(indent(concat([
                self.join(&items[open], first, Sep::Hard),
                body,
            ])));
            parts.push(self.join(last, &items[close], Sep::Hard));
        }
        parts.push(token_doc_of(&items[close]));
        if let Some(rest) = items.get(close + 1..).filter(|rest| !rest.is_empty()) {
            parts.push(self.join(&items[close], &rest[0], Sep::Space));
            parts.push(self.seq(rest, |pair| self.default_sep(node, pair)));
        }
        concat(parts)
    }

    /// An array initializer: on one line, or one element a line.
    fn array(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let (Some(open), Some(close)) = (items.first(), items.last()) else {
            return Doc::Nil;
        };
        let inner = &items[1..items.len() - 1];
        let (Some(first), Some(last)) = (inner.first(), inner.last()) else {
            return self.seq(items, |pair| self.default_sep(node, pair));
        };
        let body = self.seq(inner, |pair| self.list_sep(node, pair));
        group(concat([
            token_doc_of(open),
            indent(concat([self.join(open, first, Sep::Soft), body])),
            self.join(last, close, Sep::Soft),
            token_doc_of(close),
        ]))
    }

    /// A list in parentheses: on one line, or wrapped after its commas.
    fn list(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let open = items
            .iter()
            .position(|e| e.kind() == L_PAREN && e.as_token().is_some());
        let close = items
            .iter()
            .rposition(|e| e.kind() == R_PAREN && e.as_token().is_some());
        let (Some(open), Some(close)) = (open, close) else {
            return self.seq(items, |pair| self.default_sep(node, pair));
        };
        let mut parts = vec![self.seq(&items[..open], |pair| self.default_sep(node, pair))];
        if open > 0 {
            parts.push(self.join(&items[open - 1], &items[open], Sep::None));
        }
        parts.push(token_doc_of(&items[open]));
        let inner = &items[open + 1..close];
        let (Some(first), Some(last)) = (inner.first(), inner.last()) else {
            parts.push(token_doc_of(&items[close]));
            return concat(parts);
        };
        let lead = self.join(&items[open], first, Sep::None);
        let trail = self.join(last, &items[close], Sep::None);
        let single = !inner
            .iter()
            .any(|e| e.as_token().is_some() && matches!(e.kind(), COMMA | SEMICOLON));
        if single {
            // Nothing to wrap: what is inside breaks if it must, without indenting it again.
            let body = self.seq(inner, |pair| self.list_sep(node, pair));
            parts.extend([lead, body, trail, token_doc_of(&items[close])]);
        } else if hugs(node, inner) {
            // `run(() -> {`: the last argument's body breaks, the list does not.
            let body = self.seq(inner, |pair| match self.list_sep(node, pair) {
                Sep::Line => Sep::Space,
                sep => sep,
            });
            parts.extend([lead, body, trail, token_doc_of(&items[close])]);
        } else {
            let body = self.seq(inner, |pair| self.list_sep(node, pair));
            parts.push(group(concat([
                self.cont(concat([lead, body])),
                trail,
                token_doc_of(&items[close]),
            ])));
        }
        concat(parts)
    }

    fn list_sep(&self, node: &SyntaxNode, pair: &Pair<'_>) -> Sep {
        let separator = |kind: SyntaxKind| kind == COMMA || kind == SEMICOLON;
        if pair.prev.as_token().is_some() && separator(pair.prev.kind()) {
            Sep::Line
        } else if pair.next.as_token().is_some() && separator(pair.next.kind()) {
            Sep::None
        } else {
            self.default_sep(node, pair)
        }
    }

    /// Operators in a row, `a + b - c` or `a ? b : c`: on one line, or broken before each.
    /// An operand of the same kind joins its parent's row.
    fn chain(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let kind = node.kind();
        let operator = |element: &SyntaxElement| {
            element
                .as_token()
                .is_some_and(|token| !is_comment(token.kind()))
                && (kind == BINARY_EXPR || matches!(element.kind(), QUESTION | COLON))
        };
        let doc = self.seq(items, |pair| {
            if operator(pair.next) {
                Sep::Line
            } else if operator(pair.prev) {
                Sep::Space
            } else {
                self.default_sep(node, pair)
            }
        });
        let nested = kind == BINARY_EXPR
            && node.parent().is_some_and(|parent| {
                parent.kind() == BINARY_EXPR && precedence(&parent) == precedence(node)
            });
        if nested { doc } else { group(self.cont(doc)) }
    }

    /// `case A:` and the statements under it, one level in; a block right after the label
    /// stays on its line.
    fn switch_group(&self, node: &SyntaxNode, items: &[SyntaxElement]) -> Doc {
        let split = items
            .iter()
            .rposition(|e| e.kind() == COLON && e.as_token().is_some())
            .map_or(0, |colon| colon + 1);
        let (labels, statements) = items.split_at(split);
        let head = self.seq(labels, |pair| {
            if pair.prev.kind() == COLON {
                Sep::Lines
            } else {
                self.default_sep(node, pair)
            }
        });
        let (Some(label), Some(first)) = (labels.last(), statements.first()) else {
            return concat([head, self.seq(statements, |_| Sep::Lines)]);
        };
        let same_line = pair(label, first)
            .is_some_and(|pair| first.kind() == BLOCK && newlines(&pair.last, &pair.first) == 0);
        if same_line {
            let mut parts = vec![head, text(" "), self.element(first)];
            if let Some(next) = statements.get(1) {
                parts.push(indent(concat([
                    self.join(first, next, Sep::Lines),
                    self.seq(&statements[1..], |_| Sep::Lines),
                ])));
            }
            concat(parts)
        } else {
            concat([
                head,
                indent(concat([
                    self.join(label, first, Sep::Lines),
                    self.seq(statements, |_| Sep::Lines),
                ])),
            ])
        }
    }
}

fn is_assign(kind: SyntaxKind) -> bool {
    devforge_java_syntax::kinds::text(kind)
        .is_some_and(|text| text.ends_with('=') && !matches!(text, "==" | "!=" | "<=" | ">="))
}

/// How tightly the operator of a binary expression binds.
fn precedence(node: &SyntaxNode) -> u8 {
    use devforge_java_syntax::kinds::{
        AMP, AMP2, CARET, EQ2, GT_EQ, L_ANGLE, LT_EQ, MINUS, NEQ, PERCENT, PIPE, PIPE2, PLUS,
        R_ANGLE, SHL, SHR, SLASH, STAR, USHR,
    };
    let operator = node
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() != WHITESPACE && !is_comment(token.kind()));
    match operator.map(|token| token.kind()) {
        Some(PIPE2) => 3,
        Some(AMP2) => 4,
        Some(PIPE) => 5,
        Some(CARET) => 6,
        Some(AMP) => 7,
        Some(EQ2 | NEQ) => 8,
        Some(L_ANGLE | R_ANGLE | LT_EQ | GT_EQ) => 9,
        Some(SHL | SHR | USHR) => 10,
        Some(PLUS | MINUS) => 11,
        Some(STAR | SLASH | PERCENT) => 12,
        _ => 0,
    }
}

/// `element`, or past the comments that follow it the element they come before.
fn statement_after(element: &SyntaxElement) -> SyntaxElement {
    let mut current = element.clone();
    while current
        .as_token()
        .is_some_and(|t| is_comment(t.kind()) || t.kind() == WHITESPACE)
    {
        match current.next_sibling_or_token() {
            Some(next) => current = next,
            None => break,
        }
    }
    current
}

/// Between enum constants: a line break where the text had one; members after the `;` one a
/// line.
fn enum_sep(pair: &Pair<'_>) -> Sep {
    let token =
        |element: &SyntaxElement, kind| element.kind() == kind && element.as_token().is_some();
    if token(pair.prev, COMMA) {
        Sep::Keep
    } else if token(pair.next, COMMA) || token(pair.next, SEMICOLON) {
        Sep::None
    } else {
        Sep::Lines
    }
}

/// The statement of `node` that `element` is, if it is one of its bodies: the body of a loop,
/// a branch of an `if`, the statement of a label.
fn body(node: &SyntaxNode, element: &SyntaxElement) -> Option<SyntaxNode> {
    let child = element.as_node()?;
    let is_body = match node.kind() {
        IF_STMT | WHILE_STMT | DO_STMT | FOR_EACH_STMT | LABELED_STMT => is_statement(child.kind()),
        FOR_STMT => node.last_child().as_ref() == Some(child),
        _ => false,
    };
    is_body.then(|| child.clone())
}

fn is_statement(kind: SyntaxKind) -> bool {
    use devforge_java_syntax::kinds::{
        ASSERT_STMT, BREAK_STMT, CONTINUE_STMT, EXPR_STMT, LOCAL_VAR_DECL, RETURN_STMT,
        SWITCH_STMT, SYNCHRONIZED_STMT, THROW_STMT, TRY_STMT, YIELD_STMT,
    };
    matches!(
        kind,
        BLOCK
            | LOCAL_VAR_DECL
            | CLASS_DECL
            | INTERFACE_DECL
            | ENUM_DECL
            | RECORD_DECL
            | EXPR_STMT
            | IF_STMT
            | WHILE_STMT
            | DO_STMT
            | FOR_STMT
            | FOR_EACH_STMT
            | RETURN_STMT
            | BREAK_STMT
            | CONTINUE_STMT
            | THROW_STMT
            | YIELD_STMT
            | ASSERT_STMT
            | TRY_STMT
            | SWITCH_STMT
            | SYNCHRONIZED_STMT
            | LABELED_STMT
            | EMPTY_STMT
    )
}

/// Whether the arguments end in one whose body breaks, a lambda with a block, an anonymous
/// class or a `switch`, the others not.
fn hugs(node: &SyntaxNode, inner: &[SyntaxElement]) -> bool {
    if node.kind() != ARGUMENTS {
        return false;
    }
    let has_body = |element: &SyntaxElement| {
        element.as_node().is_some_and(|n| match n.kind() {
            LAMBDA_EXPR => n.last_child().is_some_and(|c| c.kind() == BLOCK),
            NEW_EXPR => n.last_child().is_some_and(|c| c.kind() == CLASS_BODY),
            SWITCH_EXPR => true,
            _ => false,
        })
    };
    let mut arguments = inner.iter().filter(|e| e.as_node().is_some());
    let Some(last) = arguments.next_back() else {
        return false;
    };
    has_body(last) && !arguments.any(has_body) && !inner.iter().any(|e| e.kind() == LINE_COMMENT)
}

/// Whether `element` ends with an annotation: an annotation, or modifiers that end with one.
fn ends_with_annotation(element: &SyntaxElement) -> bool {
    match element {
        NodeOrToken::Node(node) if node.kind() == ANNOTATION => true,
        NodeOrToken::Node(node) if node.kind() == MODIFIERS => elements(node)
            .last()
            .is_some_and(|last| last.kind() == ANNOTATION),
        _ => false,
    }
}

/// The children of `node` but whitespace, and nodes of nothing but whitespace.
fn elements(node: &SyntaxNode) -> Vec<SyntaxElement> {
    node.children_with_tokens()
        .filter(|element| match element {
            NodeOrToken::Token(token) => token.kind() != WHITESPACE,
            NodeOrToken::Node(node) => first_token(node).is_some(),
        })
        .collect()
}

fn pair<'e>(prev: &'e SyntaxElement, next: &'e SyntaxElement) -> Option<Pair<'e>> {
    Some(Pair {
        prev,
        next,
        last: last_of(prev)?,
        first: first_of(next)?,
    })
}

fn first_of(element: &SyntaxElement) -> Option<SyntaxToken> {
    match element {
        NodeOrToken::Node(node) => first_token(node),
        NodeOrToken::Token(token) => Some(token.clone()),
    }
}

fn last_of(element: &SyntaxElement) -> Option<SyntaxToken> {
    match element {
        NodeOrToken::Node(node) => last_token(node),
        NodeOrToken::Token(token) => Some(token.clone()),
    }
}

/// The first token of `node` that is not whitespace.
fn first_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    let end = node.text_range().end();
    let mut token = node.first_token()?;
    while token.kind() == WHITESPACE {
        token = token.next_token()?;
        if token.text_range().start() >= end {
            return None;
        }
    }
    Some(token)
}

/// The last token of `node` that is not whitespace.
fn last_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    let start = node.text_range().start();
    let mut token = node.last_token()?;
    while token.kind() == WHITESPACE {
        token = token.prev_token()?;
        if token.text_range().end() <= start {
            return None;
        }
    }
    Some(token)
}

/// The line breaks in the text between two tokens next to each other.
fn newlines(last: &SyntaxToken, first: &SyntaxToken) -> usize {
    let mut breaks = 0;
    let mut token = last.next_token();
    while let Some(current) = token {
        if current == *first {
            break;
        }
        breaks += current.text().matches('\n').count();
        token = current.next_token();
    }
    breaks
}

fn is_comment(kind: SyntaxKind) -> bool {
    matches!(kind, LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT)
}

fn token_doc_of(element: &SyntaxElement) -> Doc {
    element.as_token().map_or(Doc::Nil, token_doc)
}

fn token_doc(token: &SyntaxToken) -> Doc {
    let source = token.text();
    match token.kind() {
        LINE_COMMENT => text(source.trim_end()),
        BLOCK_COMMENT | DOC_COMMENT => comment_doc(source),
        TEXT_BLOCK => literal(source),
        _ => text(source),
    }
}

/// A block comment. One whose lines start with `*` is indented again, its stars lined up
/// under the first line's; another is kept as it is.
fn comment_doc(source: &str) -> Doc {
    let lines: Vec<&str> = source.lines().collect();
    let starred = lines.len() > 1 && lines[1..].iter().all(|l| l.trim_start().starts_with('*'));
    if lines.len() <= 1 {
        return text(source.trim_end());
    }
    if !starred {
        return literal(source);
    }
    let mut parts = vec![text(lines[0].trim_end())];
    for line in &lines[1..] {
        parts.push(hard_line());
        parts.push(text(format!(" {}", line.trim())));
    }
    concat(parts)
}
