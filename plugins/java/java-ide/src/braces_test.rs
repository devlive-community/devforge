use devforge_java_parser::parse;

use super::pairs;

/// The pairs of `text`, as the offsets of their brackets.
fn paired(text: &str) -> Vec<(u32, u32)> {
    pairs(&parse(text).syntax())
        .into_iter()
        .map(|pair| {
            assert_eq!(pair.open.end - pair.open.start, 1);
            assert_eq!(pair.close.end - pair.close.start, 1);
            (pair.open.start, pair.close.start)
        })
        .collect()
}

#[test]
fn brackets_pair_as_the_tree_nests_them() {
    //          0         1         2         3         4         5
    //          0123456789012345678901234567890123456789012345678901234
    let text = "class A { Map<String, List<Integer>> m = f(a[0], \")\"); }";
    assert_eq!(
        paired(text),
        [(8, 55), (13, 35), (26, 34), (42, 52), (44, 46)],
        "the `)` in the string pairs with nothing"
    );
}

#[test]
fn comparisons_and_unclosed_brackets_pair_with_nothing() {
    let text = "class A { boolean b = a < b && c > d; }";
    assert_eq!(paired(text), [(8, 38)]);
    let text = "class A { void m() { f(a; } }";
    assert_eq!(paired(text), [(8, 28), (16, 17), (19, 26)], "f( has no )");
}
