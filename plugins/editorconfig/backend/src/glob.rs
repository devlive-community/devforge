//! The patterns of sections: `*` (within a folder), `**`, `?`, `[ab]`, `[!ab]`, `{a,b}` and
//! `{1..9}`.

/// Whether the section `pattern` of a file in some folder is about the file at `path`, from that
/// folder on and with `/` between its parts. A pattern without `/` is about files at any depth.
pub fn is_about(pattern: &str, path: &str) -> bool {
    let pattern: Vec<char> = match pattern.strip_prefix('/') {
        Some(rest) => rest.chars().collect(),
        None if pattern.contains('/') => pattern.chars().collect(),
        None => format!("**/{pattern}").chars().collect(),
    };
    let path: Vec<char> = path.chars().collect();
    // Patterns nobody writes could take very long.
    let mut steps = 200_000;
    matches(&pattern, &path, &mut steps)
}

fn matches(pattern: &[char], text: &[char], steps: &mut u32) -> bool {
    *steps = steps.saturating_sub(1);
    if *steps == 0 {
        return false;
    }
    let Some((&first, rest)) = pattern.split_first() else {
        return text.is_empty();
    };
    let one = |steps: &mut u32, fits: &dyn Fn(char) -> bool, rest: &[char]| {
        text.split_first()
            .is_some_and(|(c, left)| fits(*c) && matches(rest, left, steps))
    };
    match first {
        '\\' if !rest.is_empty() => one(steps, &|c| c == rest[0], &rest[1..]),
        '*' if rest.first() == Some(&'*') => {
            let rest = &rest[1..];
            // `**/a` is about `a` beside the rules too.
            if rest.first() == Some(&'/') && matches(&rest[1..], text, steps) {
                return true;
            }
            (0..=text.len()).any(|n| matches(rest, &text[n..], steps))
        }
        '*' => {
            let most = text.iter().take_while(|c| **c != '/').count();
            (0..=most).any(|n| matches(rest, &text[n..], steps))
        }
        '?' => one(steps, &|c| c != '/', rest),
        '[' => match class(rest) {
            Some((not, set, after)) => one(steps, &|c| c != '/' && in_set(set, c) != not, after),
            None => one(steps, &|c| c == '[', rest),
        },
        '{' => match choices(rest) {
            Some((choices, after)) => alternatives(&choices, after, text, steps),
            None => one(steps, &|c| c == '{', rest),
        },
        plain => one(steps, &|c| c == plain, rest),
    }
}

/// What is in `[…]`: whether it is negated, its characters, and what follows.
fn class(rest: &[char]) -> Option<(bool, &[char], &[char])> {
    let end = rest.iter().skip(1).position(|c| *c == ']')? + 1;
    let not = matches!(rest[0], '!' | '^') && end > 1;
    let set = &rest[usize::from(not)..end];
    (!set.contains(&'/')).then_some((not, set, &rest[end + 1..]))
}

fn in_set(set: &[char], c: char) -> bool {
    let mut at = 0;
    while at < set.len() {
        if at + 2 < set.len() && set[at + 1] == '-' {
            if (set[at]..=set[at + 2]).contains(&c) {
                return true;
            }
            at += 3;
        } else {
            if set[at] == c {
                return true;
            }
            at += 1;
        }
    }
    false
}

/// The parts of `{…}` between its commas, and what follows it.
fn choices(rest: &[char]) -> Option<(Vec<&[char]>, &[char])> {
    let (mut depth, mut from, mut found) = (0, 0, Vec::new());
    let mut at = 0;
    while at < rest.len() {
        match rest[at] {
            '\\' => at += 1,
            '{' => depth += 1,
            ',' if depth == 0 => {
                found.push(&rest[from..at]);
                from = at + 1;
            }
            '}' if depth == 0 => {
                found.push(&rest[from..at]);
                return Some((found, &rest[at + 1..]));
            }
            '}' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    None
}

fn alternatives(choices: &[&[char]], after: &[char], text: &[char], steps: &mut u32) -> bool {
    if let [only] = choices {
        if let Some((low, high)) = range(only) {
            // As long a number as there is: `{1..9}` is not about `12`.
            let sign = usize::from(text.first().is_some_and(|c| matches!(c, '-' | '+')));
            let digits = text[sign..].iter().take_while(|c| c.is_ascii_digit());
            let end = sign + digits.count();
            let number = text[..end].iter().collect::<String>().parse::<i64>();
            return number.is_ok_and(|n| (low..=high).contains(&n))
                && matches(after, &text[end..], steps);
        }
        // Braces around one thing mean themselves.
        let whole: Vec<char> = [&['\\', '{'], *only, &['\\', '}'], after].concat();
        return matches(&whole, text, steps);
    }
    choices.iter().any(|choice| {
        let whole = [*choice, after].concat();
        matches(&whole, text, steps)
    })
}

/// The ends of `1..9`.
fn range(part: &[char]) -> Option<(i64, i64)> {
    let text: String = part.iter().collect();
    let (a, b) = text.split_once("..")?;
    let (a, b) = (a.parse::<i64>().ok()?, b.parse::<i64>().ok()?);
    Some((a.min(b), a.max(b)))
}

#[cfg(test)]
#[path = "glob_test.rs"]
mod tests;
