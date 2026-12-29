use super::*;

#[test]
fn a_command_is_one_line() {
    assert_eq!(command(&["break", "a\tb%\n"]), "break\ta%09b%25%0A\n");
}
