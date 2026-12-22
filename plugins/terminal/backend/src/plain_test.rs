use super::last_lines;

fn plain(output: &str) -> String {
    super::plain(output, 80)
}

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
fn a_command_reads_as_it_was_typed() {
    // A shell writes a word again in color as it is recognized, and erases.
    assert_eq!(
        plain("$ echo\u{8}\u{8}\u{8}\u{8}\u{1b}[32mecho\u{1b}[39m hi"),
        "$ echo hi"
    );
    assert_eq!(plain("$ rm x\u{1b}[4D\u{1b}[Kls"), "$ ls");
    // At the edge it begins the next row by writing its first character twice.
    assert_eq!(
        super::plain("$ echo from-th\rhe-end\r\nok", 13),
        "$ echo from-the-end\nok"
    );
    assert_eq!(super::plain("a\u{1b}[99999999999Cb", 5), "a   b");
}

#[test]
fn the_last_lines_that_say_something_are_kept() {
    assert_eq!(last_lines("one\ntwo  \nthree\n\n  \n", 80, 2), "two\nthree");
    assert_eq!(last_lines("one", 80, 5), "one");
    assert_eq!(last_lines("\n\n", 80, 5), "");
}
