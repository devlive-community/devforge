//! A file as a language's reader leaves it.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::ser::{SerializeTuple, Serializer};

/// A part of a text, in bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Serialize for Span {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut pair = serializer.serialize_tuple(2)?;
        pair.serialize_element(&self.start)?;
        pair.serialize_element(&self.end)?;
        pair.end()
    }
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn of(self, text: &str) -> &str {
        text.get(self.start..self.end).unwrap_or_default()
    }

    /// Whether `offset` is in it or at one of its ends.
    pub fn touches(self, offset: usize) -> bool {
        self.start <= offset && offset <= self.end
    }

    pub fn holds(self, other: Span) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A name or keyword.
    Word,
    /// A name that can only be a variable: `$name`.
    Variable,
    Number,
    Text,
    Sign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// What a language's reader makes of a text first.
#[derive(Debug, Clone, Default)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub comments: Vec<Span>,
    /// Parts that are no tokens, with their colors.
    pub extra: Vec<(Span, &'static str)>,
    /// Parts in another language: nothing is completed there.
    pub foreign: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Class,
    Struct,
    Interface,
    Trait,
    Enum,
    Function,
    Method,
    Constructor,
    Property,
    Field,
    Constant,
    /// A value of an enum.
    Case,
}

impl Kind {
    pub fn is_type(self) -> bool {
        matches!(
            self,
            Self::Class | Self::Struct | Self::Interface | Self::Trait | Self::Enum
        )
    }

    pub fn is_called(self) -> bool {
        matches!(self, Self::Function | Self::Method | Self::Constructor)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Option<String>,
}

/// Something a file declares.
#[derive(Debug, Clone)]
pub struct Decl {
    pub kind: Kind,
    /// Its name; empty in the text for what has none.
    pub name: Span,
    pub span: Span,
    /// Between and with its braces.
    pub body: Option<Span>,
    /// What it is declared in, by index.
    pub parent: Option<usize>,
    /// The whole name of a type or function; the plain one of a member.
    pub full: String,
    /// The type of a value or of what a call gives, as written.
    pub ty: Option<String>,
    /// What a type extends, implements or uses, as written.
    pub bases: Vec<String>,
    pub params: Vec<Param>,
    /// Belongs to the type rather than to its objects; none where that is not known.
    pub is_static: Option<bool>,
    /// Only its own type sees it.
    pub hidden: bool,
    /// Only its own type and those that extend it see it.
    pub guarded: bool,
    /// The names standing for the types it is used with: `T` of `List<T>`.
    pub generics: Vec<String>,
    /// The type whose objects it is called on as if it were a member of theirs.
    pub extends: Option<String>,
    /// The names of its attributes.
    pub attributes: Vec<String>,
    /// What its comment says, without the comment's signs.
    pub doc: String,
}

impl Decl {
    pub fn new(kind: Kind, name: Span, span: Span) -> Self {
        Self {
            kind,
            name,
            span,
            body: None,
            parent: None,
            full: String::new(),
            ty: None,
            bases: Vec::new(),
            params: Vec::new(),
            is_static: Some(false),
            hidden: false,
            guarded: false,
            generics: Vec::new(),
            extends: None,
            attributes: Vec::new(),
            doc: String::new(),
        }
    }
}

/// A variable or parameter.
#[derive(Debug, Clone)]
pub struct Local {
    pub name: Span,
    /// Where it is known.
    pub scope: Span,
    pub ty: Option<String>,
    /// The last token of the expression that says its type, where nothing is written.
    pub value: Option<usize>,
    /// Whether it is one of what the expression, or the type written, holds.
    pub element: bool,
}

/// A name brought into the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// What it is called here; none when everything in `full` is brought.
    pub alias: Option<String>,
    pub full: String,
    /// The name as written.
    pub name: Span,
    pub statement: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    pub span: Span,
    pub key: &'static str,
    pub name: String,
}

/// How a language writes what is common to those with classes.
#[derive(Debug)]
pub struct Dialect {
    /// What code of it is called in Markdown.
    pub name: &'static str,
    /// Between the parts of a type's whole name.
    pub separator: &'static str,
    pub keywords: &'static [&'static str],
    /// The names of the types that are part of the language.
    pub scalars: &'static [&'static str],
    /// The whole names of types that have a short one in the language, `[]` for arrays.
    pub aliases: &'static [(&'static str, &'static str)],
    /// `null`, `true` and such.
    pub constants: &'static [&'static str],
    /// The object a method belongs to: `$this`.
    pub this: &'static str,
    /// What is before a member of an object.
    pub on_object: &'static [&'static str],
    /// What is before a member of a type.
    pub on_type: &'static [&'static str],
    /// The keywords for the type around: `self`.
    pub own: &'static [&'static str],
    /// The keyword for the type extended.
    pub base: &'static str,
    /// Whether members are named without the object they belong to.
    pub bare_members: bool,
    /// Whether what takes nothing is called without parentheses.
    pub bare_calls: bool,
    /// The statement importing a type by its whole name.
    pub import: fn(&str) -> String,
    /// Where a comment's signs are taken off, what is left.
    pub plain: fn(&str) -> String,
}

#[derive(Debug)]
pub struct File {
    pub path: PathBuf,
    pub text: String,
    pub dialect: &'static Dialect,
    /// Declares what the language brings: there is no file to go to.
    pub builtin: bool,
    pub tokens: Vec<Token>,
    /// For each bracket the token of the other of its pair.
    pub pairs: Vec<Option<usize>>,
    pub comments: Vec<Span>,
    pub extra: Vec<(Span, &'static str)>,
    pub foreign: Vec<Span>,
    pub decls: Vec<Decl>,
    pub locals: Vec<Local>,
    pub imports: Vec<Import>,
    /// The namespaces with where each applies.
    pub namespaces: Vec<(Span, String)>,
    pub mistakes: Vec<Mistake>,
    /// Where the first import goes: after the line this is in.
    pub head: usize,
}

impl File {
    pub fn new(path: &Path, text: &str, lexed: Lexed, dialect: &'static Dialect) -> Self {
        let Lexed {
            tokens,
            comments,
            extra,
            foreign,
        } = lexed;
        let mut pairs = vec![None; tokens.len()];
        let mut open: Vec<usize> = Vec::new();
        let mut mistakes = Vec::new();
        let mut wrong = |token: &Token| {
            let name = token.span.of(text).to_string();
            mistakes.push(Mistake {
                span: token.span,
                key: "bracket.alone",
                name,
            });
        };
        for (index, token) in tokens.iter().enumerate() {
            if token.kind != TokenKind::Sign {
                continue;
            }
            let opening = match token.span.of(text) {
                "(" | "{" | "[" | "#[" => {
                    open.push(index);
                    continue;
                }
                ")" => "(",
                "}" => "{",
                "]" => "[",
                _ => continue,
            };
            let fits = |at: &usize| tokens[*at].span.of(text).ends_with(opening);
            // One that was left open does not take the others with it.
            match open.iter().rposition(fits) {
                Some(at) if opening == "{" || at + 1 == open.len() => {
                    for left in open.drain(at + 1..) {
                        wrong(&tokens[left]);
                    }
                    let start = open.remove(at);
                    pairs[start] = Some(index);
                    pairs[index] = Some(start);
                }
                _ => wrong(token),
            }
        }
        for left in open {
            wrong(&tokens[left]);
        }
        mistakes.sort_by_key(|mistake| mistake.span);
        Self {
            path: path.to_path_buf(),
            text: text.to_string(),
            dialect,
            builtin: false,
            tokens,
            pairs,
            comments,
            extra,
            foreign,
            decls: Vec::new(),
            locals: Vec::new(),
            imports: Vec::new(),
            namespaces: Vec::new(),
            mistakes,
            head: 0,
        }
    }

    /// The text of token `index`; empty past the last.
    pub fn at(&self, index: usize) -> &str {
        self.tokens
            .get(index)
            .map_or("", |token| token.span.of(&self.text))
    }

    pub fn kind(&self, index: usize) -> Option<TokenKind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    pub fn is_word(&self, index: usize) -> bool {
        self.kind(index) == Some(TokenKind::Word)
    }

    pub fn span(&self, index: usize) -> Span {
        self.tokens
            .get(index)
            .map_or(Span::new(self.text.len(), self.text.len()), |token| {
                token.span
            })
    }

    /// The token after the pair of the bracket at `index`; the next one when it has none.
    pub fn after(&self, index: usize) -> usize {
        self.pairs
            .get(index)
            .copied()
            .flatten()
            .filter(|pair| *pair > index)
            .unwrap_or(index)
            + 1
    }

    /// From token `from` to its pair, or to the end of the text without one.
    pub fn block(&self, from: usize) -> Span {
        let end = match self.pairs.get(from).copied().flatten() {
            Some(pair) => self.span(pair).end,
            None => self.text.len(),
        };
        Span::new(self.span(from).start, end)
    }

    /// The last token of the expression that starts at token `from`, when it only names, calls
    /// and makes things, so that its type can be told.
    pub fn expression(&self, from: usize) -> Option<usize> {
        let dialect = self.dialect;
        let mut at = from;
        loop {
            let word = self.at(at);
            if self.kind(at) != Some(TokenKind::Sign) {
                if word.is_empty() {
                    return None;
                }
                at += 1;
                continue;
            }
            let joins = dialect.on_object.contains(&word) || dialect.on_type.contains(&word);
            at = match word {
                "(" | "[" | "{" => self.after(at),
                ";" | "," | ")" | "]" | "}" => return (at > from).then(|| at - 1),
                "<" => self.generic(at)?,
                _ if joins || word == dialect.separator => at + 1,
                _ => return None,
            };
        }
    }

    /// The token after the arguments of a generic type that open at token `from`.
    pub fn generic(&self, from: usize) -> Option<usize> {
        let mut depth = 0;
        for at in from..self.tokens.len() {
            match self.at(at) {
                "<" => depth += 1,
                ">" => depth -= 1,
                "," | "." | "?" | "[" | "]" | "(" | ")" => {}
                _ if self.is_word(at) => {}
                _ => return None,
            }
            if depth == 0 {
                return Some(at + 1);
            }
        }
        None
    }

    /// The namespace at `offset`.
    pub fn namespace(&self, offset: usize) -> &str {
        self.namespaces
            .iter()
            .rfind(|(span, _)| span.touches(offset))
            .map_or("", |(_, name)| name)
    }

    /// `name` in the namespace at `offset`.
    pub fn qualified(&self, offset: usize, name: &str) -> String {
        match self.namespace(offset) {
            "" => name.to_string(),
            namespace => format!("{namespace}{}{name}", self.dialect.separator),
        }
    }

    pub fn name(&self, decl: &Decl) -> &str {
        decl.name.of(&self.text)
    }

    /// What the comment that ends right before `offset` says.
    pub fn doc_before(&self, offset: usize) -> String {
        let mut at = offset;
        let mut said = Vec::new();
        let first = self.comments.partition_point(|c| c.end <= offset);
        for comment in self.comments[..first].iter().rev() {
            let between = &self.text[comment.end..at];
            let line = self.text[..comment.start].rfind('\n').map_or(0, |n| n + 1);
            let alone = self.text[line..comment.start].trim().is_empty();
            if !between.trim().is_empty() || between.matches('\n').count() > 1 || !alone {
                break;
            }
            said.push(comment.of(&self.text));
            at = comment.start;
            if said[said.len() - 1].starts_with("/*") {
                break;
            }
        }
        said.reverse();
        if said.is_empty() {
            return String::new();
        }
        (self.dialect.plain)(&said.join("\n"))
    }

    /// The innermost declaration around `offset` that `fits`.
    pub fn around(&self, offset: usize, fits: impl Fn(&Decl) -> bool) -> Option<usize> {
        self.decls
            .iter()
            .enumerate()
            .filter(|(_, decl)| decl.span.touches(offset) && fits(decl))
            .max_by_key(|(_, decl)| decl.span.start)
            .map(|(index, _)| index)
    }

    /// The last token that ends at or before `offset`.
    pub fn token_before(&self, offset: usize) -> Option<usize> {
        self.tokens
            .partition_point(|token| token.span.end <= offset)
            .checked_sub(1)
    }

    /// The token `offset` is in or at an end of; a name before a sign.
    pub fn token_at(&self, offset: usize) -> Option<usize> {
        let first = self.tokens.partition_point(|t| t.span.end < offset);
        let touching: Vec<usize> = (first..self.tokens.len())
            .take_while(|at| self.tokens[*at].span.start <= offset)
            .collect();
        let named = |at: &&usize| {
            matches!(
                self.tokens[**at].kind,
                TokenKind::Word | TokenKind::Variable
            )
        };
        touching.iter().find(named).or(touching.first()).copied()
    }
}
