//! Typed syntax for each language, generated from its grammar.
//!
//! A language keeps a `syntax.toml` next to its code:
//!
//! ```toml
//! language = 7                     # its LanguageId
//! grammar = "java.ungram"          # see `ungrammar`
//! kinds = "src/generated/kinds.rs" # where the kinds go
//! nodes = "src/generated/nodes.rs" # where the node types go
//! kinds-module = "crate::generated::kinds"
//! tokens = ["ident", "whitespace"] # named tokens; other quoted words are keywords
//! ```
//!
//! Paths are relative to the `syntax.toml`. The kinds module numbers the tokens (named ones,
//! then punctuation, then keywords) from 0 and the nodes from 256, and spells punctuation and
//! keywords; the nodes module has a type per rule: a struct with accessors for its children,
//! or an enum when the rule is a choice between nodes.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

use crate::ungrammar::{self, Grammar, Rule};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Config {
    pub language: u16,
    pub grammar: String,
    pub kinds: String,
    pub nodes: String,
    pub kinds_module: String,
    #[serde(default)]
    pub tokens: Vec<String>,
}

/// Punctuation and the name of its kind.
const PUNCTUATION: &[(&str, &str)] = &[
    (";", "SEMICOLON"),
    (",", "COMMA"),
    ("(", "L_PAREN"),
    (")", "R_PAREN"),
    ("{", "L_CURLY"),
    ("}", "R_CURLY"),
    ("[", "L_BRACK"),
    ("]", "R_BRACK"),
    ("<", "L_ANGLE"),
    (">", "R_ANGLE"),
    ("@", "AT"),
    ("...", "DOT3"),
    (".", "DOT"),
    ("::", "COLON2"),
    (":", "COLON"),
    ("?", "QUESTION"),
    ("->", "ARROW"),
    ("=", "EQ"),
    ("==", "EQ2"),
    ("!", "BANG"),
    ("!=", "NEQ"),
    ("~", "TILDE"),
    ("+", "PLUS"),
    ("-", "MINUS"),
    ("*", "STAR"),
    ("/", "SLASH"),
    ("%", "PERCENT"),
    ("&", "AMP"),
    ("&&", "AMP2"),
    ("|", "PIPE"),
    ("||", "PIPE2"),
    ("^", "CARET"),
    ("++", "PLUS2"),
    ("--", "MINUS2"),
    ("<<", "SHL"),
    (">>", "SHR"),
    (">>>", "USHR"),
    ("<=", "LT_EQ"),
    (">=", "GT_EQ"),
    ("+=", "PLUS_EQ"),
    ("-=", "MINUS_EQ"),
    ("*=", "STAR_EQ"),
    ("/=", "SLASH_EQ"),
    ("%=", "PERCENT_EQ"),
    ("&=", "AMP_EQ"),
    ("|=", "PIPE_EQ"),
    ("^=", "CARET_EQ"),
    ("<<=", "SHL_EQ"),
    (">>=", "SHR_EQ"),
    (">>>=", "USHR_EQ"),
    ("#", "POUND"),
    ("$", "DOLLAR"),
];

const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// `ClassDecl` → `CLASS_DECL`.
fn screaming(name: &str) -> String {
    let mut out = String::new();
    for (index, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && index > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_uppercase());
    }
    out
}

fn snake(name: &str) -> String {
    screaming(name).to_ascii_lowercase()
}

fn plural(name: &str) -> String {
    if name.ends_with('s') || name.ends_with('x') || name.ends_with("sh") || name.ends_with("ch") {
        format!("{name}es")
    } else if let Some(stem) = name.strip_suffix('y')
        && !stem.ends_with(['a', 'e', 'i', 'o', 'u'])
    {
        format!("{stem}ies")
    } else {
        format!("{name}s")
    }
}

/// A field name that is not a Rust keyword.
fn field_name(name: &str) -> String {
    match name {
        "self" | "super" | "crate" => format!("{name}_"),
        _ if RUST_KEYWORDS.contains(&name) => format!("r#{name}"),
        _ => name.to_string(),
    }
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// The tokens of a language: their kind names and, for punctuation and keywords, their text.
struct Tokens {
    all: Vec<(String, Option<String>)>,
}

impl Tokens {
    fn new(config: &Config, grammar: &Grammar) -> Result<Self, String> {
        let mut all: Vec<(String, Option<String>)> = config
            .tokens
            .iter()
            .map(|name| (name.to_ascii_uppercase(), None))
            .collect();
        let mut used = Vec::new();
        for (_, rule) in grammar {
            tokens_in(rule, &mut used);
        }
        let mut keywords = Vec::new();
        for text in used {
            if is_word(&text) {
                if !config.tokens.contains(&text) {
                    keywords.push((
                        format!("{}_KW", text.replace('-', "_").to_ascii_uppercase()),
                        Some(text),
                    ));
                }
            } else {
                let (_, name) = PUNCTUATION
                    .iter()
                    .find(|(spelled, _)| *spelled == text)
                    .ok_or_else(|| format!("no kind name for the punctuation {text:?}"))?;
                all.push((name.to_string(), Some(text)));
            }
        }
        all.extend(keywords);
        if all.len() > 256 {
            return Err(format!("{} tokens; at most 256 fit", all.len()));
        }
        Ok(Self { all })
    }

    /// The kind name of the token written `text` in the grammar.
    fn kind(&self, text: &str) -> &str {
        self.all
            .iter()
            .find(|(name, spelled)| {
                spelled.as_deref() == Some(text)
                    || (spelled.is_none() && name.eq_ignore_ascii_case(text))
            })
            .map(|(name, _)| name.as_str())
            .unwrap_or_default()
    }
}

fn tokens_in(rule: &Rule, out: &mut Vec<String>) {
    match rule {
        Rule::Token(text) => {
            if !out.contains(text) {
                out.push(text.clone());
            }
        }
        Rule::Node(_) => {}
        Rule::Labeled { rule, .. } | Rule::Opt(rule) | Rule::Rep(rule) => tokens_in(rule, out),
        Rule::Seq(rules) | Rule::Alt(rules) => {
            for rule in rules {
                tokens_in(rule, out);
            }
        }
    }
}

/// A rule that is a choice between nodes becomes an enum.
fn choices(rule: &Rule) -> Option<Vec<&str>> {
    let Rule::Alt(rules) = rule else { return None };
    rules
        .iter()
        .map(|rule| match rule {
            Rule::Node(name) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

/// The kinds module.
pub fn render_kinds(config: &Config, grammar: &Grammar) -> Result<String, String> {
    let tokens = Tokens::new(config, grammar)?;
    let nodes: Vec<&str> = grammar
        .iter()
        .filter(|(_, rule)| choices(rule).is_none())
        .map(|(name, _)| name.as_str())
        .collect();
    let mut out = format!(
        "//! The kinds of this language's tokens and nodes.\n//!\n\
         //! Generated by `cargo xtask codegen` from `{}`; do not edit by hand.\n\n\
         use devforge_syntax::{{LanguageId, SyntaxKind}};\n\n\
         /// This language's share of the kind space.\n\
         pub const LANGUAGE: LanguageId = LanguageId::new({});\n\n\
         const fn kind(local: u16) -> SyntaxKind {{\n    SyntaxKind::new(LANGUAGE, local)\n}}\n\n",
        config.grammar, config.language
    );
    for (local, (name, spelled)) in tokens.all.iter().enumerate() {
        if let Some(text) = spelled {
            out.push_str(&format!("/// `{text}`\n"));
        }
        out.push_str(&format!("pub const {name}: SyntaxKind = kind({local});\n"));
    }
    out.push('\n');
    for (local, name) in nodes.iter().enumerate() {
        out.push_str(&format!(
            "pub const {}: SyntaxKind = kind({});\n",
            screaming(name),
            256 + local
        ));
    }
    out.push_str(
        "\n/// The name of a kind of this language.\npub fn name(kind: SyntaxKind) -> Option<&'static str> {\n    if kind.language() != LANGUAGE {\n        return None;\n    }\n    Some(match kind.local() {\n",
    );
    for (local, (name, _)) in tokens.all.iter().enumerate() {
        out.push_str(&format!("        {local} => \"{name}\",\n"));
    }
    for (local, name) in nodes.iter().enumerate() {
        out.push_str(&format!(
            "        {} => \"{}\",\n",
            256 + local,
            screaming(name)
        ));
    }
    out.push_str("        _ => return None,\n    })\n}\n");
    out.push_str(
        "\n/// How a punctuation or keyword token is written: what to show when one is expected.\npub fn text(kind: SyntaxKind) -> Option<&'static str> {\n    Some(match kind {\n",
    );
    for (name, spelled) in &tokens.all {
        if let Some(text) = spelled {
            out.push_str(&format!("        {name} => {text:?},\n"));
        }
    }
    out.push_str("        _ => return None,\n    })\n}\n");
    for (function, doc, words) in [
        ("keyword", "The keyword written `text`.", true),
        ("punctuation", "The punctuation written `text`.", false),
    ] {
        out.push_str(&format!(
            "\n/// {doc}\npub fn {function}(text: &str) -> Option<SyntaxKind> {{\n"
        ));
        let arms: Vec<String> = tokens
            .all
            .iter()
            .filter_map(|(name, spelled)| {
                let text = spelled.as_ref()?;
                (is_word(text) == words).then(|| format!("        {text:?} => {name},\n"))
            })
            .collect();
        if arms.is_empty() {
            // A language without keywords (or punctuation) has none to match.
            out.push_str("    let _ = text;\n    None\n}\n");
        } else {
            out.push_str("    Some(match text {\n");
            out.extend(arms);
            out.push_str("        _ => return None,\n    })\n}\n");
        }
    }
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
enum Field {
    Node {
        name: String,
        ty: String,
        many: bool,
    },
    Token {
        name: String,
        kinds: Vec<String>,
    },
}

impl Field {
    fn name(&self) -> &str {
        match self {
            Self::Node { name, .. } | Self::Token { name, .. } => name,
        }
    }
}

fn fields(
    rule: &Rule,
    label: Option<&str>,
    many: bool,
    tokens: &Tokens,
    out: &mut Vec<Field>,
) -> Result<(), String> {
    let field = match rule {
        Rule::Node(ty) => Field::Node {
            name: label.map_or_else(
                || if many { plural(&snake(ty)) } else { snake(ty) },
                str::to_string,
            ),
            ty: ty.clone(),
            many,
        },
        Rule::Token(text) => {
            let kind = tokens.kind(text).to_string();
            Field::Token {
                name: label.map_or_else(
                    || format!("{}_token", kind.to_ascii_lowercase()),
                    str::to_string,
                ),
                kinds: vec![kind],
            }
        }
        Rule::Labeled { label, rule } => {
            // A labelled choice of tokens is one field: the operator of `a + b`.
            if let Rule::Alt(choices) = &**rule
                && let Some(kinds) = choices
                    .iter()
                    .map(|choice| match choice {
                        Rule::Token(text) => Some(tokens.kind(text).to_string()),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
            {
                Field::Token {
                    name: label.clone(),
                    kinds,
                }
            } else {
                return fields(rule, Some(label), many, tokens, out);
            }
        }
        Rule::Opt(rule) => return fields(rule, label, many, tokens, out),
        Rule::Rep(rule) => return fields(rule, label, true, tokens, out),
        Rule::Seq(rules) | Rule::Alt(rules) => {
            for rule in rules {
                fields(rule, label, many, tokens, out)?;
            }
            return Ok(());
        }
    };
    match (
        out.iter_mut().find(|other| other.name() == field.name()),
        field,
    ) {
        (None, field) => out.push(field),
        (Some(Field::Token { .. }), Field::Token { .. }) => {}
        // The same child once and again: `Name (',' Name)*` gives one list.
        (
            Some(Field::Node { ty, many, .. }),
            Field::Node {
                ty: other,
                many: more,
                ..
            },
        ) if *ty == other => *many |= more,
        (Some(_), field) => {
            return Err(format!("two different children named `{}`", field.name()));
        }
    }
    Ok(())
}

/// The nodes module.
pub fn render_nodes(config: &Config, grammar: &Grammar) -> Result<String, String> {
    let tokens = Tokens::new(config, grammar)?;
    let mut body = String::new();
    let mut uses = BTreeSet::new();
    for (name, rule) in grammar {
        if let Some(variants) = choices(rule) {
            body.push_str(&format!(
                "\n#[derive(Debug, Clone, PartialEq, Eq, Hash)]\npub enum {name} {{\n"
            ));
            for variant in &variants {
                body.push_str(&format!("    {variant}({variant}),\n"));
            }
            body.push_str(&format!(
                "}}\n\nimpl AstNode for {name} {{\n    fn can_cast(kind: SyntaxKind) -> bool {{\n        {}\n    }}\n\n    fn cast(syntax: SyntaxNode) -> Option<Self> {{\n",
                variants
                    .iter()
                    .map(|variant| format!("{variant}::can_cast(kind)"))
                    .collect::<Vec<_>>()
                    .join(" || ")
            ));
            for variant in &variants {
                body.push_str(&format!(
                    "        if {variant}::can_cast(syntax.kind()) {{\n            return {variant}::cast(syntax).map(Self::{variant});\n        }}\n"
                ));
            }
            body.push_str("        None\n    }\n\n    fn syntax(&self) -> &SyntaxNode {\n        match self {\n");
            for variant in &variants {
                body.push_str(&format!(
                    "            Self::{variant}(it) => it.syntax(),\n"
                ));
            }
            body.push_str("        }\n    }\n}\n");
            for variant in &variants {
                body.push_str(&format!(
                    "\nimpl From<{variant}> for {name} {{\n    fn from(it: {variant}) -> Self {{\n        Self::{variant}(it)\n    }}\n}}\n"
                ));
            }
            continue;
        }
        let mut list = Vec::new();
        fields(rule, None, false, &tokens, &mut list)
            .map_err(|error| format!("`{name}`: {error}"))?;
        body.push_str(&format!(
            "\n#[derive(Debug, Clone, PartialEq, Eq, Hash)]\npub struct {name} {{\n    syntax: SyntaxNode,\n}}\n\n\
             impl AstNode for {name} {{\n    fn can_cast(kind: SyntaxKind) -> bool {{\n        kind == {}\n    }}\n\n\
             fn cast(syntax: SyntaxNode) -> Option<Self> {{\n        Self::can_cast(syntax.kind()).then_some(Self {{ syntax }})\n    }}\n\n\
             fn syntax(&self) -> &SyntaxNode {{\n        &self.syntax\n    }}\n}}\n",
            screaming(name)
        ));
        if list.is_empty() {
            continue;
        }
        body.push_str(&format!("\nimpl {name} {{\n"));
        for (index, field) in list.iter().enumerate() {
            let method = field_name(field.name());
            match field {
                Field::Node { ty, many: true, .. } => {
                    uses.insert("AstChildren");
                    body.push_str(&format!(
                        "    pub fn {method}(&self) -> AstChildren<{ty}> {{\n        support::children(&self.syntax)\n    }}\n"
                    ));
                }
                Field::Node {
                    ty, many: false, ..
                } => {
                    let before = list[..index]
                        .iter()
                        .filter(
                            |other| matches!(other, Field::Node { ty: other, .. } if other == ty),
                        )
                        .count();
                    let call = if before == 0 {
                        "support::child(&self.syntax)".to_string()
                    } else {
                        format!("support::nth_child(&self.syntax, {before})")
                    };
                    body.push_str(&format!(
                        "    pub fn {method}(&self) -> Option<{ty}> {{\n        {call}\n    }}\n"
                    ));
                }
                Field::Token { kinds, .. } => {
                    uses.insert("SyntaxToken");
                    let call = match kinds.as_slice() {
                        [kind] => format!("support::token(&self.syntax, {kind})"),
                        kinds => {
                            format!("support::token_in(&self.syntax, &[{}])", kinds.join(", "))
                        }
                    };
                    body.push_str(&format!(
                        "    pub fn {method}(&self) -> Option<SyntaxToken> {{\n        {call}\n    }}\n"
                    ));
                }
            }
        }
        body.push_str("}\n");
        uses.insert("support");
    }
    let mut out = format!(
        "//! Typed views of this language's nodes.\n//!\n\
         //! Generated by `cargo xtask codegen` from `{}`; do not edit by hand.\n\n\
         #![allow(clippy::enum_variant_names)]\n\n",
        config.grammar
    );
    let ast: Vec<&str> = ["AstChildren", "AstNode", "support"]
        .into_iter()
        .filter(|name| *name == "AstNode" || uses.contains(name))
        .collect();
    out.push_str(&format!(
        "use devforge_syntax::ast::{{{}}};\n",
        ast.join(", ")
    ));
    let syntax: Vec<&str> = ["SyntaxKind", "SyntaxNode", "SyntaxToken"]
        .into_iter()
        .filter(|name| *name != "SyntaxToken" || uses.contains(name))
        .collect();
    out.push_str(&format!(
        "use devforge_syntax::{{{}}};\n\n",
        syntax.join(", ")
    ));
    out.push_str(&format!(
        "#[allow(unused_imports)]\nuse {}::*;\n",
        config.kinds_module
    ));
    out.push_str(&body);
    Ok(out)
}

/// The text through rustfmt, so the generated files pass the format check.
fn rustfmt(text: &str) -> Result<String, String> {
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("rustfmt: {err}"))?;
    child
        .stdin
        .take()
        .ok_or("rustfmt: no input")?
        .write_all(text.as_bytes())
        .map_err(|err| format!("rustfmt: {err}"))?;
    let output = child
        .wait_with_output()
        .map_err(|err| format!("rustfmt: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "rustfmt: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout).map_err(|err| format!("rustfmt: {err}"))
}

/// Every `syntax.toml` under `dir`, skipping build output and hidden folders.
fn configs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let path = entry.path();
        if path.is_dir() {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                configs(&path, out);
            }
        } else if name == "syntax.toml" {
            out.push(path);
        }
    }
}

/// The files to generate for every language under `root`: path and content.
pub fn render_all(root: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let mut found = Vec::new();
    for top in ["crates", "plugins"] {
        configs(&root.join(top), &mut found);
    }
    let mut files = Vec::new();
    for path in found {
        let shown = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let text = fs::read_to_string(&path).map_err(|err| format!("{shown}: {err}"))?;
        let config: Config = toml::from_str(&text).map_err(|err| format!("{shown}: {err}"))?;
        let dir = path.parent().unwrap_or(root);
        let grammar_path = dir.join(&config.grammar);
        let grammar_text = fs::read_to_string(&grammar_path)
            .map_err(|err| format!("{}: {err}", grammar_path.display()))?;
        let grammar =
            ungrammar::parse(&grammar_text).map_err(|err| format!("{}: {err}", config.grammar))?;
        let kinds = render_kinds(&config, &grammar).map_err(|err| format!("{shown}: {err}"))?;
        let nodes = render_nodes(&config, &grammar).map_err(|err| format!("{shown}: {err}"))?;
        files.push((dir.join(&config.kinds), rustfmt(&kinds)?));
        files.push((dir.join(&config.nodes), rustfmt(&nodes)?));
    }
    Ok(files)
}

#[cfg(test)]
#[path = "syntax_gen_test.rs"]
mod tests;
