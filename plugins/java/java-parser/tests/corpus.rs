//! Whole files: the corpus here parses without problems and keeps every byte; any cut of it
//! still keeps every byte without a panic. A directory of real sources can be checked too.

use std::path::{Path, PathBuf};

use devforge_java_parser::parse;

/// The `.java` files under `dir`, in a stable order.
fn java_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("readable directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|ext| ext == "java") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn corpus() -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let files = java_files(&dir);
    assert!(!files.is_empty(), "no corpus in {}", dir.display());
    files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("utf-8 source");
            (path, text)
        })
        .collect()
}

/// Where in `text` the byte `offset` is, as `line:column`, both from 1.
fn position(text: &str, offset: usize) -> String {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before.len() - before.rfind('\n').map_or(0, |at| at + 1) + 1;
    format!("{line}:{column}")
}

#[test]
fn the_corpus_parses_without_problems() {
    for (path, text) in corpus() {
        let parse = parse(&text);
        assert_eq!(parse.syntax().text(), text, "{}", path.display());
        let problems: Vec<String> = parse
            .errors
            .iter()
            .map(|error| {
                format!(
                    "{} at {}",
                    error.code,
                    position(&text, error.offset.to_usize())
                )
            })
            .collect();
        assert!(problems.is_empty(), "{}: {problems:?}", path.display());
    }
}

#[test]
fn every_cut_of_the_corpus_keeps_every_byte() {
    for (path, text) in corpus() {
        // Every prefix, and the text with one stretch taken out.
        let step = (text.len() / 400).max(1);
        for end in (0..=text.len())
            .step_by(step)
            .filter(|&end| text.is_char_boundary(end))
        {
            let prefix = &text[..end];
            assert_eq!(
                parse(prefix).syntax().text(),
                prefix,
                "{} cut at {end}",
                path.display()
            );
            let rest = (end + 7).min(text.len());
            if text.is_char_boundary(rest) {
                let holed = format!("{}{}", &text[..end], &text[rest..]);
                assert_eq!(
                    parse(&holed).syntax().text(),
                    holed,
                    "{} hole at {end}",
                    path.display()
                );
            }
        }
    }
}

/// Parses every `.java` file under the directory `DEVFORGE_JAVA_CORPUS` names and lists the
/// files with problems: run it with `--ignored` against real sources.
#[test]
#[ignore = "needs DEVFORGE_JAVA_CORPUS"]
fn a_directory_of_sources_parses_without_problems() {
    let Ok(dir) = std::env::var("DEVFORGE_JAVA_CORPUS") else {
        return;
    };
    let files = java_files(Path::new(&dir));
    let mut failed = Vec::new();
    for path in &files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let parse = parse(&text);
        assert_eq!(parse.syntax().text(), text, "{}", path.display());
        if let Some(error) = parse.errors.first() {
            failed.push(format!(
                "{}:{} {} ({} problems)",
                path.display(),
                position(&text, error.offset.to_usize()),
                error.code,
                parse.errors.len()
            ));
        }
    }
    for line in &failed {
        println!("{line}");
    }
    println!("{} of {} files with problems", failed.len(), files.len());
    assert!(failed.is_empty());
}
