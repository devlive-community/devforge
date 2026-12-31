use std::path::Path;

use super::{modules, required};

const MODULE: &str = "module example.com/shop

go 1.22

require github.com/one/alone v1.0.0

require (
\tgithub.com/BurntSushi/toml v1.3.2 // indirect
\tgolang.org/x/text v0.14.0
)

replace github.com/one/alone => ../alone
";

#[test]
fn modules_are_read_from_both_forms_of_require() {
    let found = required(MODULE);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "github.com/one/alone",
            "github.com/BurntSushi/toml",
            "golang.org/x/text"
        ]
    );
    assert_eq!(found[1].1, "v1.3.2");
}

#[test]
fn capitals_in_a_module_are_written_as_go_names_its_folder() {
    let dir = tempfile::tempdir().expect("temp");
    std::fs::write(dir.path().join("go.mod"), MODULE).expect("write");
    let found = modules(dir.path(), Path::new("/cache"));
    assert_eq!(found[1].0, "github.com/BurntSushi/toml v1.3.2");
    assert_eq!(
        found[1].1,
        Path::new("/cache").join("github.com/!burnt!sushi/toml@v1.3.2")
    );
}
