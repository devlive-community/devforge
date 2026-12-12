use devforge_syntax::{LanguageId, SyntaxKind};

use super::{Event, Parser, pair};
use crate::lexed::Lexed;
use crate::token_set::TokenSet;

const fn kind(local: u16) -> SyntaxKind {
    SyntaxKind::new(LanguageId::new(1), local)
}
const NAME: SyntaxKind = kind(1);
const GT: SyntaxKind = kind(2);
const SPACE: SyntaxKind = kind(3);
const SHR: SyntaxKind = kind(4);
const NODE: SyntaxKind = kind(100);
const OUTER: SyntaxKind = kind(101);

/// `a >> b > c`, cut into single characters and spaces.
fn lexed() -> Lexed<'static> {
    let text = "a >> b > c";
    let mut lexed = Lexed::new(text);
    for c in text.chars() {
        lexed.push(
            match c {
                ' ' => SPACE,
                '>' => GT,
                _ => NAME,
            },
            1,
        );
    }
    lexed
}

fn parser<'a>(lexed: &'a Lexed<'static>) -> Parser<'a> {
    Parser::new(lexed, |kind| kind == SPACE, &[])
}

#[test]
fn tells_where_a_token_stands_on_its_line() {
    let text = "a\n  b c";
    let mut lexed = Lexed::new(text);
    for c in text.chars() {
        lexed.push(if c.is_whitespace() { SPACE } else { NAME }, 1);
    }
    let p = parser(&lexed);
    assert_eq!(p.nth_column(0), (0, true));
    assert_eq!(p.nth_column(1), (2, true));
    assert_eq!(p.nth_column(2), (4, false));
    assert_eq!(p.nth_column(3), (0, true));
}

#[test]
fn looks_ahead_over_significant_tokens() {
    let lexed = lexed();
    let p = parser(&lexed);
    assert_eq!(p.current(), NAME);
    assert_eq!(p.nth(1), GT);
    assert_eq!(p.nth(4), GT);
    assert_eq!(p.nth(5), NAME);
    assert_eq!(p.nth(6), SyntaxKind::EOF);
    assert_eq!(p.nth_text(5), "c");
    assert_eq!(p.nth_text(9), "");
    assert!(p.nth_joined(1), "the two > of the shift touch");
    assert!(!p.nth_joined(0), "a space follows a");
    assert!(!p.at_joined(&[NAME, GT]));
    assert!(p.at_set(TokenSet::new(&[NAME])));
}

#[test]
fn joins_tokens_and_records_markers() {
    let lexed = lexed();
    let mut p = parser(&lexed);
    let m = p.start();
    p.bump(NAME);
    let name = m.complete(&mut p, NODE);
    assert!(p.at_joined(&[GT, GT]));
    p.bump_joined(SHR, 2);
    let outer = name.precede(&mut p);
    p.bump(NAME);
    outer.complete(&mut p, OUTER);
    let dropped = p.start();
    dropped.abandon(&mut p);
    assert!(!p.eat(NAME));
    assert!(!p.expect(NAME));
    assert_eq!(
        p.into_events(),
        [
            Event::Start {
                kind: Some(NODE),
                forward_parent: Some(4)
            },
            Event::Token { kind: NAME, raw: 1 },
            Event::Finish,
            Event::Token { kind: SHR, raw: 2 },
            Event::Start {
                kind: Some(OUTER),
                forward_parent: None
            },
            Event::Token { kind: NAME, raw: 1 },
            Event::Finish,
            Event::Error {
                code: "syntax.expected",
                expected: Some(NAME)
            },
        ]
    );
}

#[test]
fn a_failed_attempt_leaves_no_trace() {
    let lexed = lexed();
    let mut p = parser(&lexed);
    let failed: Option<()> = p.speculate(|p| {
        let m = p.start();
        p.bump(NAME);
        p.bump(GT);
        m.complete(p, NODE);
        None
    });
    assert_eq!(failed, None);
    assert_eq!(p.current(), NAME);
    let kept = p.speculate(|p| {
        p.bump(NAME);
        Some(1)
    });
    assert_eq!(kept, Some(1));
    assert_eq!(p.current(), GT);
    assert_eq!(p.into_events(), [Event::Token { kind: NAME, raw: 1 }]);
}

#[test]
#[should_panic(expected = "the parser is stuck")]
fn a_grammar_that_never_moves_is_caught() {
    let lexed = lexed();
    let p = parser(&lexed);
    while p.at(NAME) {}
}

#[test]
#[should_panic(expected = "the parser is stuck")]
fn a_grammar_that_only_tries_is_caught() {
    let lexed = lexed();
    let mut p = parser(&lexed);
    loop {
        // Consumes a token, then takes it back.
        p.speculate(|p| {
            p.bump_any();
            None::<()>
        });
    }
}

#[test]
fn pairs_brackets_the_way_a_reader_would() {
    const OPEN: SyntaxKind = kind(10);
    const CLOSE: SyntaxKind = kind(11);
    const LP: SyntaxKind = kind(12);
    const RP: SyntaxKind = kind(13);
    let brackets = [(OPEN, CLOSE), (LP, RP)];
    // { ( } )  :  the brace pair wins, the bracket left open inside it and the stray `)`
    // pair with nothing.
    let kinds = [OPEN, LP, CLOSE, RP];
    assert_eq!(pair(&kinds, &brackets), [Some(2), None, Some(0), None]);
    // { { }  :  the inner brace closes, the outer stays open.
    assert_eq!(
        pair(&[OPEN, OPEN, CLOSE], &brackets),
        [None, Some(2), Some(1)]
    );
    assert_eq!(pair(&[CLOSE, NAME, OPEN], &brackets), [None, None, None]);
}

#[test]
fn a_group_knows_whether_it_is_paired() {
    const LP: SyntaxKind = kind(12);
    const RP: SyntaxKind = kind(13);
    let text = "(a)(";
    let mut lexed = Lexed::new(text);
    for kind in [LP, NAME, RP, LP] {
        lexed.push(kind, 1);
    }
    let mut p = Parser::new(&lexed, |kind| kind == SPACE, &[(LP, RP)]);
    assert!(p.nth_paired(0) && p.nth_paired(2) && !p.nth_paired(1) && !p.nth_paired(3));
    let paired = p.open(LP);
    assert!(paired.is_paired());
    p.bump(NAME);
    p.close(paired, RP);
    let unpaired = p.open(LP);
    assert!(!unpaired.is_paired());
    assert!(p.at_close(&unpaired));
    p.close(unpaired, RP);
}

#[test]
fn nesting_stops_at_the_limit() {
    fn down(p: &mut Parser<'_>, levels: &mut usize) {
        *levels += 1;
        if p.nested(|p| down(p, levels)).is_none() {
            assert_eq!(*levels, crate::MAX_DEPTH + 1);
        }
    }
    let lexed = lexed();
    let mut p = parser(&lexed);
    let mut levels = 0;
    down(&mut p, &mut levels);
    assert_eq!(levels, crate::MAX_DEPTH + 1);
    // Back at the top, every level is open again.
    assert_eq!(p.nested(|_| 1), Some(1));
}
