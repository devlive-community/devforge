use devforge_classes::{Kind, World};

use super::*;
use crate::programs;

#[test]
fn an_installed_ruby_tells_what_it_brings() {
    let Some((_, ruby)) = programs::all().into_iter().next() else {
        return;
    };
    let file = Builtins::default().of(&ruby).expect("declarations");
    assert!(file.decls.len() > 1000, "{}", file.decls.len());
    let world = World::new(vec![Arc::clone(&file)]);
    let string = world.resolve(&file, 0, "String", true).expect("String");
    let has = |name: &str| world.member(string, name, true).is_some();
    // Its own, and what it includes.
    assert!(has("upcase") && has("between?") && has("frozen?"));
    let puts = world.resolve(&file, 0, "puts", false).expect("puts");
    assert_eq!(puts.decl().kind, Kind::Function);
}
