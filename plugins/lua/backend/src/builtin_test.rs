use devforge_classes::{Kind, World};

use super::*;
use crate::programs;

#[test]
fn an_installed_lua_tells_what_it_brings() {
    let Some((_, lua)) = programs::all().into_iter().next() else {
        return;
    };
    let file = Builtins::default().of(&lua).expect("declarations");
    let world = World::new(vec![Arc::clone(&file)]);
    let string = world.resolve(&file, 0, "string", true).expect("string");
    assert!(world.member(string, "upper", true).is_some());
    let print = world.resolve(&file, 0, "print", false).expect("print");
    assert_eq!(print.decl().kind, Kind::Function);
}
