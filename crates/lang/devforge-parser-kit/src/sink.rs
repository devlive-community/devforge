//! Turning the parser's events into a green tree, with the trivia put back.

use devforge_syntax::{GreenNode, GreenNodeBuilder, SyntaxKind, TextSize};

use crate::lexed::Lexed;
use crate::parse::{SyntaxError, Trivia, TriviaRules};
use crate::parser::Event;

struct Sink<'a, 'l, R> {
    lexed: &'a Lexed<'l>,
    rules: &'a R,
    builder: GreenNodeBuilder<'a>,
    /// The next lexed token to put in the tree.
    next: usize,
    /// Where the tokens put in so far end.
    offset: TextSize,
    depth: usize,
    errors: Vec<SyntaxError>,
}

impl<R: TriviaRules> Sink<'_, '_, R> {
    /// The trivia tokens from `next` on.
    fn waiting_trivia(&self) -> Vec<Trivia<'_>> {
        (self.next..self.lexed.len())
            .map(|index| (self.lexed.kind(index), index))
            .take_while(|&(kind, _)| self.rules.is_trivia(kind))
            .map(|(kind, index)| Trivia {
                kind,
                text: self.lexed.token_text(index),
            })
            .collect()
    }

    /// Puts the next `n` lexed tokens in the tree as one token of `kind`.
    fn put(&mut self, kind: SyntaxKind, n: usize) {
        let n = n.min(self.lexed.len() - self.next);
        if n == 0 {
            return;
        }
        let first = self.lexed.range(self.next);
        let last = self.lexed.range(self.next + n - 1);
        let text = &self.lexed.text()[first.cover(last)];
        self.builder.token(kind, text);
        self.next += n;
        self.offset = last.end();
    }

    /// Puts the waiting trivia in the current node, all but the last `keep`.
    fn put_trivia(&mut self, keep: usize) {
        let waiting = self.waiting_trivia().len();
        for _ in 0..waiting.saturating_sub(keep) {
            let kind = self.lexed.kind(self.next);
            self.put(kind, 1);
        }
    }

    fn start(&mut self, kind: SyntaxKind) {
        if self.depth > 0 {
            let waiting = self.waiting_trivia();
            let attached = self
                .rules
                .attached_trivia(kind, &waiting)
                .min(waiting.len());
            self.put_trivia(attached);
        }
        self.builder.start_node(kind);
        self.depth += 1;
    }

    fn finish(&mut self) {
        self.depth -= 1;
        if self.depth == 0 {
            // The root takes whatever trivia ends the text.
            self.put_trivia(0);
        }
        self.builder.finish_node();
    }

    fn token(&mut self, kind: SyntaxKind, raw: usize) {
        self.put_trivia(0);
        self.put(kind, raw);
    }
}

/// The tree the events describe, and the errors they report.
pub(crate) fn build<'a>(
    lexed: &'a Lexed<'_>,
    rules: &'a impl TriviaRules,
    mut events: Vec<Event>,
    builder: GreenNodeBuilder<'a>,
) -> (GreenNode, Vec<SyntaxError>) {
    let mut sink = Sink {
        lexed,
        rules,
        builder,
        next: 0,
        offset: TextSize::ZERO,
        depth: 0,
        errors: Vec::new(),
    };
    let mut kinds = Vec::new();
    for index in 0..events.len() {
        let event = std::mem::replace(
            &mut events[index],
            Event::Start {
                kind: None,
                forward_parent: None,
            },
        );
        match event {
            Event::Start {
                kind,
                forward_parent,
            } => {
                // A node wrapped later by `precede`: start the wrappers first, outermost first.
                kinds.clear();
                kinds.extend(kind);
                let mut at = index;
                let mut next = forward_parent;
                while let Some(distance) = next {
                    at += distance;
                    next = match std::mem::replace(
                        &mut events[at],
                        Event::Start {
                            kind: None,
                            forward_parent: None,
                        },
                    ) {
                        Event::Start {
                            kind,
                            forward_parent,
                        } => {
                            kinds.extend(kind);
                            forward_parent
                        }
                        _ => unreachable!("a forward parent is a start"),
                    };
                }
                for &kind in kinds.iter().rev() {
                    sink.start(kind);
                }
            }
            Event::Finish => sink.finish(),
            Event::Token { kind, raw } => sink.token(kind, raw),
            Event::Error { code, expected } => sink.errors.push(SyntaxError {
                code,
                offset: sink.offset,
                expected,
            }),
        }
    }
    (sink.builder.finish(), sink.errors)
}
