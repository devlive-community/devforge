//! The Ruby version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, first_line, pin, range, read, tool_versions};

pub fn wanted(project: &Path) -> Option<Wanted> {
    const PIN: &str = ".ruby-version";
    const GEMS: &str = "Gemfile";
    let gems = || {
        // Bundler takes no other than this.
        let text = read(project, GEMS)?;
        let mut lines = text.lines().map(str::trim);
        let version = lines.find_map(|line| {
            let rest = line.strip_prefix("ruby")?.trim_start_matches(['(', ' ']);
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest[1..].split(quote).next()
        });
        range(GEMS, version?)
    };
    let pinned = || {
        let text = read(project, PIN)?;
        let version = first_line(&text)?;
        pin(PIN, version.strip_prefix("ruby-").unwrap_or(version), 2)
    };
    gems()
        .or_else(pinned)
        .or_else(|| tool_versions(project, &["ruby"], 2))
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
