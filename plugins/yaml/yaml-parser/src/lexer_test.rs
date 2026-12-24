use devforge_yaml_syntax::kinds;

use super::lex;

/// The tokens of `text` but white space, as `KIND:text`, and the lexer's errors.
fn tokens(text: &str) -> (Vec<String>, Vec<&'static str>) {
    let lexed = lex(text);
    let tokens = (0..lexed.len())
        .filter(|&i| lexed.kind(i) != kinds::WHITESPACE)
        .map(|i| {
            format!(
                "{}:{}",
                kinds::name(lexed.kind(i)).unwrap_or("?"),
                lexed.token_text(i)
            )
        })
        .collect();
    (
        tokens,
        lexed.errors().iter().map(|&(_, code)| code).collect(),
    )
}

#[test]
fn block_mappings_and_sequences() {
    let (tokens, errors) =
        tokens("# c\nserver:\n  port: 8080 # p\n  hosts:\n    - a:b\n    - -1\nurl: http://x\n");
    assert_eq!(
        tokens,
        [
            "COMMENT:# c",
            "PLAIN:server",
            "COLON::",
            "PLAIN:port",
            "COLON::",
            "PLAIN:8080",
            "COMMENT:# p",
            "PLAIN:hosts",
            "COLON::",
            "DASH:-",
            "PLAIN:a:b",
            "DASH:-",
            "PLAIN:-1",
            "PLAIN:url",
            "COLON::",
            "PLAIN:http://x",
        ]
    );
    assert!(errors.is_empty());
}

#[test]
fn flow_collections_quotes_and_properties() {
    let (tokens, errors) = tokens("a: &x !!map {\"k\":1, b: [c, 'it''s', *y]}\n");
    assert_eq!(
        tokens,
        [
            "PLAIN:a",
            "COLON::",
            "ANCHOR:&x",
            "TAG:!!map",
            "L_CURLY:{",
            "DOUBLE_QUOTED:\"k\"",
            "COLON::",
            "PLAIN:1",
            "COMMA:,",
            "PLAIN:b",
            "COLON::",
            "L_BRACK:[",
            "PLAIN:c",
            "COMMA:,",
            "SINGLE_QUOTED:'it''s'",
            "COMMA:,",
            "ALIAS:*y",
            "R_BRACK:]",
            "R_CURLY:}",
        ]
    );
    assert!(errors.is_empty());
}

#[test]
fn block_scalars_take_their_indented_lines() {
    let (tokens, _) = tokens("key: |-\n  one\n\n  two\nnext: >\n    folded\n      - x\n");
    assert_eq!(
        tokens,
        [
            "PLAIN:key",
            "COLON::",
            "BLOCK_SCALAR:|-\n  one\n\n  two",
            "PLAIN:next",
            "COLON::",
            "BLOCK_SCALAR:>\n    folded\n      - x",
        ]
    );
}

#[test]
fn documents_directives_and_broken_strings() {
    let (tokens, errors) = tokens("%YAML 1.2\n---\na: \"open\n...\n");
    assert_eq!(
        tokens,
        [
            "DIRECTIVE:%YAML 1.2",
            "DOC_START:---",
            "PLAIN:a",
            "COLON::",
            "DOUBLE_QUOTED:\"open",
            "DOC_END:...",
        ]
    );
    assert_eq!(errors, ["yaml.unterminated-string"]);
}

#[test]
fn a_plain_scalar_goes_on_over_lines_starting_like_indicators() {
    let (tokens, _) = tokens("run: diff a b\n  || { echo x; }\n  > out\nk: [1]\n");
    assert_eq!(
        tokens,
        [
            "PLAIN:run",
            "COLON::",
            "PLAIN:diff a b",
            "PLAIN:|| { echo x; }",
            "PLAIN:> out",
            "PLAIN:k",
            "COLON::",
            "L_BRACK:[",
            "PLAIN:1",
            "R_BRACK:]",
        ]
    );
}

#[test]
fn a_block_scalar_on_a_line_of_its_own_takes_lines_as_indented() {
    let (tokens, _) = tokens("doc:\n    !string |-\n    text\nnext: 1\n");
    assert_eq!(
        tokens,
        [
            "PLAIN:doc",
            "COLON::",
            "TAG:!string",
            "BLOCK_SCALAR:|-\n    text",
            "PLAIN:next",
            "COLON::",
            "PLAIN:1"
        ]
    );
}

#[test]
fn a_block_scalar_in_a_list_ends_at_the_next_key() {
    let (tokens, _) = tokens(
        "- run: |\n    make\n      all\n  env:\n- - k: >\n      a\n    m: |\n    n: 1\n- &a |\n x\n- y\n",
    );
    assert_eq!(
        tokens,
        [
            "DASH:-",
            "PLAIN:run",
            "COLON::",
            "BLOCK_SCALAR:|\n    make\n      all",
            "PLAIN:env",
            "COLON::",
            "DASH:-",
            "DASH:-",
            "PLAIN:k",
            "COLON::",
            "BLOCK_SCALAR:>\n      a",
            "PLAIN:m",
            "COLON::",
            "BLOCK_SCALAR:|",
            "PLAIN:n",
            "COLON::",
            "PLAIN:1",
            "DASH:-",
            "ANCHOR:&a",
            "BLOCK_SCALAR:|\n x",
            "DASH:-",
            "PLAIN:y",
        ]
    );
}
