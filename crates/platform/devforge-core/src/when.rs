//! `when` expressions: conditions for actions, menus, keybindings and command enablement.
//!
//! ```text
//! expr    := and ("||" and)*
//! and     := unary ("&&" unary)*
//! unary   := "!" unary | compare
//! compare := primary (("==" | "!=" | "<" | "<=" | ">" | ">=" | "in" | "not in") primary)?
//! primary := "(" expr ")" | "true" | "false" | number | 'string' | "string" | key
//! key     := [A-Za-z_][A-Za-z0-9_.:-]*
//! ```
//!
//! Keys resolve against a [`ContextKeys`]; a missing key is `null`. Truthiness: `null`,
//! `false`, `0`, `""` and empty arrays are false. `a in b` tests membership in an array, a key of
//! an object or a substring of a string. Expressions are parsed once and evaluated many times.

use std::collections::HashMap;
use std::fmt;

use devforge_base::{Error, Result};
use serde_json::Value;

/// Source of context key values (focused view, language of the active editor, ...).
pub trait ContextKeys {
    fn get(&self, key: &str) -> Option<Value>;
}

impl ContextKeys for HashMap<String, Value> {
    fn get(&self, key: &str) -> Option<Value> {
        HashMap::get(self, key).cloned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Literal(Value),
    Key(String),
    Not(Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Compare(Op, Box<Node>, Box<Node>),
}

/// A parsed `when` expression.
#[derive(Clone, PartialEq)]
pub struct WhenExpr {
    source: String,
    root: Node,
}

impl fmt::Debug for WhenExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WhenExpr({:?})", self.source)
    }
}

impl WhenExpr {
    pub fn parse(source: &str) -> Result<Self> {
        let tokens = tokenize(source)?;
        let mut parser = Parser {
            tokens: &tokens,
            index: 0,
            source,
        };
        let root = parser.or()?;
        if let Some((token, offset)) = parser.tokens.get(parser.index) {
            return Err(parse_error(source, *offset, "when.parse.unexpected-token")
                .with("token", token.to_string()));
        }
        Ok(Self {
            source: source.to_string(),
            root,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Keys the expression reads, for change tracking.
    pub fn keys(&self) -> Vec<&str> {
        fn walk<'a>(node: &'a Node, out: &mut Vec<&'a str>) {
            match node {
                Node::Key(key) => {
                    if !out.contains(&key.as_str()) {
                        out.push(key);
                    }
                }
                Node::Not(inner) => walk(inner, out),
                Node::And(a, b) | Node::Or(a, b) | Node::Compare(_, a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                Node::Literal(_) => {}
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    pub fn evaluate(&self, context: &dyn ContextKeys) -> bool {
        truthy(&eval(&self.root, context))
    }
}

fn eval(node: &Node, context: &dyn ContextKeys) -> Value {
    match node {
        Node::Literal(value) => value.clone(),
        Node::Key(key) => context.get(key).unwrap_or(Value::Null),
        Node::Not(inner) => Value::Bool(!truthy(&eval(inner, context))),
        Node::And(a, b) => Value::Bool(truthy(&eval(a, context)) && truthy(&eval(b, context))),
        Node::Or(a, b) => Value::Bool(truthy(&eval(a, context)) || truthy(&eval(b, context))),
        Node::Compare(op, a, b) => {
            let (left, right) = (eval(a, context), eval(b, context));
            Value::Bool(compare(*op, &left, &right))
        }
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(_) => true,
    }
}

fn compare(op: Op, left: &Value, right: &Value) -> bool {
    match op {
        Op::Eq => loosely_equal(left, right),
        Op::Ne => !loosely_equal(left, right),
        Op::In => contains(right, left),
        Op::NotIn => !contains(right, left),
        Op::Lt | Op::Le | Op::Gt | Op::Ge => {
            let ordering = match (left.as_f64(), right.as_f64()) {
                (Some(a), Some(b)) => a.partial_cmp(&b),
                _ => match (left.as_str(), right.as_str()) {
                    (Some(a), Some(b)) => Some(a.cmp(b)),
                    _ => None,
                },
            };
            ordering.is_some_and(|ordering| match op {
                Op::Lt => ordering.is_lt(),
                Op::Le => ordering.is_le(),
                Op::Gt => ordering.is_gt(),
                _ => ordering.is_ge(),
            })
        }
    }
}

/// Numbers compare numerically, a string literal compares equal to the text of a scalar value.
fn loosely_equal(left: &Value, right: &Value) -> bool {
    if let (Some(a), Some(b)) = (left.as_f64(), right.as_f64()) {
        return a == b;
    }
    match (left, right) {
        (Value::String(text), other) | (other, Value::String(text))
            if matches!(other, Value::Bool(_) | Value::Number(_)) =>
        {
            text == &other.to_string()
        }
        _ => left == right,
    }
}

fn contains(container: &Value, item: &Value) -> bool {
    match container {
        Value::Array(items) => items.iter().any(|candidate| loosely_equal(candidate, item)),
        Value::Object(map) => item.as_str().is_some_and(|key| map.contains_key(key)),
        Value::String(text) => item.as_str().is_some_and(|needle| text.contains(needle)),
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    LParen,
    RParen,
    Not,
    And,
    Or,
    Op(Op),
    Literal(Value),
    Ident(String),
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LParen => f.write_str("("),
            Self::RParen => f.write_str(")"),
            Self::Not => f.write_str("!"),
            Self::And => f.write_str("&&"),
            Self::Or => f.write_str("||"),
            Self::Op(op) => write!(f, "{op:?}"),
            Self::Literal(value) => write!(f, "{value}"),
            Self::Ident(name) => f.write_str(name),
        }
    }
}

fn parse_error(source: &str, offset: usize, code: &'static str) -> Error {
    Error::new(code)
        .with("expression", source)
        .with("offset", offset as u64)
}

fn tokenize(source: &str) -> Result<Vec<(Token, usize)>> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let start = index;
        let rest = &source[index..];
        let two = rest.get(..2).unwrap_or("");
        let (token, len) = match bytes[index] {
            b' ' | b'\t' | b'\n' | b'\r' => {
                index += 1;
                continue;
            }
            b'(' => (Token::LParen, 1),
            b')' => (Token::RParen, 1),
            _ if two == "&&" => (Token::And, 2),
            _ if two == "||" => (Token::Or, 2),
            _ if two == "==" => (Token::Op(Op::Eq), 2),
            _ if two == "!=" => (Token::Op(Op::Ne), 2),
            _ if two == "<=" => (Token::Op(Op::Le), 2),
            _ if two == ">=" => (Token::Op(Op::Ge), 2),
            b'!' => (Token::Not, 1),
            b'<' => (Token::Op(Op::Lt), 1),
            b'>' => (Token::Op(Op::Gt), 1),
            quote @ (b'\'' | b'"') => {
                let end = rest[1..]
                    .find(char::from(quote))
                    .ok_or_else(|| parse_error(source, start, "when.parse.unterminated-string"))?;
                (
                    Token::Literal(Value::String(rest[1..=end].to_string())),
                    end + 2,
                )
            }
            b'0'..=b'9' | b'-' => {
                let len = rest
                    .char_indices()
                    .skip(1)
                    .find(|(_, c)| !(c.is_ascii_digit() || *c == '.'))
                    .map_or(rest.len(), |(i, _)| i);
                let number: f64 = rest[..len]
                    .parse()
                    .map_err(|_| parse_error(source, start, "when.parse.invalid-number"))?;
                let value = serde_json::Number::from_f64(number)
                    .map(Value::Number)
                    .ok_or_else(|| parse_error(source, start, "when.parse.invalid-number"))?;
                (Token::Literal(value), len)
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let len = rest
                    .char_indices()
                    .find(|(_, c)| {
                        !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-'))
                    })
                    .map_or(rest.len(), |(i, _)| i);
                let word = &rest[..len];
                let token = match word {
                    "true" => Token::Literal(Value::Bool(true)),
                    "false" => Token::Literal(Value::Bool(false)),
                    "in" => Token::Op(Op::In),
                    "not" => {
                        // `not in`
                        let after = rest[len..].trim_start();
                        if after.starts_with("in")
                            && !after[2..].starts_with(|c: char| c.is_ascii_alphanumeric())
                        {
                            let skip = rest.len() - after.len() + 2;
                            tokens.push((Token::Op(Op::NotIn), start));
                            index += skip;
                            continue;
                        }
                        return Err(parse_error(source, start, "when.parse.unexpected-token")
                            .with("token", "not"));
                    }
                    _ => Token::Ident(word.to_string()),
                };
                (token, len)
            }
            _ => {
                return Err(
                    parse_error(source, start, "when.parse.unexpected-character").with(
                        "character",
                        rest.chars().next().map(String::from).unwrap_or_default(),
                    ),
                );
            }
        };
        tokens.push((token, start));
        index += len;
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [(Token, usize)],
    index: usize,
    source: &'a str,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index).map(|(token, _)| token)
    }

    fn offset(&self) -> usize {
        self.tokens
            .get(self.index)
            .map_or(self.source.len(), |(_, offset)| *offset)
    }

    fn or(&mut self) -> Result<Node> {
        let mut node = self.and()?;
        while self.peek() == Some(&Token::Or) {
            self.index += 1;
            node = Node::Or(Box::new(node), Box::new(self.and()?));
        }
        Ok(node)
    }

    fn and(&mut self) -> Result<Node> {
        let mut node = self.unary()?;
        while self.peek() == Some(&Token::And) {
            self.index += 1;
            node = Node::And(Box::new(node), Box::new(self.unary()?));
        }
        Ok(node)
    }

    fn unary(&mut self) -> Result<Node> {
        if self.peek() == Some(&Token::Not) {
            self.index += 1;
            return Ok(Node::Not(Box::new(self.unary()?)));
        }
        let left = self.primary()?;
        if let Some(Token::Op(op)) = self.peek() {
            let op = *op;
            self.index += 1;
            let right = self.primary()?;
            return Ok(Node::Compare(op, Box::new(left), Box::new(right)));
        }
        Ok(left)
    }

    fn primary(&mut self) -> Result<Node> {
        let offset = self.offset();
        let Some(token) = self.peek().cloned() else {
            return Err(parse_error(
                self.source,
                offset,
                "when.parse.unexpected-end",
            ));
        };
        self.index += 1;
        match token {
            Token::LParen => {
                let inner = self.or()?;
                if self.peek() != Some(&Token::RParen) {
                    return Err(parse_error(
                        self.source,
                        self.offset(),
                        "when.parse.missing-paren",
                    ));
                }
                self.index += 1;
                Ok(inner)
            }
            Token::Literal(value) => Ok(Node::Literal(value)),
            Token::Ident(name) => Ok(Node::Key(name)),
            other => Err(
                parse_error(self.source, offset, "when.parse.unexpected-token")
                    .with("token", other.to_string()),
            ),
        }
    }
}

#[cfg(test)]
#[path = "when_test.rs"]
mod tests;
