use super::*;

fn at(start: usize, end: usize, kind: Kind) -> Instance {
    let span = Span::new(start, end);
    Instance {
        span,
        mark: span,
        kind,
    }
}

fn entry(key: &str, start: usize, value: Instance) -> Property {
    Property {
        key: key.into(),
        key_span: Span::new(start, start + key.len()),
        value,
    }
}

/// `a: [x, {b: y}]`
fn sample() -> Instance {
    let inner = at(
        7,
        13,
        Kind::Object(vec![entry("b", 8, at(11, 12, Kind::String("y".into())))]),
    );
    let list = at(
        3,
        14,
        Kind::Array(vec![at(4, 5, Kind::String("x".into())), inner]),
    );
    at(0, 14, Kind::Object(vec![entry("a", 0, list)]))
}

fn key(name: &str) -> Step {
    Step::Key(name.into())
}

#[test]
fn a_mark_is_found_as_a_key_and_as_a_value() {
    let found = sample().marked("b").expect("a key");
    assert_eq!(found.path, [key("a"), Step::Item(1)]);
    assert_eq!(found.beside, Some(vec![]));
    let found = sample().marked("x").expect("a value");
    assert_eq!(
        (found.path, found.beside),
        (vec![key("a"), Step::Item(0)], None)
    );
    assert_eq!(sample().marked("z"), None);
}

#[test]
fn what_stands_at_an_offset_is_a_key_or_a_plain_value() {
    let path = vec![key("a"), Step::Item(1), key("b")];
    assert_eq!(sample().standing(9), Some((path.clone(), Span::new(8, 9))));
    assert_eq!(sample().standing(12), Some((path, Span::new(11, 12))));
    assert_eq!(sample().standing(6), None);
}
