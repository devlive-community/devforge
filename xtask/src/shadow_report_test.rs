use std::path::PathBuf;

use super::{Options, parse, within};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn options_are_read_with_defaults_for_the_rest() {
    assert_eq!(
        parse(&[]).expect("none"),
        Options {
            dir: None,
            top: 10,
            width: 120,
            max_rate: None
        }
    );
    let read = parse(&args(&[
        "--dir",
        "records",
        "--top",
        "3",
        "--max-rate",
        "0.5",
    ]))
    .expect("options");
    assert_eq!(read.dir, Some(PathBuf::from("records")));
    assert_eq!(read.top, 3);
    assert_eq!(read.max_rate, Some(0.5));
    for wrong in [
        &["--top"][..],
        &["--top", "0"],
        &["--width", "wide"],
        &["--max-rate", "120"],
        &["--other"],
    ] {
        assert!(parse(&args(wrong)).is_err(), "{wrong:?}");
    }
}

#[test]
fn the_rate_is_a_share_of_the_comparisons() {
    assert!(within(1000, 5, 0.5));
    assert!(!within(1000, 6, 0.5));
    assert!(within(0, 0, 0.0));
}
