//! Whether a space goes between two tokens on a line.

use devforge_java_syntax::kinds::{
    self, AMP, ARROW, ASSERT_STMT, AT, CAST_EXPR, CATCH_TYPE, COLON, COLON2, COMMA,
    CONDITIONAL_EXPR, CONSTRUCTOR_CALL, DOT, DOT3, FOR_EACH_STMT, IDENT, L_ANGLE, L_BRACK, L_CURLY,
    L_PAREN, METHOD_CALL, METHOD_REF, MINUS2, PLUS2, POSTFIX_EXPR, PREFIX_EXPR, QUESTION, R_ANGLE,
    R_BRACK, R_CURLY, R_PAREN, SEMICOLON, SUPER_KW, THIS_KW, TYPE_ARGS, TYPE_BOUND, TYPE_PARAMS,
    WILDCARD_TYPE,
};
use devforge_syntax::{SyntaxKind, SyntaxToken};

/// Whether `kind` is a name, a keyword or a literal.
pub fn is_word(kind: SyntaxKind) -> bool {
    kind == IDENT
        || kinds::name(kind).is_some_and(|name| name.ends_with("_KW") || name.ends_with("LITERAL"))
        || kind == kinds::TEXT_BLOCK
}

fn is_keyword(kind: SyntaxKind) -> bool {
    kinds::name(kind).is_some_and(|name| name.ends_with("_KW"))
}

/// The operators written with a space on each side.
fn is_spaced_operator(token: &SyntaxToken) -> bool {
    let kind = token.kind();
    let parent = token.parent().kind();
    match kind {
        ARROW => true,
        QUESTION => parent == CONDITIONAL_EXPR,
        COLON => matches!(parent, CONDITIONAL_EXPR | FOR_EACH_STMT | ASSERT_STMT),
        AMP => parent != PREFIX_EXPR,
        L_ANGLE | R_ANGLE => !matches!(parent, TYPE_ARGS | TYPE_PARAMS),
        _ if parent == PREFIX_EXPR || parent == POSTFIX_EXPR => false,
        _ => {
            let Some(text) = kinds::text(kind) else {
                return false;
            };
            // `=` and the binary and assignment operators; `|` between caught types.
            matches!(
                text,
                "=" | "=="
                    | "!="
                    | "<="
                    | ">="
                    | "&&"
                    | "||"
                    | "|"
                    | "^"
                    | "+"
                    | "-"
                    | "*"
                    | "/"
                    | "%"
                    | "<<"
                    | ">>"
                    | ">>>"
                    | "+="
                    | "-="
                    | "*="
                    | "/="
                    | "%="
                    | "&="
                    | "|="
                    | "^="
                    | "<<="
                    | ">>="
                    | ">>>="
            ) && !(kind == kinds::STAR && parent == kinds::IMPORT_DECL)
        }
    }
}

/// Whether a space goes between `prev` and `next`, two tokens printed on one line.
pub fn space(prev: &SyntaxToken, next: &SyntaxToken) -> bool {
    let decided = decide(prev, next);
    decided || would_join(prev.text(), next.text())
}

fn decide(prev: &SyntaxToken, next: &SyntaxToken) -> bool {
    let (p, n) = (prev.kind(), next.kind());
    let (pp, np) = (prev.parent().kind(), next.parent().kind());
    let generic = |parent: SyntaxKind| matches!(parent, TYPE_ARGS | TYPE_PARAMS);
    // Never before these, never after those.
    if matches!(
        n,
        SEMICOLON | COMMA | R_PAREN | R_BRACK | DOT | COLON2 | DOT3
    ) {
        return false;
    }
    if matches!(p, L_PAREN | L_BRACK | DOT | AT | COLON2) {
        return false;
    }
    if p == L_ANGLE && generic(pp) {
        return false;
    }
    if n == R_ANGLE && generic(np) {
        return false;
    }
    if n == L_ANGLE && generic(np) {
        // `List<T>`, but `public <T> void`.
        return is_keyword(p) || p == R_PAREN;
    }
    if p == R_ANGLE && generic(pp) {
        // `this.<T>call()`, `Type::<T>call`: the arguments of a call go with its name.
        let call = prev
            .parent()
            .parent()
            .is_some_and(|n| matches!(n.kind(), METHOD_CALL | CONSTRUCTOR_CALL | METHOD_REF));
        return !call && (is_word(n) || n == L_CURLY || n == AT || n == QUESTION);
    }
    if p == QUESTION && pp == WILDCARD_TYPE {
        return is_word(n) || n == AT;
    }
    if n == L_BRACK {
        return false;
    }
    // A prefix operator goes with its operand, a postfix one with what it follows.
    if pp == PREFIX_EXPR && is_operator(p) {
        return false;
    }
    if matches!(n, PLUS2 | MINUS2) && np == POSTFIX_EXPR {
        return false;
    }
    if n == L_PAREN {
        // `call(`, `this(`, `super(`, but `if (`, `= (`, `(Type) (`.
        return !matches!(p, IDENT | THIS_KW | SUPER_KW | R_ANGLE);
    }
    if is_spaced_operator(prev) || is_spaced_operator(next) {
        return true;
    }
    if n == COLON {
        // `case A:`, `label:`.
        return false;
    }
    if matches!(
        p,
        COMMA | SEMICOLON | COLON | R_CURLY | R_BRACK | R_PAREN | DOT3
    ) {
        return true;
    }
    if n == L_CURLY || n == AT || n == kinds::ARROW {
        return true;
    }
    if p == AMP || n == AMP {
        return pp == TYPE_BOUND || pp == CAST_EXPR;
    }
    if pp == CATCH_TYPE || np == CATCH_TYPE {
        return !matches!(n, R_PAREN);
    }
    // `return -1`, `case -1`, `throw new`: a keyword stands apart.
    is_keyword(p) || is_word(p) && is_word(n)
}

/// Whether `kind` is punctuation other than brackets.
fn is_operator(kind: SyntaxKind) -> bool {
    kinds::text(kind).is_some_and(|text| !text.chars().any(char::is_alphabetic))
        && !matches!(
            kind,
            L_PAREN | R_PAREN | L_BRACK | R_BRACK | L_CURLY | R_CURLY
        )
}

/// Whether two tokens written together would read as another token: two operators that join,
/// two words, a slash starting a comment. The parser joins `>` and `=` into `>=` itself.
fn would_join(prev: &str, next: &str) -> bool {
    if prev.ends_with('>') && next.starts_with('=') {
        return true;
    }
    let joined = format!("{prev}{next}");
    let lexed = devforge_java_lexer::lex(&joined);
    !(lexed.len() == 2 && lexed.token_text(0) == prev)
}

#[cfg(test)]
#[path = "spacing_test.rs"]
mod tests;
