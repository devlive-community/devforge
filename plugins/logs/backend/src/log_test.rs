use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use regex::Regex;

use super::{Filter, LONGEST, Log};
use crate::level::Level;

fn all(log: &mut Log) {
    while log.grow().expect("read") {}
    while log.look().expect("look") {}
}

fn texts(log: &mut Log, from: usize, count: usize) -> Vec<String> {
    let rows = log.rows(from, count).expect("rows");
    rows.into_iter().map(|row| row.text).collect()
}

fn log_of(path: &Path, text: &[u8]) -> Log {
    std::fs::write(path, text).expect("write");
    let mut log = Log::open(path).expect("open");
    all(&mut log);
    log
}

fn only(least: Level, text: Option<&str>) -> Option<Filter> {
    Some(Filter {
        least,
        text: text.map(|t| Regex::new(t).expect("pattern")),
    })
}

#[test]
fn lines_of_a_large_file_are_found_by_number_and_level() {
    let dir = tempfile::tempdir().expect("dir");
    let mut text = String::new();
    for i in 0..60_000 {
        let level = if i % 1000 == 7 { "ERROR" } else { "INFO" };
        writeln!(text, "10:00:00 {level} line {i} {}", "x".repeat(i % 50)).expect("write");
        if i % 1000 == 7 {
            text.push_str("java.lang.IllegalStateException: no\n\tat a.B.c(B.java:3)\n");
        }
    }
    let mut log = log_of(&dir.path().join("a.log"), text.as_bytes());
    assert_eq!(log.lines(), 60_120);
    assert!(texts(&mut log, 59_999 + 120, 5)[0].starts_with("10:00:00 INFO line 59999 "));
    assert_eq!(texts(&mut log, 9, 1), ["\tat a.B.c(B.java:3)"]);
    // Errors come with their stack traces.
    log.filter(only(Level::Error, None));
    all(&mut log);
    assert_eq!(log.shown(), 180);
    let rows = log.rows(3, 3).expect("rows");
    assert_eq!(rows[0].line, 1009);
    assert!(rows[0].text.contains("line 1007"));
    assert!(rows.iter().all(|row| row.level == Level::Error));
    assert_eq!(log.place_of(1009), 3);
    // A text brings the trace of the entry it is in, and nothing of others.
    log.filter(only(Level::None, Some("line 2007 ")));
    all(&mut log);
    assert_eq!(log.shown(), 3);
    log.filter(only(Level::Info, Some("B.java")));
    all(&mut log);
    assert_eq!(log.shown(), 60);
}

#[test]
fn a_file_is_followed_and_read_again_once_it_is_rotated() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("a.log");
    let mut log = log_of(&path, b"INFO one\nWARN tw");
    assert_eq!(texts(&mut log, 0, 9), ["INFO one"]);
    log.filter(only(Level::Warn, None));
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("open");
    file.write_all(b"o\r\nINFO three\n").expect("write");
    all(&mut log);
    assert_eq!(texts(&mut log, 0, 9), ["WARN two"]);
    drop(file);
    std::fs::write(&path, "ERROR new\n").expect("write");
    all(&mut log);
    assert_eq!(texts(&mut log, 0, 9), ["ERROR new"], "the filter stays");
}

#[test]
fn text_of_other_encodings_colors_and_long_lines_are_shown() {
    let dir = tempfile::tempdir().expect("dir");
    let mut bytes = b"\x1b[31mERROR\x1b[0m red\n".to_vec();
    bytes.extend_from_slice(&encoding_rs::GBK.encode("INFO 启动完成\n").0);
    bytes.extend_from_slice("é".repeat(LONGEST).as_bytes());
    bytes.push(b'\n');
    let mut log = log_of(&dir.path().join("a.log"), &bytes);
    let rows = log.rows(0, 3).expect("rows");
    assert_eq!(rows[0].text, "ERROR red");
    assert_eq!(rows[1].text, "INFO 启动完成");
    assert!(rows[2].cut);
    assert_eq!(rows[2].text, "é".repeat(LONGEST / 2));
    std::fs::write(dir.path().join("b"), [1, 0, 2]).expect("write");
    let refused = Log::open(&dir.path().join("b")).expect_err("binary");
    assert_eq!(refused.code(), "logs.binary");
}
