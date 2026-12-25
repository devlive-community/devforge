use super::*;

fn found(name: &str, text: &str) -> Vec<(usize, String)> {
    read(Path::new(name), text)
        .tests
        .into_iter()
        .map(|test| (test.line, test.names.join(".")))
        .collect()
}

const TESTS: &str = r#"import pytest
"""
def test_in_a_string(): pass
"""
def test_one():
    def test_inside(): pass

@pytest.mark.parametrize("n", [
    1,
])
async def test_two(n): ...

class TestOrder:
    text = 'it\'s'  # "
    def test_total(self):
        pass
    class TestInner:
        def test_deep(self): pass
    def helper(self): pass

class TestEmpty:
    pass

class Helper:
    def test_not(self): pass
"#;

#[test]
fn tests_are_read_with_their_classes() {
    let expected = [
        (4, "test_one"),
        (10, "test_two"),
        (12, "TestOrder"),
        (14, "TestOrder.test_total"),
        (16, "TestOrder.TestInner"),
        (17, "TestOrder.TestInner.test_deep"),
    ];
    assert_eq!(
        found("/p/test_order.py", TESTS),
        expected.map(|(line, name)| (line, name.to_string()))
    );
    assert!(found("/p/order.py", TESTS).is_empty());
}

#[test]
fn test_cases_are_found_in_any_file() {
    let text = "class Sums(unittest.TestCase):\n    def test_a(self): pass\n\ndef test_b(): pass\n";
    assert_eq!(
        found("/p/checks.py", text),
        [(0, "Sums".to_string()), (1, "Sums.test_a".to_string())]
    );
}

#[test]
fn the_main_part_is_found() {
    let main = |text: &str| read(Path::new("/p/a.py"), text).main;
    assert_eq!(
        main("x = 1\nif __name__ == '__main__':\n    x()\n"),
        Some(1)
    );
    assert_eq!(main("if (__name__==\"__main__\"): x()"), Some(0));
    assert_eq!(main("'''\nif __name__ == \"__main__\":\n'''"), None);
    assert_eq!(main("def a():\n  if __name__ == \"__main__\": pass"), None);
    assert_eq!(main("x = \"é\\\nif __name__ == '__main__':"), None);
}
