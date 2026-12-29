//! Lines of code, of comments and blank ones, by language and folder.

use std::collections::BTreeMap;
use std::ops::AddAssign;
use std::path::Path;

use serde::Serialize;

/// How a language writes comments and texts.
struct Syntax {
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    /// What starts and ends a text on one line.
    quotes: &'static [char],
    /// What starts and ends a text over several lines.
    long: &'static [&'static str],
}

const C: Syntax = Syntax {
    line: &["//"],
    block: &[("/*", "*/")],
    quotes: &['"', '\''],
    long: &[],
};
const JVM: Syntax = Syntax {
    long: &["\"\"\""],
    ..C
};
const SCRIPT: Syntax = Syntax { long: &["`"], ..C };
/// `'` also starts a lifetime.
const RUST: Syntax = Syntax {
    quotes: &['"'],
    ..C
};
const PHP: Syntax = Syntax {
    line: &["//", "#"],
    ..C
};
const HASH: Syntax = Syntax {
    line: &["#"],
    block: &[],
    quotes: &['"', '\''],
    long: &[],
};
const PYTHON: Syntax = Syntax {
    long: &["\"\"\"", "'''"],
    ..HASH
};
const RUBY: Syntax = Syntax {
    block: &[("=begin", "=end")],
    ..HASH
};
const SQL: Syntax = Syntax { line: &["--"], ..C };
const LUA: Syntax = Syntax {
    line: &["--"],
    block: &[("--[[", "]]")],
    quotes: &['"', '\''],
    long: &[],
};
const CSS: Syntax = Syntax { line: &[], ..C };
const MARKUP: Syntax = Syntax {
    line: &[],
    block: &[("<!--", "-->")],
    quotes: &[],
    long: &[],
};
const PLAIN: Syntax = Syntax {
    line: &[],
    block: &[],
    quotes: &[],
    long: &[],
};

type Language = (&'static str, &'static [&'static str], &'static Syntax);

const LANGUAGES: &[Language] = &[
    ("Java", &["java"], &JVM),
    ("Kotlin", &["kt", "kts"], &JVM),
    ("Scala", &["scala", "sc"], &JVM),
    ("Groovy", &["groovy", "gradle"], &JVM),
    ("JavaScript", &["js", "mjs", "cjs", "jsx"], &SCRIPT),
    ("TypeScript", &["ts", "mts", "cts", "tsx"], &SCRIPT),
    ("Python", &["py", "pyi"], &PYTHON),
    ("Go", &["go"], &SCRIPT),
    ("Rust", &["rs"], &RUST),
    ("C", &["c", "h"], &C),
    ("C++", &["cc", "cpp", "cxx", "hh", "hpp", "hxx"], &C),
    ("C#", &["cs"], &JVM),
    ("Swift", &["swift"], &JVM),
    ("Dart", &["dart"], &PYTHON_LIKE_C),
    ("PHP", &["php"], &PHP),
    ("Ruby", &["rb", "rake"], &RUBY),
    ("Lua", &["lua"], &LUA),
    ("Shell", &["sh", "bash", "zsh"], &HASH),
    ("SQL", &["sql"], &SQL),
    ("HTML", &["html", "htm"], &MARKUP),
    ("Vue", &["vue"], &MARKUP),
    ("XML", &["xml", "xsd", "xsl", "xslt", "fxml"], &MARKUP),
    ("CSS", &["css"], &CSS),
    ("SCSS", &["scss", "less"], &C),
    ("Protocol Buffers", &["proto"], &C),
    ("GraphQL", &["graphql", "gql"], &HASH),
    ("Dockerfile", &["dockerfile"], &HASH),
    ("Makefile", &["makefile", "gnumakefile", "mk"], &HASH),
    ("YAML", &["yaml", "yml"], &HASH),
    ("TOML", &["toml"], &HASH),
    ("Properties", &["properties"], &HASH),
    ("JSON", &["json"], &PLAIN),
    ("Markdown", &["md", "markdown"], &PLAIN),
];
const PYTHON_LIKE_C: Syntax = Syntax {
    long: &["\"\"\"", "'''"],
    ..C
};

/// Written by tools, not by people.
const GENERATED: &[&str] = &["package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml"];

fn language(name: &str) -> Option<&'static Language> {
    let name = name.to_ascii_lowercase();
    if GENERATED.contains(&name.as_str()) || name.ends_with(".min.js") || name.ends_with(".min.css")
    {
        return None;
    }
    // A name without a dot is its own ending: `Makefile`.
    let ending = name.rsplit('.').next()?;
    LANGUAGES
        .iter()
        .find(|(_, endings, _)| endings.contains(&ending))
}

/// Whether lines of the file called `name` are counted.
pub fn is_counted(name: &str) -> bool {
    language(name).is_some()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Count {
    pub files: usize,
    pub code: usize,
    pub comments: usize,
    pub blank: usize,
}

impl AddAssign for Count {
    fn add_assign(&mut self, other: Self) {
        self.files += other.files;
        self.code += other.code;
        self.comments += other.comments;
        self.blank += other.blank;
    }
}

/// The lines of `text`, as `syntax` reads them. A line with code and a comment is one of code.
fn count(text: &str, syntax: &Syntax) -> Count {
    let mut counted = Count {
        files: 1,
        ..Count::default()
    };
    // What ends the comment, or the text, the line begins in.
    let mut comment: Option<&str> = None;
    let mut long: Option<&str> = None;
    for line in text.lines() {
        if line.trim().is_empty() {
            counted.blank += 1;
            continue;
        }
        let (mut code, mut noted) = (long.is_some(), false);
        let mut rest = line;
        while let Some(next) = rest.chars().next() {
            if let Some(end) = comment {
                noted = true;
                let Some(at) = rest.find(end) else { break };
                rest = &rest[at + end.len()..];
                comment = None;
            } else if let Some(end) = long {
                code = true;
                let Some(at) = rest.find(end) else { break };
                rest = &rest[at + end.len()..];
                long = None;
            } else if let Some((start, end)) = syntax
                .block
                .iter()
                .find(|(start, _)| rest.starts_with(start))
            {
                rest = &rest[start.len()..];
                noted = true;
                comment = Some(end);
            } else if syntax.line.iter().any(|start| rest.starts_with(start)) {
                noted = true;
                break;
            } else if let Some(mark) = syntax.long.iter().find(|mark| rest.starts_with(**mark)) {
                rest = &rest[mark.len()..];
                code = true;
                long = Some(mark);
            } else if syntax.quotes.contains(&next) {
                code = true;
                rest = after_text(&rest[1..], next);
            } else {
                code |= !next.is_whitespace();
                rest = &rest[next.len_utf8()..];
            }
        }
        if code || !noted {
            counted.code += 1;
        } else {
            counted.comments += 1;
        }
    }
    counted
}

/// What follows the text `rest` begins in, which `quote` ends; nothing when the line does.
fn after_text(rest: &str, quote: char) -> &str {
    let mut escaped = false;
    for (at, c) in rest.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return &rest[at + c.len_utf8()..];
        }
    }
    ""
}

/// The language of the file called `name` and the lines of its `text`.
pub fn of_file(name: &str, text: &str) -> Option<(&'static str, Count)> {
    let (language, _, syntax) = language(name)?;
    Some((language, count(text, syntax)))
}

/// Counts of one folder: all of it, by language, and by what is in it.
#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub total: Count,
    pub languages: Vec<Named>,
    /// The folders right in it; its own files are not among them.
    pub folders: Vec<Named>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Named {
    pub name: String,
    #[serde(flatten)]
    pub count: Count,
}

/// Those with the most code first.
fn sorted(counts: BTreeMap<String, Count>) -> Vec<Named> {
    let mut named: Vec<Named> = counts
        .into_iter()
        .map(|(name, count)| Named { name, count })
        .collect();
    named.sort_by_key(|one| std::cmp::Reverse(one.count.code));
    named
}

/// The report on `folder` from the counts of `files` in it.
pub fn report<'a>(
    folder: &Path,
    files: impl Iterator<Item = (&'a Path, &'static str, Count)>,
) -> Report {
    let mut report = Report::default();
    let (mut languages, mut folders) = (
        BTreeMap::<String, Count>::new(),
        BTreeMap::<String, Count>::new(),
    );
    for (path, language, count) in files {
        let Ok(inside) = path.strip_prefix(folder) else {
            continue;
        };
        report.total += count;
        *languages.entry(language.to_string()).or_default() += count;
        let mut parts = inside.components();
        if let (Some(first), Some(_)) = (parts.next(), parts.next()) {
            *folders
                .entry(first.as_os_str().to_string_lossy().into_owned())
                .or_default() += count;
        }
    }
    report.languages = sorted(languages);
    report.folders = sorted(folders);
    report
}

#[cfg(test)]
#[path = "lines_test.rs"]
mod tests;
