//! The names of a configuration that stand for something: variables, upstreams, named locations
//! and log formats.

use crate::parse::{Config, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Variable,
    Upstream,
    /// `@name`
    Location,
    Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Name {
    pub what: What,
    pub span: Span,
    pub declares: bool,
    /// The directive it is in.
    pub at: usize,
}

/// The variables in `word`, without the `$` and braces.
pub fn variables(text: &str, word: Span) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = word.start;
    while at < word.end {
        if bytes[at] == b'\\' {
            at += 2;
            continue;
        }
        if bytes[at] != b'$' {
            at += 1;
            continue;
        }
        let start = at + 1 + usize::from(bytes.get(at + 1) == Some(&b'{'));
        let len = bytes[start.min(word.end)..word.end]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count();
        if len > 0 {
            found.push(Span::new(start, start + len));
        }
        at = start.min(word.end) + len;
        at = at.max(start.min(word.end));
        if start >= word.end {
            break;
        }
    }
    found
}

/// Every name in `config`, in order.
pub fn all(text: &str, config: &Config) -> Vec<Name> {
    let mut found = Vec::new();
    for (at, directive) in config.directives.iter().enumerate() {
        let name = directive.name.of(text);
        let mut add = |what, span, declares| {
            found.push(Name {
                what,
                span,
                declares,
                at,
            });
        };
        for (number, &word) in directive.args.iter().enumerate() {
            let last = number + 1 == directive.args.len();
            let declares = match name {
                "set" | "auth_request_set" | "perl_set" | "js_set" => number == 0,
                "map" | "geo" | "split_clients" => last && directive.block.is_some(),
                _ => false,
            };
            for variable in variables(text, word) {
                add(What::Variable, variable, declares);
            }
            let written = word.of(text);
            if written.starts_with('@') && matches!(name, "location" | "try_files" | "error_page") {
                add(What::Location, word, name == "location");
            }
        }
        // A value a table gives, such as `default $host;`.
        if directive.name.of(text).contains('$') {
            for variable in variables(text, directive.name) {
                add(What::Variable, variable, false);
            }
        }
        match (name, directive.args.as_slice()) {
            ("upstream", [name, ..]) => add(What::Upstream, *name, true),
            ("log_format", [name, ..]) => add(What::Format, *name, true),
            ("access_log", [_, name, ..]) if !name.of(text).contains(['=', '$']) => {
                add(What::Format, *name, false);
            }
            ("proxy_pass" | "grpc_pass" | "fastcgi_pass" | "uwsgi_pass", [to, ..]) => {
                let written = to.of(text);
                let start = written.find("://").map_or(0, |p| p + 3);
                let len = written[start..]
                    .find(['/', ':', '$', '?'])
                    .unwrap_or(written.len() - start);
                if len > 0 && written.as_bytes()[start] != b'"' {
                    let start = to.start + start;
                    add(What::Upstream, Span::new(start, start + len), false);
                }
            }
            _ => {}
        }
    }
    found.sort_by_key(|name| name.span);
    found
}
