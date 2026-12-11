//! Reading `*.ungram` grammars: the shape of each node of a language.
//!
//! ```text
//! // A comment.
//! ClassDecl =
//!   Modifiers 'class' name:Name TypeParams? '{' Member* '}'
//! Member = Field | Method
//! ```
//!
//! A rule names a node and describes its children: other nodes by name, tokens in quotes,
//! `label:` to name a child, `(..)` to group, `?` for optional, `*` for any number, `|` for
//! choices.

/// The right side of a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    Node(String),
    Token(String),
    Labeled { label: String, rule: Box<Rule> },
    Seq(Vec<Rule>),
    Alt(Vec<Rule>),
    Opt(Box<Rule>),
    Rep(Box<Rule>),
}

/// The rules of a grammar, in order.
pub type Grammar = Vec<(String, Rule)>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Lexeme {
    Ident(String),
    Token(String),
    Punct(char),
}

fn lex(text: &str) -> Result<Vec<(Lexeme, usize)>, String> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    let line = |at: usize| text[..at].matches('\n').count() + 1;
    while let Some((at, c)) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if chars.peek().map(|&(_, c)| c) == Some('/') => {
                for (_, c) in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '\'' => {
                let mut token = String::new();
                loop {
                    match chars.next() {
                        Some((_, '\'')) => break,
                        Some((_, '\\')) => match chars.next() {
                            Some((_, c)) => token.push(c),
                            None => return Err(format!("line {}: unfinished token", line(at))),
                        },
                        Some((_, c)) => token.push(c),
                        None => return Err(format!("line {}: unfinished token", line(at))),
                    }
                }
                if token.is_empty() {
                    return Err(format!("line {}: empty token", line(at)));
                }
                out.push((Lexeme::Token(token), at));
            }
            '=' | '|' | '?' | '*' | '(' | ')' | ':' => out.push((Lexeme::Punct(c), at)),
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut ident = String::from(c);
                while let Some(&(_, c)) = chars.peek() {
                    if !(c.is_ascii_alphanumeric() || c == '_') {
                        break;
                    }
                    ident.push(c);
                    chars.next();
                }
                out.push((Lexeme::Ident(ident), at));
            }
            c => return Err(format!("line {}: unexpected {c:?}", line(at))),
        }
    }
    Ok(out)
}

struct Reader<'a> {
    text: &'a str,
    lexemes: Vec<(Lexeme, usize)>,
    pos: usize,
}

impl Reader<'_> {
    fn peek(&self, n: usize) -> Option<&Lexeme> {
        self.lexemes.get(self.pos + n).map(|(lexeme, _)| lexeme)
    }

    fn fail(&self, what: &str) -> String {
        let at = self
            .lexemes
            .get(self.pos)
            .map_or(self.text.len(), |&(_, at)| at);
        format!("line {}: {what}", self.text[..at].matches('\n').count() + 1)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek(0) == Some(&Lexeme::Punct(c)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// True where the next rule starts: `Name =`.
    fn at_rule_start(&self) -> bool {
        matches!(self.peek(0), Some(Lexeme::Ident(_))) && self.peek(1) == Some(&Lexeme::Punct('='))
    }

    fn rule(&mut self) -> Result<Rule, String> {
        let mut choices = vec![self.seq()?];
        while self.eat('|') {
            choices.push(self.seq()?);
        }
        Ok(if choices.len() == 1 {
            choices.remove(0)
        } else {
            Rule::Alt(choices)
        })
    }

    fn seq(&mut self) -> Result<Rule, String> {
        let mut items = Vec::new();
        while let Some(lexeme) = self.peek(0) {
            if matches!(lexeme, Lexeme::Punct('|' | ')')) || self.at_rule_start() {
                break;
            }
            items.push(self.postfix()?);
        }
        match items.len() {
            0 => Err(self.fail("expected a node or a token")),
            1 => Ok(items.remove(0)),
            _ => Ok(Rule::Seq(items)),
        }
    }

    fn postfix(&mut self) -> Result<Rule, String> {
        let mut rule = self.atom()?;
        loop {
            if self.eat('?') {
                rule = Rule::Opt(Box::new(rule));
            } else if self.eat('*') {
                rule = Rule::Rep(Box::new(rule));
            } else {
                return Ok(rule);
            }
        }
    }

    fn atom(&mut self) -> Result<Rule, String> {
        match self.peek(0).cloned() {
            Some(Lexeme::Ident(name)) => {
                self.pos += 1;
                if self.eat(':') {
                    let rule = self.postfix()?;
                    return Ok(Rule::Labeled {
                        label: name,
                        rule: Box::new(rule),
                    });
                }
                Ok(Rule::Node(name))
            }
            Some(Lexeme::Token(token)) => {
                self.pos += 1;
                Ok(Rule::Token(token))
            }
            Some(Lexeme::Punct('(')) => {
                self.pos += 1;
                let rule = self.rule()?;
                if !self.eat(')') {
                    return Err(self.fail("expected `)`"));
                }
                Ok(rule)
            }
            _ => Err(self.fail("expected a node or a token")),
        }
    }
}

/// Reads a grammar. Every node named on a right side must have a rule.
pub fn parse(text: &str) -> Result<Grammar, String> {
    let mut reader = Reader {
        text,
        lexemes: lex(text)?,
        pos: 0,
    };
    let mut grammar = Grammar::new();
    while reader.peek(0).is_some() {
        let Some(Lexeme::Ident(name)) = reader.peek(0).cloned() else {
            return Err(reader.fail("expected a rule name"));
        };
        reader.pos += 1;
        if !reader.eat('=') {
            return Err(reader.fail("expected `=`"));
        }
        if grammar.iter().any(|(other, _)| *other == name) {
            return Err(reader.fail(&format!("`{name}` has two rules")));
        }
        let rule = reader.rule()?;
        grammar.push((name, rule));
    }
    let mut missing = Vec::new();
    for (_, rule) in &grammar {
        nodes_in(rule, &mut |name| {
            if !grammar.iter().any(|(other, _)| other == name) && !missing.contains(&name) {
                missing.push(name);
            }
        });
    }
    if let Some(name) = missing.first() {
        return Err(format!("`{name}` is used but has no rule"));
    }
    Ok(grammar)
}

fn nodes_in<'a>(rule: &'a Rule, found: &mut impl FnMut(&'a str)) {
    match rule {
        Rule::Node(name) => found(name),
        Rule::Token(_) => {}
        Rule::Labeled { rule, .. } | Rule::Opt(rule) | Rule::Rep(rule) => nodes_in(rule, found),
        Rule::Seq(rules) | Rule::Alt(rules) => {
            for rule in rules {
                nodes_in(rule, found);
            }
        }
    }
}

#[cfg(test)]
#[path = "ungrammar_test.rs"]
mod tests;
