use super::{Level, level_of};

#[test]
fn levels_are_found_in_the_usual_formats() {
    for (line, level) in [
        (
            "2026-12-26 10:00:00.123  INFO 42 --- [main] c.e.App : Started",
            Some(Level::Info),
        ),
        (
            "10:00:00 [main] ERROR c.e.App - An info",
            Some(Level::Error),
        ),
        ("\u{1b}[33mWARN\u{1b}[0m low on disk", Some(Level::Warn)),
        (
            "2026/12/26 10:00:00 [error] 7#7: *1 open() failed",
            Some(Level::Error),
        ),
        ("time=2026 level=warning msg=\"slow\"", Some(Level::Warn)),
        (r#"{"ts":1,"level":"debug","msg":"x"}"#, Some(Level::Debug)),
        ("SEVERE: Servlet.service() threw", Some(Level::Error)),
        ("java.lang.IllegalStateException: an error", None),
        ("\tat c.e.App.main(App.java:3) ERROR", None),
        ("", None),
        ("INFORMATION about ERRORS", None),
    ] {
        assert_eq!(level_of(line.as_bytes()), level, "{line}");
    }
}
