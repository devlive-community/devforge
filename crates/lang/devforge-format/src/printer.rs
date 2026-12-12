//! Laying a document out within a width.
//!
//! The printer walks the document with an explicit stack, so a deep document needs no deep
//! call stack. At each group it measures whether the group, and what follows it up to the next
//! possible line break, fits in what is left of the line: if so the group stays flat, else it
//! breaks and the groups inside decide again.

use std::collections::HashMap;

use crate::doc::{Doc, GroupId, Line};

/// How broken lines are indented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentStyle {
    /// This many spaces a level.
    Spaces(u8),
    /// A tab a level, counted as this many columns when measuring.
    Tabs(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrintOptions {
    /// The columns a line should keep within.
    pub width: u32,
    pub indent: IndentStyle,
    pub line_ending: LineEnding,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            width: 120,
            indent: IndentStyle::Spaces(4),
            line_ending: LineEnding::Lf,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Flat,
    Break,
}

/// One step of indentation.
#[derive(Debug, Clone, Copy)]
enum Step {
    Level,
    Spaces(u16),
}

/// The indentations met so far, each a step deeper than another one: a line break writes the
/// steps from the outermost in. Kept as links, so a deep document costs no more than its text.
struct Indents {
    /// The indentation each one deepens, its step and its width; the first is none.
    list: Vec<(usize, Step, u32)>,
    style: IndentStyle,
}

impl Indents {
    fn new(style: IndentStyle) -> Self {
        Self {
            list: vec![(0, Step::Spaces(0), 0)],
            style,
        }
    }

    fn deeper(&mut self, from: usize, step: Step) -> usize {
        let width = self.list[from].2
            + match (step, self.style) {
                (Step::Level, IndentStyle::Spaces(n) | IndentStyle::Tabs(n)) => u32::from(n),
                (Step::Spaces(n), _) => u32::from(n),
            };
        self.list.push((from, step, width));
        self.list.len() - 1
    }

    fn width(&self, at: usize) -> u32 {
        self.list[at].2
    }

    /// Writes the indentation `at` to `out`.
    fn write(&self, at: usize, out: &mut String) {
        let mut steps = Vec::new();
        let mut at = at;
        while at != 0 {
            let (parent, step, _) = self.list[at];
            steps.push(step);
            at = parent;
        }
        for step in steps.into_iter().rev() {
            match (step, self.style) {
                (Step::Level, IndentStyle::Spaces(n)) => {
                    out.extend(std::iter::repeat_n(' ', usize::from(n)));
                }
                (Step::Level, IndentStyle::Tabs(_)) => out.push('\t'),
                (Step::Spaces(n), _) => out.extend(std::iter::repeat_n(' ', usize::from(n))),
            }
        }
    }
}

/// One step still to print: a document, with the indentation and mode it is printed in.
type Command<'d> = (usize, Mode, &'d Doc);

/// The columns `text` takes.
fn width(text: &str) -> u32 {
    u32::try_from(text.chars().count()).unwrap_or(u32::MAX)
}

/// `doc` laid out by `options`.
pub fn print(doc: &Doc, options: &PrintOptions) -> String {
    let mut out = String::new();
    let mut indents = Indents::new(options.indent);
    let mut column: u32 = 0;
    let mut modes: HashMap<GroupId, Mode> = HashMap::new();
    let mut suffixes: Vec<Command<'_>> = Vec::new();
    let mut commands: Vec<Command<'_>> = vec![(0, Mode::Break, doc)];
    let newline = options.line_ending.as_str();

    while let Some((indent, mode, doc)) = commands.pop() {
        match doc {
            Doc::Nil => {}
            Doc::Text(text) => {
                out.push_str(text);
                column += width(text);
            }
            Doc::Literal(text) => {
                out.push_str(text);
                column = match text.rfind('\n') {
                    Some(at) => width(&text[at + 1..]),
                    None => column + width(text),
                };
            }
            Doc::Concat(parts, _) => {
                commands.extend(parts.iter().rev().map(|part| (indent, mode, part)));
            }
            Doc::Indent(inner, _) => {
                let deeper = indents.deeper(indent, Step::Level);
                commands.push((deeper, mode, inner));
            }
            Doc::Align(spaces, inner, _) => {
                let aligned = indents.deeper(indent, Step::Spaces(*spaces));
                commands.push((aligned, mode, inner));
            }
            Doc::Group(inner, id, breaks) => {
                let chosen = if breaks.0 {
                    Mode::Break
                } else if mode == Mode::Flat {
                    Mode::Flat
                } else {
                    let left = i64::from(options.width) - i64::from(column);
                    if fits((indent, Mode::Flat, inner), &commands, left, &modes) {
                        Mode::Flat
                    } else {
                        Mode::Break
                    }
                };
                if let Some(id) = id {
                    modes.insert(*id, chosen);
                }
                commands.push((indent, chosen, inner));
            }
            Doc::IfBreak {
                broken,
                flat,
                group,
            } => {
                let decided = group.and_then(|id| modes.get(&id).copied()).unwrap_or(mode);
                let chosen = if decided == Mode::Break { broken } else { flat };
                commands.push((indent, mode, chosen));
            }
            Doc::LineSuffix(inner) => suffixes.push((indent, mode, inner)),
            Doc::Line(kind) => {
                let breaks = matches!(kind, Line::Hard | Line::Blank) || mode == Mode::Break;
                if !breaks {
                    if *kind == Line::Normal {
                        out.push(' ');
                        column += 1;
                    }
                    continue;
                }
                if !suffixes.is_empty() {
                    // The trailing comments go first, then the line breaks.
                    commands.push((indent, mode, doc));
                    commands.extend(suffixes.drain(..).rev());
                    continue;
                }
                trim_end(&mut out);
                out.push_str(newline);
                if *kind == Line::Blank {
                    out.push_str(newline);
                }
                indents.write(indent, &mut out);
                column = indents.width(indent);
            }
        }
        if commands.is_empty() && !suffixes.is_empty() {
            commands.extend(suffixes.drain(..).rev());
        }
    }
    trim_end(&mut out);
    out
}

/// Takes the spaces and tabs off the end of the last line.
fn trim_end(out: &mut String) {
    let kept = out.trim_end_matches([' ', '\t']).len();
    out.truncate(kept);
}

/// Whether `next` and then the commands still to print, up to their first line break, fit in
/// `left` columns.
fn fits(
    next: Command<'_>,
    rest: &[Command<'_>],
    mut left: i64,
    modes: &HashMap<GroupId, Mode>,
) -> bool {
    let mut stack: Vec<(Mode, &Doc)> = vec![(next.1, next.2)];
    let mut rest = rest.iter().rev();
    loop {
        if left < 0 {
            return false;
        }
        let Some((mode, doc)) = stack.pop().or_else(|| rest.next().map(|c| (c.1, c.2))) else {
            return true;
        };
        match doc {
            Doc::Nil | Doc::LineSuffix(_) => {}
            Doc::Text(text) => left -= i64::from(width(text)),
            Doc::Literal(text) => match text.find('\n') {
                Some(at) => return left >= i64::from(width(&text[..at])),
                None => left -= i64::from(width(text)),
            },
            Doc::Concat(parts, _) => stack.extend(parts.iter().rev().map(|part| (mode, part))),
            Doc::Indent(inner, _) | Doc::Align(_, inner, _) => stack.push((mode, inner)),
            Doc::Group(inner, _, breaks) => {
                stack.push((if breaks.0 { Mode::Break } else { mode }, inner));
            }
            Doc::IfBreak {
                broken,
                flat,
                group,
            } => {
                let decided = group.and_then(|id| modes.get(&id).copied()).unwrap_or(mode);
                stack.push((mode, if decided == Mode::Break { broken } else { flat }));
            }
            Doc::Line(kind) => {
                if mode == Mode::Break || matches!(kind, Line::Hard | Line::Blank) {
                    return left >= 0;
                }
                if *kind == Line::Normal {
                    left -= 1;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "printer_test.rs"]
mod tests;
