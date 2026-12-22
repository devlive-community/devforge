//! A terminal's output as plain text: what a reader would see of it line by line, without the
//! sequences that color it and move the cursor.

/// The last `most` lines of `output` that say something, or fewer.
pub fn last_lines(output: &str, most: usize) -> String {
    let text = plain(output);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |last| last + 1);
    let start = end.saturating_sub(most);
    lines[start..end].join("\n")
}

/// `output` without escape sequences; a line written again after a carriage return shows as it
/// was written last, and a backspace takes the character before it.
pub fn plain(output: &str) -> String {
    let mut done = String::with_capacity(output.len());
    let mut line = String::new();
    let mut again = false;
    let mut chars = output.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => skip_sequence(&mut chars),
            '\n' => {
                done.push_str(&line);
                done.push('\n');
                line.clear();
                again = false;
            }
            '\r' => again = true,
            '\u{8}' => {
                line.pop();
            }
            c if c.is_control() && c != '\t' => {}
            c => {
                if again {
                    line.clear();
                    again = false;
                }
                line.push(c);
            }
        }
    }
    done.push_str(&line);
    done
}

/// Reads past the sequence an escape character began.
fn skip_sequence(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        // Up to its final byte.
        Some('[') => {
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    break;
                }
            }
        }
        // A string (a title, a link) up to a bell or `ESC \`.
        Some(']' | 'P' | '_' | '^' | 'X') => {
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
        Some('(' | ')' | '*' | '+' | '#' | '%') => {
            chars.next();
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "plain_test.rs"]
mod tests;
