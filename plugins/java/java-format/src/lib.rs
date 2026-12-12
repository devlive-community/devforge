//! The Java formatter.
//!
//! [`format`] reads a file's syntax tree into a document (see `devforge-format`) and lays it out
//! by a [`JavaStyle`]: one member and one statement a line, blocks indented, spaces around
//! operators and after commas, lists and operator chains wrapped when too long, comments kept
//! where they were and empty lines kept up to a limit.
//!
//! It only ever changes whitespace, and checks that it did: the formatted text must read as
//! the same tokens and comments as the original, or the original is kept. A file with syntax
//! errors is not formatted, as its tree may not say what the text means.

mod builder;
mod spacing;

use devforge_format::{IndentStyle, LineEnding, PrintOptions, print};
use devforge_java_syntax::kinds::{BLOCK_COMMENT, DOC_COMMENT, WHITESPACE};

/// How Java code is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JavaStyle {
    /// The columns of one level of indentation.
    pub indent: u8,
    /// The columns a wrapped line is indented by, more than its first line.
    pub continuation_indent: u8,
    /// Whether levels of indentation are tabs.
    pub use_tabs: bool,
    /// The columns lines should keep within.
    pub line_width: u32,
    /// The empty lines kept in a row, at most.
    pub keep_blank_lines: u8,
}

impl Default for JavaStyle {
    fn default() -> Self {
        Self {
            indent: 4,
            continuation_indent: 8,
            use_tabs: false,
            line_width: 120,
            keep_blank_lines: 2,
        }
    }
}

/// Why a text was not formatted: a message of the Java plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Declined {
    /// The text has syntax errors.
    SyntaxErrors,
    /// The text nests too deeply to format.
    TooDeep,
    /// The formatter would have changed more than whitespace: a fault of the formatter.
    Unsafe,
}

impl Declined {
    pub fn key(self) -> &'static str {
        match self {
            Declined::SyntaxErrors => "java.format.syntax-errors",
            Declined::TooDeep => "java.format.too-deep",
            Declined::Unsafe => "java.format.unsafe",
        }
    }
}

/// The deepest tree formatted; a deeper one is declined.
const MAX_TREE_DEPTH: usize = 10_000;
/// The stack the formatter runs on: it walks the tree by recursion.
const STACK: usize = 256 * 1024 * 1024;

/// `text` laid out by `style`.
pub fn format(text: &str, style: &JavaStyle) -> Result<String, Declined> {
    let parse = devforge_java_parser::parse(text);
    if !parse.errors.is_empty() {
        return Err(Declined::SyntaxErrors);
    }
    let root = parse.syntax();
    if depth(&root) > MAX_TREE_DEPTH {
        return Err(Declined::TooDeep);
    }
    let crlf = text.contains("\r\n");
    let options = PrintOptions {
        width: style.line_width,
        indent: if style.use_tabs {
            IndentStyle::Tabs(style.indent)
        } else {
            IndentStyle::Spaces(style.indent)
        },
        line_ending: if crlf {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        },
    };
    let style = *style;
    let green = parse.green.clone();
    let formatted = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(scope, move || {
                let root = devforge_syntax::SyntaxNode::new_root(green);
                let doc = builder::build(&root, &style);
                print(&doc, &options)
            })
            .map(|thread| thread.join())
    });
    let Ok(Ok(mut formatted)) = formatted else {
        return Err(Declined::Unsafe);
    };
    if !formatted.is_empty() {
        formatted.push_str(if crlf { "\r\n" } else { "\n" });
    }
    if same_tokens(text, &formatted) {
        Ok(formatted)
    } else {
        Err(Declined::Unsafe)
    }
}

/// The depth of the tree under `root`, walked without recursion.
fn depth(root: &devforge_syntax::SyntaxNode) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    for event in root.preorder() {
        match event {
            devforge_syntax::WalkEvent::Enter(_) => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            devforge_syntax::WalkEvent::Leave(_) => depth -= 1,
        }
    }
    deepest
}

/// Whether `a` and `b` read as the same tokens and comments; a block comment's lines may be
/// indented differently.
fn same_tokens(a: &str, b: &str) -> bool {
    let tokens = |text: &str| -> Option<Vec<(devforge_syntax::SyntaxKind, String)>> {
        let parse = devforge_java_parser::parse(text);
        if !parse.errors.is_empty() {
            return None;
        }
        let tokens = parse
            .syntax()
            .descendants_with_tokens()
            .filter_map(devforge_syntax::NodeOrToken::into_token)
            .filter(|token| token.kind() != WHITESPACE)
            .map(|token| {
                let source = token.text();
                let normal = if matches!(token.kind(), BLOCK_COMMENT | DOC_COMMENT) {
                    source.lines().map(str::trim).collect::<Vec<_>>().join("\n")
                } else {
                    source.trim_end().to_string()
                };
                (token.kind(), normal)
            })
            .collect();
        Some(tokens)
    };
    matches!((tokens(a), tokens(b)), (Some(a), Some(b)) if a == b)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
