use std::path::Path;

use super::read;

#[test]
fn the_standard_library_comes_first_and_then_what_is_installed() {
    let found = read("3.13.1\n/py/lib/python3.13\n/env/lib/python3.13/site-packages\n");
    assert_eq!(found[0].0, "Python 3.13.1");
    assert_eq!(found[1].0, "Python 3.13.1 site-packages");
    assert_eq!(found[1].1, Path::new("/env/lib/python3.13/site-packages"));
    assert!(read("").is_empty());
}
