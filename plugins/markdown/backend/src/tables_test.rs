use super::*;

fn only(text: &str) -> String {
    let found = tables(text);
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].1.clone()
}

#[test]
fn columns_are_as_wide_as_their_widest_cell() {
    let text = "Name|Count|Note\n:-|--:|:-:\na|1|x\nlonger|100|a \\| b\n";
    assert_eq!(
        only(text),
        "| Name   | Count |  Note  |\n| :----- | ----: | :----: |\n| a      |     1 |   x    |\n| longer |   100 | a \\| b |"
    );
}

#[test]
fn chinese_takes_two_columns() {
    assert_eq!(
        only("| 名称 | b |\n|---|---|\n| a | 数量多 |\n"),
        "| 名称 | b      |\n| ---- | ------ |\n| a    | 数量多 |"
    );
}

#[test]
fn an_aligned_table_stays_and_missing_cells_are_filled() {
    let once = only("  | a | b |\r\n  |---|---|\r\n  | 1 |\r\n  | 1 | 2 | 3 |\r\n");
    assert_eq!(
        once,
        "  | a   | b   |\r\n  | --- | --- |\r\n  | 1   |     |\r\n  | 1   | 2   | 3   |"
    );
    assert_eq!(only(&once), once);
}

#[test]
fn what_is_no_table_is_left() {
    assert!(tables("a | b\n\n|---|---|\n\n```\n| a |\n|---|\n```\na | b\n---\n").is_empty());
}
