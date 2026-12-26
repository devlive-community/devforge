//! Javadoc as Markdown for hovers: a doc comment's description, its inline tags made into
//! code and text, and its block tags (`@param`, `@return`, `@throws`, `@see`, `@since`,
//! `@deprecated`…) made into sections.
//!
//! The description stays HTML, as Javadoc writes it: the editor's Markdown passes HTML
//! through. Each line is moved to the left margin, so text indented in the comment is not
//! read as a Markdown code block (`<pre>` keeps its own lines).

/// What a doc comment says of a declaration, for programs that describe it elsewhere.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Described {
    pub text: String,
    /// What `@param` says of each parameter.
    pub parameters: Vec<(String, String)>,
    pub returns: String,
}

/// The HTML of a comment as plain text: code in backticks, paragraphs apart, other tags gone.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name: String = rest[1..]
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let end = rest.find('>').filter(|_| !name.is_empty());
        let Some(end) = end else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "code" => out.push('`'),
            "p" | "br" | "li" | "ul" | "ol" | "pre" if !out.ends_with('\n') => out.push('\n'),
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    let text = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");
    let kept: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    kept.join("\n")
}

/// Doc comment `comment` with its description, parameters and result apart.
pub fn described(comment: &str) -> Described {
    let (description, tags) = split_tags(&lines(comment));
    let mut found = Described {
        text: plain(&inline(description.trim())),
        ..Described::default()
    };
    for (tag, text) in tags {
        match tag.as_str() {
            "param" => {
                let (name, rest) = first_word(&text);
                let rest = plain(&inline(rest));
                found.parameters.push((name.to_string(), rest));
            }
            "return" => found.returns = plain(&inline(&text)),
            _ => {}
        }
    }
    found
}

/// The Markdown of doc comment `comment` (`/** … */`); empty when it says nothing.
pub fn to_markdown(comment: &str) -> String {
    let body = lines(comment);
    let (description, tags) = split_tags(&body);
    let mut out = String::new();
    let description = inline(description.trim()).trim().to_string();
    if !description.is_empty() {
        out.push_str(&description);
    }
    let mut sections: Vec<(&str, Vec<String>)> = Vec::new();
    for (tag, text) in tags {
        let text = text.trim();
        let (title, entry) = match tag.as_str() {
            "param" => {
                let (name, rest) = first_word(text);
                let name = name
                    .strip_prefix('<')
                    .and_then(|n| n.strip_suffix('>'))
                    .map_or_else(|| name.to_string(), |n| format!("<{n}>"));
                ("Parameters", entry(&name, rest))
            }
            "return" => ("Returns", inline(text).trim().to_string()),
            "throws" | "exception" => {
                let (name, rest) = first_word(text);
                ("Throws", entry(name, rest))
            }
            "see" => ("See Also", see(text)),
            "since" => ("Since", inline(text)),
            "deprecated" => ("Deprecated", inline(text)),
            "author" => ("Author", inline(text)),
            "version" => ("Version", inline(text)),
            "apiNote" => ("API Note", inline(text)),
            "implSpec" => ("Implementation Requirements", inline(text)),
            "implNote" => ("Implementation Note", inline(text)),
            _ => continue,
        };
        match sections.iter_mut().find(|(t, _)| *t == title) {
            Some((_, entries)) => entries.push(entry),
            None => sections.push((title, vec![entry])),
        }
    }
    for (title, entries) in sections {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("**{title}:**"));
        if entries.len() == 1 && !matches!(title, "Parameters" | "Throws") {
            out.push(' ');
            out.push_str(&entries[0]);
        } else {
            for entry in entries {
                out.push_str("\n- ");
                out.push_str(&entry);
            }
        }
    }
    out
}

/// The comment's lines without `/**`, `*/` and the leading `*`s, moved to the left margin
/// outside `<pre>` and `{@snippet}`.
fn lines(comment: &str) -> Vec<String> {
    let inner = comment
        .trim()
        .strip_prefix("/**")
        .unwrap_or(comment)
        .strip_suffix("*/")
        .unwrap_or_else(|| comment.trim().strip_prefix("/**").unwrap_or(comment));
    let mut pre = false;
    // The braces a `{@snippet` has open.
    let mut snippet = 0i32;
    inner
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix('*').unwrap_or(line);
            // One space after the `*` is the comment's, the rest the text's.
            let line = line.strip_prefix(' ').unwrap_or(line);
            let kept = if pre || snippet > 0 {
                line.to_string()
            } else {
                line.trim_start().to_string()
            };
            if snippet > 0 {
                snippet += braces(&kept);
            } else if let Some(at) = kept.find("{@snippet") {
                snippet = braces(&kept[at..]);
            }
            let lower = kept.to_ascii_lowercase();
            if lower.contains("<pre") {
                pre = true;
            }
            if lower.contains("</pre") {
                pre = false;
            }
            kept.trim_end().to_string()
        })
        .collect()
}

/// The description, and each block tag with its text, in order. A line starting with `@`
/// starts a block tag, unless inside `{…}` or `<pre>`.
fn split_tags(lines: &[String]) -> (String, Vec<(String, String)>) {
    let mut description = String::new();
    let mut tags: Vec<(String, String)> = Vec::new();
    let mut depth = 0i32;
    let mut pre = false;
    for line in lines {
        let starts_tag = depth == 0 && !pre && line.starts_with('@');
        if starts_tag {
            let (tag, rest) = first_word(&line[1..]);
            tags.push((tag.to_string(), rest.to_string()));
        } else {
            let into = match tags.last_mut() {
                Some((_, text)) => text,
                None => &mut description,
            };
            into.push('\n');
            into.push_str(line);
        }
        depth += braces(line);
        let lower = line.to_ascii_lowercase();
        if lower.contains("<pre") {
            pre = true;
        }
        if lower.contains("</pre") {
            pre = false;
        }
    }
    (description, tags)
}

/// How much `line` opens `{` more than it closes.
fn braces(line: &str) -> i32 {
    line.chars().fold(0, |depth, c| match c {
        '{' => depth + 1,
        '}' => depth - 1,
        _ => depth,
    })
}

/// The first word of `text` and the rest, trimmed.
fn first_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    match text.find(char::is_whitespace) {
        Some(at) => (&text[..at], text[at..].trim_start()),
        None => (text, ""),
    }
}

/// A named entry: `name` as code, then its text.
fn entry(name: &str, rest: &str) -> String {
    let rest = inline(rest.trim());
    let name = code(name);
    if rest.is_empty() {
        name
    } else {
        format!("{name} – {rest}")
    }
}

/// A `@see`: a quoted string, an HTML link, or a reference with an optional label.
fn see(text: &str) -> String {
    if text.starts_with('"') || text.starts_with('<') {
        return inline(text);
    }
    let (target, label) = first_word(text);
    if label.is_empty() {
        code(&reference(target))
    } else {
        inline(label)
    }
}

/// Text with Javadoc's inline tags replaced: `{@code}` and `{@literal}` made into escaped
/// code and text, links into code (or their label), `{@inheritDoc}` left out.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("{@") {
        out.push_str(&rest[..at]);
        let tag = &rest[at + 2..];
        let Some(end) = closing(tag) else {
            out.push_str(&rest[at..]);
            return out;
        };
        let (name, body) = first_word(&tag[..end]);
        match name {
            "code" => out.push_str(&code(body)),
            "literal" => out.push_str(&escape(body)),
            "link" | "linkplain" => {
                let (target, label) = first_word(body);
                if !label.is_empty() {
                    if name == "link" {
                        out.push_str(&format!("<code>{}</code>", inline(label)));
                    } else {
                        out.push_str(&inline(label));
                    }
                } else {
                    out.push_str(&code(&reference(target)));
                }
            }
            "value" if !body.is_empty() => out.push_str(&code(&reference(body))),
            "inheritDoc" | "value" => {}
            "index" => out.push_str(&inline(first_word(body).0)),
            "summary" => out.push_str(&inline(body)),
            "snippet" => {
                // Attributes, then `:` and the code on the lines after it.
                let code = body.split_once(':').map_or("", |(_, code)| code);
                let code = code.split_once('\n').map_or(code, |(_, rest)| rest);
                out.push_str(&format!(
                    "<pre><code>{}</code></pre>",
                    escape(code.trim_end())
                ));
            }
            _ => out.push_str(&code(body)),
        }
        rest = &tag[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Where the `}` closing an inline tag (whose text starts at `tag`) is, counting nested braces.
fn closing(tag: &str) -> Option<usize> {
    let mut depth = 0;
    for (at, c) in tag.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(at),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// A reference as it reads: `List#add(Object)` as `List.add(Object)`, `#size()` as `size()`.
fn reference(target: &str) -> String {
    match target.split_once('#') {
        Some(("", member)) => member.to_string(),
        Some((class, member)) => format!("{class}.{member}"),
        None => target.to_string(),
    }
}

/// `text` as inline code that keeps `<`, `&` and backticks literal.
fn code(text: &str) -> String {
    format!("<code>{}</code>", escape(text.trim()))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
#[path = "javadoc_test.rs"]
mod tests;
