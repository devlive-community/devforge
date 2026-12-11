//! The parser a grammar drives: lookahead over the significant tokens, markers for nodes, and
//! the events they leave.

use devforge_syntax::SyntaxKind;

use crate::lexed::Lexed;
use crate::token_set::TokenSet;

/// What the grammar did, in order; [`crate::sink`] turns them into a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// A node starts. `kind` is `None` for an abandoned marker. `forward_parent` is how many
    /// events later the start of a node wrapping this one is, when one was put in front of it.
    Start {
        kind: Option<SyntaxKind>,
        forward_parent: Option<usize>,
    },
    Finish,
    /// One token of `kind`, made of `raw` lexed tokens in a row.
    Token {
        kind: SyntaxKind,
        raw: usize,
    },
    Error {
        code: &'static str,
        expected: Option<SyntaxKind>,
    },
}

/// How many lookups without consuming a token mean the grammar is stuck in a loop.
const STUCK: u32 = 100_000;

/// The grammar's view of the input: the significant tokens (no trivia), one at a time.
#[derive(Debug)]
pub struct Parser<'l> {
    lexed: &'l Lexed<'l>,
    /// Indices of the significant tokens in `lexed`.
    tokens: Vec<usize>,
    pos: usize,
    events: Vec<Event>,
    steps: std::cell::Cell<u32>,
}

impl<'l> Parser<'l> {
    pub(crate) fn new(lexed: &'l Lexed<'l>, is_trivia: impl Fn(SyntaxKind) -> bool) -> Self {
        let tokens = (0..lexed.len())
            .filter(|&index| !is_trivia(lexed.kind(index)))
            .collect();
        Self {
            lexed,
            tokens,
            pos: 0,
            events: Vec::new(),
            steps: std::cell::Cell::new(0),
        }
    }

    pub(crate) fn into_events(self) -> Vec<Event> {
        self.events
    }

    /// The kind of the token `n` places ahead; [`SyntaxKind::EOF`] past the last.
    ///
    /// # Panics
    /// When the grammar looks ahead a very long time without consuming anything, which means
    /// it is stuck.
    pub fn nth(&self, n: usize) -> SyntaxKind {
        let steps = self.steps.get() + 1;
        assert!(steps < STUCK, "the parser is stuck at token {}", self.pos);
        self.steps.set(steps);
        self.tokens
            .get(self.pos + n)
            .map_or(SyntaxKind::EOF, |&index| self.lexed.kind(index))
    }

    /// The kind of the current token.
    pub fn current(&self) -> SyntaxKind {
        self.nth(0)
    }

    pub fn at(&self, kind: SyntaxKind) -> bool {
        self.nth(0) == kind
    }

    pub fn nth_at(&self, n: usize, kind: SyntaxKind) -> bool {
        self.nth(n) == kind
    }

    pub fn at_set(&self, set: TokenSet) -> bool {
        set.contains(self.current())
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    /// The text of the token `n` places ahead, empty past the last: for words that are
    /// keywords only in some places, like `record`.
    pub fn nth_text(&self, n: usize) -> &'l str {
        self.tokens
            .get(self.pos + n)
            .map_or("", |&index| self.lexed.token_text(index))
    }

    /// True when the token `n` places ahead is followed by the next with nothing between, as
    /// the two `>` of a shift are.
    pub fn nth_joined(&self, n: usize) -> bool {
        match (
            self.tokens.get(self.pos + n),
            self.tokens.get(self.pos + n + 1),
        ) {
            (Some(&this), Some(&next)) => next == this + 1,
            _ => false,
        }
    }

    /// True when the next `kinds.len()` tokens are `kinds`, with nothing between them.
    pub fn at_joined(&self, kinds: &[SyntaxKind]) -> bool {
        kinds
            .iter()
            .enumerate()
            .all(|(n, &kind)| self.nth_at(n, kind) && (n + 1 == kinds.len() || self.nth_joined(n)))
    }

    /// Consumes the current token, which the grammar knows is `kind`.
    ///
    /// # Panics
    /// When it is not (in debug builds).
    pub fn bump(&mut self, kind: SyntaxKind) {
        debug_assert_eq!(self.current(), kind, "bump of the wrong token");
        self.bump_any();
    }

    /// Consumes the current token, whatever it is. Does nothing at the end.
    pub fn bump_any(&mut self) {
        let kind = self.current();
        if kind != SyntaxKind::EOF {
            self.push_token(kind, 1);
        }
    }

    /// Consumes the current token as one of `kind`: a word that is a keyword here.
    pub fn bump_as(&mut self, kind: SyntaxKind) {
        if !self.at_end() {
            self.push_token(kind, 1);
        }
    }

    /// Consumes the next `n` tokens as one token of `kind`, such as two `>` as a shift. The
    /// grammar checks first that they are joined.
    pub fn bump_joined(&mut self, kind: SyntaxKind, n: usize) {
        let n = n.min(self.tokens.len().saturating_sub(self.pos));
        if n > 0 {
            self.push_token(kind, n);
        }
    }

    fn push_token(&mut self, kind: SyntaxKind, n: usize) {
        let first = self.tokens[self.pos];
        let last = self.tokens[self.pos + n - 1];
        self.pos += n;
        self.steps.set(0);
        self.events.push(Event::Token {
            kind,
            raw: last - first + 1,
        });
    }

    /// Consumes the current token when it is `kind`.
    pub fn eat(&mut self, kind: SyntaxKind) -> bool {
        if self.at(kind) {
            self.bump_any();
            true
        } else {
            false
        }
    }

    /// Consumes `kind`, or reports it missing (`syntax.expected`) and consumes nothing.
    pub fn expect(&mut self, kind: SyntaxKind) -> bool {
        if self.eat(kind) {
            return true;
        }
        self.events.push(Event::Error {
            code: "syntax.expected",
            expected: Some(kind),
        });
        false
    }

    /// Reports a problem where the parser stands.
    pub fn error(&mut self, code: &'static str) {
        self.events.push(Event::Error {
            code,
            expected: None,
        });
    }

    /// Reports `code` and wraps the current token in an error node, unless it is in
    /// `recovery` (or the end), where the caller's caller can go on.
    pub fn err_recover(&mut self, code: &'static str, recovery: TokenSet) {
        if self.at_set(recovery) || self.at_end() {
            self.error(code);
            return;
        }
        let m = self.start();
        self.error(code);
        self.bump_any();
        m.complete(self, SyntaxKind::ERROR);
    }

    /// Starts a node here.
    pub fn start(&mut self) -> Marker {
        let pos = self.events.len();
        self.events.push(Event::Start {
            kind: None,
            forward_parent: None,
        });
        Marker { pos }
    }

    /// Runs `attempt`; when it gives `None`, forgets everything it did and goes back to where
    /// it started. `attempt` must only complete markers it started itself.
    pub fn speculate<T>(&mut self, attempt: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let (pos, events) = (self.pos, self.events.len());
        let result = attempt(self);
        if result.is_none() {
            self.pos = pos;
            self.events.truncate(events);
        }
        result
    }
}

/// A node started and not yet finished. Complete it with its kind, or abandon it.
#[derive(Debug)]
#[must_use = "a marker must be completed or abandoned"]
pub struct Marker {
    pos: usize,
}

impl Marker {
    /// Finishes the node: everything consumed since it started becomes its children.
    pub fn complete(self, p: &mut Parser<'_>, kind: SyntaxKind) -> CompletedMarker {
        match &mut p.events[self.pos] {
            Event::Start { kind: slot, .. } => *slot = Some(kind),
            _ => unreachable!("a marker points at its start"),
        }
        p.events.push(Event::Finish);
        CompletedMarker {
            pos: self.pos,
            kind,
        }
    }

    /// Gives the node up: its children go to its parent.
    pub fn abandon(self, p: &mut Parser<'_>) {
        if self.pos + 1 == p.events.len() {
            p.events.pop();
        }
    }
}

/// A finished node, which can still be wrapped in a new one.
#[derive(Debug, Clone, Copy)]
pub struct CompletedMarker {
    pos: usize,
    kind: SyntaxKind,
}

impl CompletedMarker {
    pub fn kind(&self) -> SyntaxKind {
        self.kind
    }

    /// Starts a node in front of this one, which will become its first child: how `a` becomes
    /// the left side of `a + b` once the `+` is seen.
    pub fn precede(self, p: &mut Parser<'_>) -> Marker {
        let wrapper = p.start();
        match &mut p.events[self.pos] {
            Event::Start { forward_parent, .. } => *forward_parent = Some(wrapper.pos - self.pos),
            _ => unreachable!("a marker points at its start"),
        }
        wrapper
    }
}

#[cfg(test)]
#[path = "parser_test.rs"]
mod tests;
