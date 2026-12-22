//! A terminal's output as plain text: what a reader would see of it line by line, without the
//! sequences that color it and move the cursor.

/// The last `most` lines of `output`, of a terminal `columns` wide, that say something.
pub fn last_lines(output: &str, columns: usize, most: usize) -> String {
    let text = plain(output, columns);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |last| last + 1);
    let start = end.saturating_sub(most);
    lines[start..end].join("\n")
}

/// A line being written, and where the cursor is in it. One longer than the terminal is wide
/// goes on in further rows, which the cursor does not leave by moving sideways.
struct Line {
    columns: usize,
    chars: Vec<char>,
    /// Where the row of the cursor starts.
    row: usize,
    at: usize,
}

impl Line {
    fn new(columns: usize) -> Self {
        Self {
            columns: columns.max(1),
            chars: Vec::new(),
            row: 0,
            at: 0,
        }
    }

    fn put(&mut self, c: char) {
        if self.at == self.row + self.columns {
            self.row = self.at;
        }
        if self.chars.len() <= self.at {
            self.chars.resize(self.at + 1, ' ');
        }
        self.chars[self.at] = c;
        self.at += 1;
    }

    /// `ESC [ given last`: moving within the row and erasing in it; the rest changes no text.
    fn control(&mut self, given: &str, last: char) {
        let count = given.parse::<usize>().unwrap_or(0);
        let end = self.row + self.columns - 1;
        match last {
            'C' => self.at = self.at.saturating_add(count.max(1)).min(end),
            'D' => self.at = self.at.saturating_sub(count.max(1)).max(self.row),
            'G' => self.at = self.row.saturating_add(count.max(1) - 1).min(end),
            'K' | 'J' if count == 0 => self.chars.truncate(self.at),
            'P' if self.at < self.chars.len() => {
                let end = self.at.saturating_add(count.max(1)).min(self.chars.len());
                self.chars.drain(self.at..end);
            }
            _ => {}
        }
    }
}

/// `output` without escape sequences, each line as it was last written.
pub fn plain(output: &str, columns: usize) -> String {
    let mut done = String::with_capacity(output.len());
    let mut line = Line::new(columns);
    let mut chars = output.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if let Some((given, last)) = sequence(&mut chars) {
                    line.control(&given, last);
                }
            }
            '\n' => {
                done.extend(std::mem::replace(&mut line, Line::new(columns)).chars);
                done.push('\n');
            }
            '\r' => line.at = line.row,
            '\u{8}' => line.control("1", 'D'),
            c if c.is_control() && c != '\t' => {}
            c => line.put(c),
        }
    }
    done.extend(line.chars);
    done
}

/// Reads the sequence an escape character began; what a `[` one was given and its last
/// character, none for others.
fn sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<(String, char)> {
    match chars.next()? {
        '[' => {
            let mut given = String::new();
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    return Some((given, c));
                }
                given.push(c);
            }
        }
        // A string (a title, a link) up to a bell or `ESC \`.
        ']' | 'P' | '_' | '^' | 'X' => {
            while let Some(c) = chars.next() {
                if c == '\u{7}' {
                    break;
                }
                if c == '\u{1b}' {
                    chars.next_if_eq(&'\\');
                    break;
                }
            }
        }
        // A character set: one more character.
        '(' | ')' | '*' | '+' | '#' | '%' => {
            chars.next();
        }
        _ => {}
    }
    None
}

#[cfg(test)]
#[path = "plain_test.rs"]
mod tests;
