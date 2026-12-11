use super::{Rule, parse};

fn node(name: &str) -> Rule {
    Rule::Node(name.into())
}

fn token(text: &str) -> Rule {
    Rule::Token(text.into())
}

#[test]
fn reads_rules_with_every_kind_of_part() {
    let grammar = parse(
        "// Files.\nFile = Item*\nItem = Fn | Use\n\
         Fn = 'fn' name:Name '(' (Param (',' Param)*)? ')' ';'?\n\
         Use = 'use' Name ';'\nParam = Name\nName = 'ident' | '\\''",
    )
    .expect("grammar");
    let names: Vec<_> = grammar.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["File", "Item", "Fn", "Use", "Param", "Name"]);
    assert_eq!(grammar[0].1, Rule::Rep(Box::new(node("Item"))));
    assert_eq!(grammar[1].1, Rule::Alt(vec![node("Fn"), node("Use")]));
    assert_eq!(
        grammar[2].1,
        Rule::Seq(vec![
            token("fn"),
            Rule::Labeled {
                label: "name".into(),
                rule: Box::new(node("Name")),
            },
            token("("),
            Rule::Opt(Box::new(Rule::Seq(vec![
                node("Param"),
                Rule::Rep(Box::new(Rule::Seq(vec![token(","), node("Param")]))),
            ]))),
            token(")"),
            Rule::Opt(Box::new(token(";"))),
        ])
    );
    assert_eq!(grammar[5].1, Rule::Alt(vec![token("ident"), token("'")]));
}

#[test]
fn says_where_a_grammar_is_wrong() {
    assert_eq!(
        parse("A = B").expect_err("missing"),
        "`B` is used but has no rule"
    );
    assert_eq!(
        parse("A = 'a'\nA = 'b'").expect_err("twice"),
        "line 2: `A` has two rules"
    );
    assert_eq!(
        parse("A =\n  ( 'a'").expect_err("open"),
        "line 2: expected `)`"
    );
    assert_eq!(
        parse("A = 'a").expect_err("token"),
        "line 1: unfinished token"
    );
    assert_eq!(
        parse("A = ").expect_err("empty"),
        "line 1: expected a node or a token"
    );
}
