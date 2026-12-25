use ranges::merge;

#[test]
fn a_range_within_another_is_swallowed() {
    assert_eq!(merge(vec![(1, 10), (2, 3)]), [(1, 10)]);
    assert_eq!(merge(vec![(1, 10), (2, 3), (9, 12)]), [(1, 12)]);
}

#[test]
fn ranges_that_touch_are_joined() {
    assert_eq!(merge(vec![(4, 5), (1, 3)]), [(1, 5)]);
    assert_eq!(merge(vec![(1, 3), (5, 6)]), [(1, 3), (5, 6)]);
}

#[test]
fn the_largest_number_is_no_trouble() {
    let all = (0, u32::MAX);
    assert_eq!(merge(vec![all, (u32::MAX, u32::MAX)]), [all]);
}
