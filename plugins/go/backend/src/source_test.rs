use super::*;

#[test]
fn what_a_file_runs_is_read() {
    let text = r#"// Package main
package main // here

/*
func main() {}
*/
var help = `
func TestInText(t *testing.T) {}
` + "/*" + "\"`"

func main() {
}

func TestAdds(t *testing.T) {
	func() { }()
}
func Testing() {}
func TestMain(m *testing.M) {}
func Test_two(t *testing.T) {}
func FuzzIt(f *testing.F) {}
func ExampleShop_total() {}
func BenchmarkSum(b *testing.B) {}
func (s *Shop) TestMethod() {}
"#;
    let source = read(text);
    assert_eq!(source.package, "main");
    assert_eq!(source.main, Some(10));
    let tests: Vec<_> = source.tests.iter().map(|(l, n)| (*l, n.as_str())).collect();
    assert_eq!(
        tests,
        [
            (13, "TestAdds"),
            (18, "Test_two"),
            (19, "FuzzIt"),
            (20, "ExampleShop_total"),
            (21, "BenchmarkSum"),
        ]
    );
    assert_eq!(read("package a\nfunc main(x int) {}").main, None);
}
