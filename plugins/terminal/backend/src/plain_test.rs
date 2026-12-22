use super::{last_lines, plain};

#[test]
fn colors_titles_and_rewritten_lines_leave_only_the_text() {
    assert_eq!(
        plain("\u{1b}]0;demo\u{7}\u{1b}[1;32m$\u{1b}[0m ls\r\na.rs\u{1b}(B  \u{1b}[?25hb.rs\r\n"),
        "$ ls\na.rs  b.rs\n"
    );
    assert_eq!(plain(" 10%\r 50%\r100%\r\nok"), "100%\nok");
    assert_eq!(plain("lx\u{8}s"), "ls");
    assert_eq!(
        plain("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]8;;\u{1b}\\"),
        "link"
    );
    assert_eq!(plain("cut \u{1b}["), "cut ");
}

#[test]
fn the_last_lines_that_say_something_are_kept() {
    assert_eq!(last_lines("one\ntwo  \nthree\n\n  \n", 2), "two\nthree");
    assert_eq!(last_lines("one", 5), "one");
    assert_eq!(last_lines("\n\n", 5), "");
}
