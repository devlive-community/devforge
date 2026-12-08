//! Editing a large document: what every keystroke and every protocol message costs in the
//! core. Budgets are in `perf-budgets.toml`; run with `cargo xtask bench`.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use devforge_text::{LineCol, LineIndex, TextBuffer, TextEdit, TextRange, TextSize};

/// Lines in the benchmark document: the size the editor must stay fluent at (10 §3.3).
const LINES: usize = 100_000;

/// A Java-like document of `lines` lines, with some non-ASCII text so UTF-16 conversion has
/// work to do.
fn corpus(lines: usize) -> String {
    let mut text = String::with_capacity(lines * 48);
    for i in 0..lines {
        let line = match i % 8 {
            0 => format!("public class Sample{i} {{"),
            1 => "    // 计算总和 — sums the values".to_string(),
            2 => format!("    private int value{i} = {i};"),
            3 => format!("    public int compute{i}(int x) {{"),
            4 => format!("        return x * value{i} + \"文本\".length();"),
            5 => "    }".to_string(),
            6 => String::new(),
            _ => "}".to_string(),
        };
        text.push_str(&line);
        text.push('\n');
    }
    text
}

fn size(offset: usize) -> TextSize {
    TextSize::new(u32::try_from(offset).expect("small offset"))
}

/// A byte offset on a character boundary near `fraction` of the text.
fn boundary(text: &str, fraction: f64) -> usize {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let mut offset = (text.len() as f64 * fraction) as usize;
    while !text.is_char_boundary(offset) {
        offset += 1;
    }
    offset
}

fn editing(c: &mut Criterion) {
    let text = corpus(LINES);
    let middle = boundary(&text, 0.5);
    let mut group = c.benchmark_group("text");

    group.bench_function("open_100k_lines", |b| {
        b.iter(|| black_box(TextBuffer::new(black_box(&text))));
    });

    group.bench_function("type_char_100k_lines", |b| {
        let mut buffer = TextBuffer::new(&text);
        let at = size(middle);
        let typed = TextEdit::insert(at, "x");
        let erased = TextEdit::delete(TextRange::at(at, TextSize::new(1)));
        // Typing then erasing keeps the document the same size on every iteration.
        b.iter(|| {
            buffer.apply(black_box(&typed)).expect("type");
            buffer.apply(black_box(&erased)).expect("erase");
        });
    });

    group.bench_function("apply_100_edits_100k_lines", |b| {
        let edits: Vec<TextEdit> = (0..100)
            .map(|i| {
                let at = boundary(&text, f64::from(i) / 100.0);
                TextEdit::insert(size(at), "renamed")
            })
            .collect();
        b.iter_batched(
            || TextBuffer::new(&text),
            |mut buffer| {
                buffer.apply_all(black_box(&edits)).expect("edits");
                buffer
            },
            BatchSize::LargeInput,
        );
    });

    group.bench_function("utf16_round_trip_100k_lines", |b| {
        let buffer = TextBuffer::new(&text);
        let end = size(boundary(&text, 0.99));
        b.iter(|| {
            let utf16 = buffer.utf16_of_offset(black_box(end)).expect("utf16");
            black_box(buffer.offset_of_utf16(utf16).expect("offset"))
        });
    });

    group.bench_function("line_index_100k_lines", |b| {
        b.iter(|| black_box(LineIndex::new(black_box(&text))));
    });

    group.bench_function("line_col_round_trip_100k_lines", |b| {
        let index = LineIndex::new(&text);
        let at = size(middle);
        b.iter(|| {
            let position: LineCol = index.line_col(black_box(at)).expect("line");
            let utf16 = index.to_utf16(position);
            black_box(index.to_utf8(utf16).expect("utf8"))
        });
    });

    group.finish();
}

criterion_group!(benches, editing);
criterion_main!(benches);
