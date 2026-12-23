use devforge_base::PluginId;
use serde_json::json;

use super::{Fragment, INJECTOR_POINT, InjectorDef, RawInjection, cut, injector_def, merge};
use crate::structure::{RawHighlight, RawStructure};

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("com.example.{name}")).expect("id")
}

fn injection(pieces: &[(u32, u32)], prefix: &str, suffix: &str) -> RawInjection {
    RawInjection {
        language: "json".into(),
        pieces: pieces.to_vec(),
        prefix: prefix.into(),
        suffix: suffix.into(),
        ..RawInjection::default()
    }
}

#[test]
fn an_injector_names_its_host_language_and_place() {
    let id = plugin("sample");
    let def = injector_def(
        &id,
        &json!({"id": "a", "host": "yaml", "language": "json", "place": "value", "pattern": "*.json"}),
    )
    .expect("valid");
    assert_eq!(
        def,
        InjectorDef {
            plugin: id.clone(),
            host: "yaml".into(),
            language: "json".into(),
            place: "value".into(),
            pattern: Some("*.json".into()),
        }
    );
    let error = injector_def(&id, &json!({"host": "yaml"})).expect_err("no language");
    assert_eq!(error.code(), "plugin.contribution.invalid");
    assert_eq!(
        INJECTOR_POINT,
        "org.devlive.devforge.platform.languageInjector"
    );
}

#[test]
fn pieces_join_into_one_text_and_offsets_map_back() {
    // Two lines of a block scalar, their indentation left out.
    let host = "k: |\n  {\"a\":\n   1}\n";
    let fragment = Fragment::new(host, &injection(&[(7, 13), (16, 19)], "", "")).expect("text");
    assert_eq!(fragment.text, "{\"a\":\n1}\n");
    assert_eq!(fragment.span((0, 1)), Some((7, 8)));
    assert_eq!(fragment.span((6, 7)), Some((16, 17)));
    // A range over the seam keeps both ends where they are.
    assert_eq!(fragment.span((5, 7)), Some((12, 17)));
    // At the seam: a start goes on to the next piece, an end stays on the first, and an
    // empty range goes with its start.
    assert_eq!(fragment.span((6, 6)), Some((16, 16)));
    assert_eq!(fragment.split((0, 9)), vec![(7, 13), (16, 19)]);
    assert_eq!(fragment.split((2, 4)), vec![(9, 11)]);
}

#[test]
fn the_prefix_and_suffix_map_to_the_nearest_piece() {
    let host = "x = a + b";
    let fragment = Fragment::new(host, &injection(&[(4, 9)], "(", ")")).expect("text");
    assert_eq!(fragment.text, "(a + b)");
    assert_eq!(fragment.span((0, 2)), Some((4, 5)));
    assert_eq!(fragment.span((6, 7)), Some((9, 9)));
    assert_eq!(fragment.split((0, 1)), Vec::<(u32, u32)>::new());
    assert_eq!(fragment.split((0, 7)), vec![(4, 9)]);
}

#[test]
fn bad_pieces_give_no_text() {
    let host = "é = 1";
    assert!(Fragment::new(host, &injection(&[], "", "")).is_none());
    assert!(Fragment::new(host, &injection(&[(1, 2)], "", "")).is_none());
    assert!(Fragment::new(host, &injection(&[(0, 9)], "", "")).is_none());
    assert!(Fragment::new(host, &injection(&[(3, 4), (0, 1)], "", "")).is_none());
    assert!(Fragment::new(host, &injection(&[(4, 3)], "", "")).is_none());
}

#[test]
fn cutting_takes_the_pieces_out_of_host_colors() {
    assert_eq!(cut(&[0, 10], &[(2, 4), (6, 8)]), vec![0, 2, 4, 6, 8, 10]);
    assert_eq!(cut(&[2, 4, 12, 14], &[(0, 10)]), vec![12, 14]);
    assert_eq!(cut(&[0, 5], &[(3, 9)]), vec![0, 3]);
}

#[test]
fn an_injected_answer_lands_on_the_host_text() {
    let host_text = "k: '[1, x]'";
    let fragment = Fragment::new(host_text, &injection(&[(4, 10)], "", "")).expect("text");
    let mut host = RawStructure {
        folds: vec![(0, 11)],
        highlights: Some(vec![
            RawHighlight {
                style: "property".into(),
                spans: vec![0, 1],
            },
            RawHighlight {
                style: "string".into(),
                spans: vec![3, 11],
            },
        ]),
        ..RawStructure::default()
    };
    let injected: RawStructure = serde_json::from_value(json!({
        "ranges": [[0, 6]],
        "pairs": [{"open": [0, 1], "close": [5, 6]}],
        "diagnostics": [{"start": 4, "end": 5, "severity": "error", "key": "json.unknown-word"}],
        "highlights": [{"style": "number", "spans": [1, 2]}, {"style": "string", "spans": [4, 5]}]
    }))
    .expect("answer");
    merge(&mut host, &fragment, &plugin("json"), injected);

    assert_eq!(host.ranges, vec![(4, 10)]);
    assert_eq!(host.pairs[0].open, (4, 5));
    assert_eq!(host.pairs[0].close, (9, 10));
    assert_eq!(host.diagnostics[0].start, 8);
    assert_eq!(host.diagnostics[0].plugin, Some(plugin("json")));
    let colors = host.highlights.expect("colors");
    let of = |style: &str| {
        colors
            .iter()
            .find(|h| h.style == style)
            .map(|h| h.spans.clone())
    };
    assert_eq!(of("property"), Some(vec![0, 1]));
    // The host's string keeps its quotes; the piece takes the injected colors.
    assert_eq!(of("string"), Some(vec![3, 4, 10, 11, 8, 9]));
    assert_eq!(of("number"), Some(vec![5, 6]));
}

#[test]
fn pieces_are_kept_apart_by_the_separator_and_found_from_the_host() {
    let host = "<a>x y</a><b>z</b>";
    let mut raw = injection(&[(3, 6), (13, 14)], "", "");
    raw.separator = " ".into();
    let fragment = Fragment::new(host, &raw).expect("text");
    assert_eq!(fragment.text, "x y z");
    assert_eq!(fragment.inside(3), Some(0));
    assert_eq!(fragment.inside(6), Some(3), "at the end of a piece");
    assert_eq!(fragment.inside(14), Some(5));
    assert_eq!(fragment.inside(8), None);
    assert_eq!(fragment.within((2, 3)), Some((5, 6)));
    assert_eq!(fragment.within((4, 5)), Some((13, 14)));
    assert_eq!(fragment.within((2, 5)), None, "over the tags");
    assert_eq!(fragment.span((4, 5)), Some((13, 14)));
    assert_eq!(fragment.span((2, 5)), Some((5, 14)));
}
