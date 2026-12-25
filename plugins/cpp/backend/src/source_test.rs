use super::*;

#[test]
fn main_and_tests_are_found() {
    let text = r##"#include <iostream>
#define TEST(suite, name) \
  TEST(No, More)
// int main() {}
/* TEST(No, None) { */
int main(int, char**);
const char* a = "int main() {"; const char* b = R"x( int main() { )" )x"; char c = '"';
int n = 1'000;
TEST(Cart, Adds) { return main(1, 2); }
TEST_F(Cart,
       Removes) {}
TEST_CASE("adds \"two\"", "[cart]") {}
auto main(int argc, char** argv) -> int
{
}
"##;
    let source = read(text);
    assert_eq!(source.main, Some(12));
    let tests: Vec<(usize, &str)> = source
        .tests
        .iter()
        .map(|(at, name)| (*at, &**name))
        .collect();
    assert_eq!(
        tests,
        [(8, "Cart.Adds"), (9, "Cart.Removes"), (11, "adds \"two\"")]
    );
}

#[test]
fn half_written_text_is_read_too() {
    for text in [
        "TEST(",
        "TEST(A,",
        "int main(",
        "R\"",
        "R\"(",
        "\"",
        "'",
        "/*",
        "main(",
        "TEST_CASE(\"a",
    ] {
        read(text);
    }
}
