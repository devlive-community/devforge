//! What names in a Dockerfile stand for: build stages and variables.

use crate::parse::{Dockerfile, Instruction, Span};

/// What a name stands for, by where it is declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A stage, by its number.
    Stage(usize),
    /// A variable, by its name where `ARG` or `ENV` declares it.
    Variable(Span),
}

/// The variables `instruction` declares.
pub fn declares(text: &str, instruction: &Instruction) -> Vec<Span> {
    let (name, _, words) = instruction.work(text);
    let named = |word: &Span| {
        let len = word.of(text).find('=').unwrap_or(word.end - word.start);
        Span {
            start: word.start,
            end: word.start + len,
        }
    };
    let words = match name.as_str() {
        // `ENV NAME value` declares one.
        "ENV" if words.first().is_some_and(|w| !w.of(text).contains('=')) => &words[..1],
        "ARG" | "ENV" => words,
        _ => &[],
    };
    words.iter().map(named).collect()
}

/// The names of the variables `$NAME` and `${NAME…}` in `span` stand for.
pub fn uses(text: &str, span: Span) -> Vec<Span> {
    let mut found = Vec::new();
    let code = span.of(text);
    let mut from = 0;
    while let Some(dollar) = code[from..].find('$').map(|n| from + n) {
        from = dollar + 1;
        if code[..dollar].ends_with('\\') {
            continue;
        }
        if code[from..].starts_with('{') {
            from += 1;
        }
        let len = code[from..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(code.len() - from);
        if len > 0 && !code[from..].starts_with(|c: char| c.is_ascii_digit()) {
            found.push(Span {
                start: span.start + from,
                end: span.start + from + len,
            });
        }
        from += len;
    }
    found
}

/// Where `instruction` names a stage or an image it takes files from or starts with.
pub fn sources(text: &str, instruction: &Instruction) -> Vec<Span> {
    let (name, _, words) = instruction.work(text);
    match name.as_str() {
        "FROM" => words
            .iter()
            .find(|word| !word.of(text).starts_with("--"))
            .copied()
            .into_iter()
            .collect(),
        "COPY" | "ADD" | "RUN" => words
            .iter()
            .take_while(|word| word.of(text).starts_with("--"))
            .filter_map(|word| {
                let flag = word.of(text);
                let start = if flag.starts_with("--from=") {
                    "--from=".len()
                } else if flag.starts_with("--mount=") {
                    flag.find(",from=")? + ",from=".len()
                } else {
                    return None;
                };
                let len = flag[start..].find(',').unwrap_or(flag.len() - start);
                Some(Span {
                    start: word.start + start,
                    end: word.start + start + len,
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The stage called `name` before the stage `before`.
fn stage(text: &str, file: &Dockerfile, name: &str, before: usize) -> Option<usize> {
    file.stages[..before].iter().rposition(|stage| {
        stage
            .name
            .is_some_and(|n| n.of(text).eq_ignore_ascii_case(name))
    })
}

/// The variable `name` as the instruction `at` sees it: the last one its stage declares before
/// it. An `ARG` in a stage that gives no value brings in the one before the first stage.
fn variable(text: &str, file: &Dockerfile, name: &str, at: usize) -> Option<Span> {
    let declared = |wanted: Option<usize>| {
        file.instructions[..at]
            .iter()
            .rev()
            .filter(move |i| i.stage == wanted)
            .find_map(|i| {
                let mut declared = declares(text, i).into_iter();
                Some((i, declared.find(|d| d.of(text) == name)?))
            })
    };
    let here = file.instructions[at].stage;
    // What a FROM says is read before its stage starts.
    let here = here.filter(|_| file.instructions[at].name != "FROM");
    let global = || declared(None).map(|(_, span)| span);
    match declared(here) {
        Some((i, span)) if here.is_some() && i.work(text).0 == "ARG" => {
            let valued = text[span.end..].starts_with('=');
            Some(global().filter(|_| !valued).unwrap_or(span))
        }
        Some((_, span)) => Some(span),
        None => None,
    }
}

/// Every name in the file that stands for something, with what.
pub fn all(text: &str, file: &Dockerfile) -> Vec<(Span, Target)> {
    let mut found = Vec::new();
    for (number, stage) in file.stages.iter().enumerate() {
        found.extend(stage.name.map(|name| (name, Target::Stage(number))));
    }
    for (at, instruction) in file.instructions.iter().enumerate() {
        for name in declares(text, instruction) {
            let brings_in = instruction.stage.is_some()
                && instruction.work(text).0 == "ARG"
                && !text[name.end..].starts_with('=');
            let global = file.instructions[..at]
                .iter()
                .rev()
                .filter(|i| brings_in && i.stage.is_none())
                .flat_map(|i| declares(text, i))
                .find(|d| d.of(text) == name.of(text));
            found.push((name, Target::Variable(global.unwrap_or(name))));
        }
        for name in sources(text, instruction) {
            let before = instruction.stage.unwrap_or(0);
            if let Some(stage) = stage(text, file, name.of(text), before) {
                found.push((name, Target::Stage(stage)));
            }
        }
        for word in &instruction.words {
            for name in uses(text, *word) {
                if let Some(declared) = variable(text, file, name.of(text), at) {
                    found.push((name, Target::Variable(declared)));
                }
            }
        }
    }
    found.sort_by_key(|(span, _)| *span);
    found
}

/// The variables the instruction `at` can use, each once, the nearest first.
pub fn visible(text: &str, file: &Dockerfile, at: usize) -> Vec<Span> {
    let Some(instruction) = file.instructions.get(at) else {
        return Vec::new();
    };
    let stage = instruction.stage.filter(|_| instruction.name != "FROM");
    let mut found: Vec<Span> = Vec::new();
    for other in file.instructions[..at].iter().rev() {
        if other.stage != stage {
            continue;
        }
        for name in declares(text, other) {
            if !found.iter().any(|f| f.of(text) == name.of(text)) {
                found.push(name);
            }
        }
    }
    found
}
