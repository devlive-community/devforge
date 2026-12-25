use ranges::merge;

#[test]
fn ranges_that_overlap_are_joined() {
    assert_eq!(merge(vec![(5, 9), (1, 6)]), [(1, 9)]);
    assert_eq!(merge(vec![(1, 2), (8, 9)]), [(1, 2), (8, 9)]);
}
