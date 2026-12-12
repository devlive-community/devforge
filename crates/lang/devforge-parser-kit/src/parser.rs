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

/// How deep a grammar may go into itself (see [`Parser::nested`]): deep enough for any code a
/// person writes, shallow enough that a recursive grammar fits a thread's stack.
pub const MAX_DEPTH: usize = 512;

/// The grammar's view of the input: the significant tokens (no trivia), one at a time.
#[derive(Debug)]
pub struct Parser<'l> {
    lexed: &'l Lexed<'l>,
    /// Indices of the significant tokens in `lexed`.
    tokens: Vec<usize>,
    /// For each significant token that is a paired bracket, where its partner is.
    partners: Vec<Option<usize>>,
    /// The partners of the brackets opened with [`Parser::open`] and not yet closed, innermost
    /// last; `None` for an opening bracket nothing closes.
    open: Vec<Option<usize>>,
    pos: usize,
    events: Vec<Event>,
    steps: std::cell::Cell<u32>,
    depth: usize,
    /// For each significant token, its column and whether it is first on its line.
    columns: std::cell::OnceCell<Vec<(usize, bool)>>,
}

impl<'l> Parser<'l> {
    pub(crate) fn new(
        lexed: &'l Lexed<'l>,
        is_trivia: impl Fn(SyntaxKind) -> bool,
        brackets: &[(SyntaxKind, SyntaxKind)],
    ) -> Self {
        let tokens: Vec<usize> = (0..lexed.len())
            .filter(|&index| !is_trivia(lexed.kind(index)))
            .collect();
        let kinds: Vec<SyntaxKind> = tokens.iter().map(|&index| lexed.kind(index)).collect();
        Self {
            lexed,
            partners: pair(&kinds, brackets),
            tokens,
            open: Vec::new(),
            pos: 0,
            events: Vec::new(),
            steps: std::cell::Cell::new(0),
            depth: 0,
            columns: std::cell::OnceCell::new(),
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

    /// Where the token `n` places ahead stands on its line, for languages laid out by
    /// indentation: its column (characters from the start of the line) and whether only
    /// spaces and tabs come before it there. Past the last token: column 0, first on a line.
    /// The columns of all tokens are found together, the first time one is asked.
    pub fn nth_column(&self, n: usize) -> (usize, bool) {
        let columns = self
            .columns
            .get_or_init(|| columns(self.lexed, &self.tokens));
        columns.get(self.pos + n).copied().unwrap_or((0, true))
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

    /// Reports `code` and wraps the current token in an error node, a bracketed group whole.
    /// Consumes nothing when the token is in `recovery`, closes a bracket opened with
    /// [`Self::open`], or is the end: the caller's callers can go on from there.
    pub fn err_recover(&mut self, code: &'static str, recovery: TokenSet) {
        if self.at_set(recovery) || self.at_stop() {
            self.error(code);
            return;
        }
        let m = self.start();
        self.error(code);
        self.bump_group();
        m.complete(self, SyntaxKind::ERROR);
    }

    /// Reports `code` and wraps everything up to the next token in `anchors` in one error node,
    /// bracketed groups whole. Stops as [`Self::err_recover`] does.
    pub fn err_skip_to(&mut self, code: &'static str, anchors: TokenSet) {
        if self.at_set(anchors) || self.at_stop() {
            self.error(code);
            return;
        }
        let m = self.start();
        self.error(code);
        while !self.at_set(anchors) && !self.at_stop() {
            self.bump_group();
        }
        m.complete(self, SyntaxKind::ERROR);
    }

    /// Consumes the current token and, when it opens a bracket closed later, everything up to
    /// and with the closing one.
    fn bump_group(&mut self) {
        let end = match self.partners.get(self.pos) {
            Some(&Some(partner)) if partner > self.pos => partner,
            _ => self.pos,
        };
        while self.pos <= end && !self.at_end() {
            self.bump_any();
        }
    }

    /// True at the end, and at the closing bracket of a bracket opened with [`Self::open`].
    fn at_stop(&self) -> bool {
        self.at_end() || self.open.contains(&Some(self.pos))
    }

    /// How many tokens after the token `n` places ahead its paired bracket is, when it is an
    /// opening bracket something closes: how a grammar looks past `( .. )` to what follows.
    pub fn partner(&self, n: usize) -> Option<usize> {
        let at = self.pos + n;
        let partner = (*self.partners.get(at)?)?;
        partner.checked_sub(at)
    }

    /// True when the token `n` places ahead is a bracket with a partner: a closing bracket
    /// that ends some group, or an opening bracket something closes.
    pub fn nth_paired(&self, n: usize) -> bool {
        matches!(self.partners.get(self.pos + n), Some(Some(_)))
    }

    /// Consumes the opening bracket `kind`; the group it opens ends at its own closing bracket
    /// (see [`Self::at_close`]), whatever lies between.
    pub fn open(&mut self, kind: SyntaxKind) -> Delimited {
        debug_assert_eq!(self.current(), kind, "open of the wrong token");
        let close = self.partner(0).map(|distance| self.pos + distance);
        self.bump_any();
        self.open.push(close);
        Delimited {
            close,
            depth: self.open.len(),
        }
    }

    /// True where the group `delimited` ends: at its closing bracket, or, when nothing closes
    /// it, at the closing bracket of a group around it or at the end.
    pub fn at_close(&self, delimited: &Delimited) -> bool {
        match delimited.close {
            Some(close) => self.pos >= close || self.at_end(),
            None => self.at_stop(),
        }
    }

    /// Ends the group: consumes its closing bracket `kind`, or reports it missing.
    pub fn close(&mut self, delimited: Delimited, kind: SyntaxKind) {
        self.open.truncate(delimited.depth - 1);
        if delimited.close == Some(self.pos) {
            self.bump_any();
        } else {
            self.expect(kind);
        }
    }

    /// Runs `grammar` one level deeper, or gives `None` without running it when the grammar is
    /// already [`MAX_DEPTH`] levels deep. A recursive grammar enters each level through here,
    /// so that no input, however deeply nested, overflows the stack; past the limit it should
    /// report the input too deep and consume a token, so that it still moves on.
    pub fn nested<T>(&mut self, grammar: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let result = grammar(self);
        self.depth -= 1;
        Some(result)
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
        let (pos, events, open) = (self.pos, self.events.len(), self.open.clone());
        let steps = self.steps.get();
        let result = attempt(self);
        if result.is_none() {
            self.pos = pos;
            self.events.truncate(events);
            self.open = open;
            // What was consumed and forgotten is no progress: a loop that only speculates is
            // still stuck.
            let steps = steps + 1;
            assert!(steps < STUCK, "the parser is stuck at token {}", self.pos);
            self.steps.set(steps);
        }
        result
    }
}

/// A bracketed group opened with [`Parser::open`], to be ended with [`Parser::close`].
#[derive(Debug)]
#[must_use = "a group must be closed"]
pub struct Delimited {
    /// Where its closing bracket is, among the significant tokens.
    close: Option<usize>,
    /// How many groups are open with this one.
    depth: usize,
}

impl Delimited {
    /// True when a closing bracket ends the group; otherwise it runs to the end of the
    /// group around it.
    pub fn is_paired(&self) -> bool {
        self.close.is_some()
    }
}

/// For each token, where its paired bracket is. A closing bracket pairs with the nearest open
/// bracket of its kind; brackets opened inside that one and never closed stay unpaired, and a
/// closing bracket nothing opened is unpaired too.
fn pair(kinds: &[SyntaxKind], brackets: &[(SyntaxKind, SyntaxKind)]) -> Vec<Option<usize>> {
    let mut partners = vec![None; kinds.len()];
    let mut stack: Vec<(usize, SyntaxKind)> = Vec::new();
    for (index, &kind) in kinds.iter().enumerate() {
        if brackets.iter().any(|&(open, _)| open == kind) {
            stack.push((index, kind));
        } else if let Some(&(open, _)) = brackets.iter().find(|&&(_, close)| close == kind)
            && let Some(depth) = stack.iter().rposition(|&(_, kind)| kind == open)
        {
            let (opener, _) = stack[depth];
            stack.truncate(depth);
            partners[opener] = Some(index);
            partners[index] = Some(opener);
        }
    }
    partners
}

/// True when every bracket among the significant tokens of `lexed` has its partner.
pub(crate) fn all_paired(lexed: &Lexed<'_>, rules: &impl crate::parse::SyntaxRules) -> bool {
    let brackets = rules.brackets();
    let kinds: Vec<SyntaxKind> = (0..lexed.len())
        .map(|index| lexed.kind(index))
        .filter(|&kind| !rules.is_trivia(kind))
        .collect();
    let is_bracket = |kind: SyntaxKind| {
        brackets
            .iter()
            .any(|&(open, close)| kind == open || kind == close)
    };
    pair(&kinds, brackets)
        .iter()
        .zip(&kinds)
        .all(|(partner, &kind)| partner.is_some() || !is_bracket(kind))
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

/// The column of each of `tokens` and whether it is first on its line, in one pass.
fn columns(lexed: &Lexed<'_>, tokens: &[usize]) -> Vec<(usize, bool)> {
    let text = lexed.text();
    let (mut at, mut column, mut first) = (0, 0, true);
    tokens
        .iter()
        .map(|&index| {
            let start = usize::from(lexed.range(index).start());
            for c in text[at..start].chars() {
                if c == '\n' || c == '\r' {
                    column = 0;
                    first = true;
                } else {
                    column += 1;
                    first &= c == ' ' || c == '\t';
                }
            }
            let end = usize::from(lexed.range(index).end());
            let found = (column, first);
            // The token itself, which may hold line breaks (a block scalar).
            for c in text[start..end].chars() {
                if c == '\n' || c == '\r' {
                    column = 0;
                    first = true;
                } else {
                    column += 1;
                    first = false;
                }
            }
            at = end;
            found
        })
        .collect()
}

#[cfg(test)]
#[path = "parser_test.rs"]
mod tests;
