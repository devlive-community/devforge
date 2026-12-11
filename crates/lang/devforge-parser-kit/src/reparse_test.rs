use devforge_syntax::TextSize;
use devforge_text::{TextEdit, TextRange};

use super::{Reparsed, parse_text, reparse};
use crate::parse::Parse;
use crate::toy::{BLOCK, Rules};

fn edit(text: &str, from: usize, to: usize, insert: &str) -> TextEdit {
    assert!(text.is_char_boundary(from) && text.is_char_boundary(to));
    TextEdit::replace(
        TextRange::new(TextSize::new(from as u32), TextSize::new(to as u32)),
        insert,
    )
}

fn apply(text: &str, edit: &TextEdit) -> String {
    let mut out = text.to_string();
    out.replace_range(
        edit.range.start().to_usize()..edit.range.end().to_usize(),
        &edit.insert,
    );
    out
}

/// Reparses after `edit` and checks the result against a full parse of the new text.
fn check(old: &Parse, text: &str, edit: &TextEdit) -> (Parse, Reparsed) {
    let (new, how) = reparse(&Rules, old, edit);
    let expected = parse_text(&Rules, &apply(text, edit));
    assert_eq!(
        new.green, expected.green,
        "tree after {edit:?} on {text:?} ({how:?})"
    );
    assert_eq!(
        new.errors, expected.errors,
        "errors after {edit:?} on {text:?} ({how:?})"
    );
    (new, how)
}

fn how(text: &str, from: usize, to: usize, insert: &str) -> Reparsed {
    check(
        &parse_text(&Rules, text),
        text,
        &edit(text, from, to, insert),
    )
    .1
}

#[test]
fn takes_the_smallest_way_it_can() {
    let text = "let x = 1;\n{ let y = 22; y; }\nx;";
    // A number grows: only the token is lexed again.
    assert_eq!(how(text, 21, 22, "3"), Reparsed::Token);
    // A name gains a letter at its end.
    assert_eq!(how(text, 5, 5, "y"), Reparsed::Token);
    // A statement inside the block breaks: only the block is parsed again.
    assert_eq!(how(text, 25, 26, "+"), Reparsed::Node(BLOCK));
    assert_eq!(how(text, 26, 26, " 1 +"), Reparsed::Node(BLOCK));
    // A keyword where a name was is another kind of token.
    assert_eq!(how(text, 26, 26, " let"), Reparsed::Node(BLOCK));
    // A brace opened inside the block pairs the block's brace with it: all of it again.
    assert_eq!(how(text, 26, 26, " {"), Reparsed::Full);
    // An edit outside any block.
    assert_eq!(how(text, 9, 10, ""), Reparsed::Full);
    // Two names that would run together.
    assert_eq!(how("a b;", 1, 2, ""), Reparsed::Full);
    // Whitespace gaining a blank line moves a comment out of its `let`.
    let comment = "// c\nlet x = 1;";
    assert_eq!(how(comment, 4, 4, "\n"), Reparsed::Full);
    assert_eq!(how(comment, 8, 9, "  "), Reparsed::Token);
    assert_eq!(how(comment, 3, 4, "see"), Reparsed::Token);
}

#[test]
fn errors_move_with_the_text_after_the_edit() {
    let text = "{ 1 } x y;\n{ 2; }";
    let old = parse_text(&Rules, text);
    assert!(!old.errors.is_empty());
    let (new, how) = check(&old, text, &edit(text, 2, 3, "100"));
    assert_eq!(how, Reparsed::Token);
    assert_eq!(new.errors.len(), old.errors.len());
    let (_, how) = check(&old, text, &edit(text, 13, 15, "3"));
    assert_eq!(how, Reparsed::Node(BLOCK));
}

/// A small, repeatable source of numbers.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const PIECES: [&str; 22] = [
    "let ",
    "x",
    "y1",
    "=",
    " = ",
    "1",
    "23",
    ";",
    " ",
    "\n",
    "\n\n",
    "{",
    "}",
    "{ ",
    " }",
    "(",
    ")",
    "+",
    ">>",
    "// note\n",
    "é",
    "[",
];

#[test]
fn edits_give_what_a_full_parse_gives() {
    let mut rng = Lcg(11);
    let mut ways = [0usize; 3];
    for _ in 0..400 {
        let mut text: String = (0..rng.below(30)).map(|_| rng.pick(&PIECES)).collect();
        let mut parse = parse_text(&Rules, &text);
        for _ in 0..25 {
            let boundaries: Vec<usize> = (0..=text.len())
                .filter(|&at| text.is_char_boundary(at))
                .collect();
            let from = boundaries[rng.below(boundaries.len())];
            let later: Vec<usize> = boundaries
                .iter()
                .copied()
                .filter(|&at| at >= from)
                .collect();
            let to = if rng.below(2) == 0 {
                from
            } else {
                later[rng.below(later.len().min(4))]
            };
            let insert: String = (0..rng.below(3)).map(|_| rng.pick(&PIECES)).collect();
            let edit = edit(&text, from, to, &insert);
            let (new, how) = check(&parse, &text, &edit);
            ways[match how {
                Reparsed::Token => 0,
                Reparsed::Node(_) => 1,
                Reparsed::Full => 2,
            }] += 1;
            text = apply(&text, &edit);
            parse = new;
        }
    }
    assert!(
        ways.iter().all(|&count| count > 100),
        "every way is tried: {ways:?}"
    );
}
