use super::*;
use serde_json::json;

fn look() -> Option<Look> {
    let all = devforge_pythons::all(&|name| std::env::var(name).ok());
    let (_, program) = all.first()?;
    Some(Look::start(program).expect("started"))
}

#[test]
fn mistakes_are_found_without_running_anything() {
    let Some(mut look) = look() else {
        return;
    };
    let mut check = |cells: &[&str]| {
        look.ask(&json!({ "ask": "check", "cells": cells }))
            .expect("answer")
    };
    let cells = [
        "import os\n%matplotlib inline\nfiles = !ls\ndef helper(a):\n    return a",
        "é = helper(1); hepler(2)\nprint?",
        "%%bash\necho $x",
        "print(f'{files} {later}', In, len(os.name))",
    ];
    let undefined = json!([
        { "cell": 1, "from": 15, "to": 21, "kind": "undefined", "text": "hepler" },
        { "cell": 3, "from": 17, "to": 22, "kind": "undefined", "text": "later" },
    ]);
    assert_eq!(check(&cells), undefined);
    // Bound in a later cell, which may have been run before.
    assert_eq!(check(&["print(x)", "x = 1"]), json!([]));
    assert_eq!(check(&["from os import *", "getcwd()"]), json!([]));

    let broken = check(&["def f(:\n  pass", "nothing"]);
    let broken = broken.as_array().expect("list");
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert_eq!(
        (&broken[0]["cell"], &broken[0]["kind"]),
        (&json!(0), &json!("syntax"))
    );
}
