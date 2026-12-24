//! Where the programs that run can be reached: the addresses they write that they listen on.
//!
//! A run configuration type whose programs serve HTTP says how they tell so
//! (`addresses = ["listening on port (?P<port>\\d+)"]`, see [`crate::run_configurations`]):
//! patterns looked for in each line of their output, with the named groups `port` and, when
//! the line has them, `scheme` (`http` when left out) and `path`. An execution's summary lists
//! what was found as `addresses`, in the order it was written, for the page to open and for
//! plugins to call.

use std::collections::HashMap;

use regex::Regex;

/// The most addresses one program is said to have.
const MAX_ADDRESSES: usize = 10;
/// Longer lines are not looked at.
const LONGEST_LINE: usize = 4096;

/// Compiles `pattern`, which must name a `port`; else says why not.
pub fn compile(pattern: &str) -> Result<Regex, String> {
    let regex = Regex::new(pattern).map_err(|e| e.to_string())?;
    if regex.capture_names().flatten().any(|name| name == "port") {
        Ok(regex)
    } else {
        Err("an address pattern needs a group named port".into())
    }
}

/// Finds the addresses in a program's output.
#[derive(Debug, Default)]
pub struct Addresses {
    patterns: Vec<Regex>,
    /// The line each stream has begun.
    lines: HashMap<&'static str, String>,
    found: Vec<String>,
}

impl Addresses {
    pub fn new(patterns: Vec<Regex>) -> Self {
        Self {
            patterns,
            ..Self::default()
        }
    }

    /// The addresses found so far.
    pub fn found(&self) -> &[String] {
        &self.found
    }

    /// Takes more output of `stream`; whether it told a new address.
    pub fn push(&mut self, stream: &'static str, text: &str) -> bool {
        if self.patterns.is_empty() {
            return false;
        }
        let mut line = self.lines.remove(stream).unwrap_or_default();
        let before = self.found.len();
        for piece in text.split_inclusive('\n') {
            // One byte more than is looked at tells a line that is too long.
            let room = (LONGEST_LINE + 1).saturating_sub(line.len());
            line.push_str(&piece[..piece.floor_char_boundary(room)]);
            if piece.ends_with('\n') {
                self.look(&line);
                line.clear();
            }
        }
        self.lines.insert(stream, line);
        self.found.len() > before
    }

    fn look(&mut self, line: &str) {
        if line.len() > LONGEST_LINE || self.found.len() >= MAX_ADDRESSES {
            return;
        }
        let Some(groups) = self.patterns.iter().find_map(|p| p.captures(line)) else {
            return;
        };
        let group = |name: &str| groups.name(name).map_or("", |m| m.as_str());
        let Some(port) = group("port").parse::<u16>().ok().filter(|port| *port > 0) else {
            return;
        };
        let scheme = if group("scheme").eq_ignore_ascii_case("https") {
            "https"
        } else {
            "http"
        };
        let path = group("path").trim_matches('/');
        let address = if path.is_empty() {
            format!("{scheme}://localhost:{port}")
        } else {
            format!("{scheme}://localhost:{port}/{path}")
        };
        if !self.found.contains(&address) {
            self.found.push(address);
        }
    }
}

#[cfg(test)]
#[path = "run_addresses_test.rs"]
mod tests;
