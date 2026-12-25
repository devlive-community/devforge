use super::*;

/// The code of each group's places in `files`.
fn groups(files: &[&str], least: usize, alike: bool) -> Vec<Vec<String>> {
    let lists: Vec<Lists> = files
        .iter()
        .map(|text| read(&devforge_java_parser::parse(text).syntax(), alike))
        .collect();
    find(&lists, least)
        .iter()
        .map(|group| {
            let code = |p: &Place| files[p.file][p.span.start..p.span.end].to_string();
            group.places.iter().map(code).collect()
        })
        .collect()
}

#[test]
fn finds_runs_of_statements() {
    let one = "class A { void m() { x(); int a = 1; b(a, 2); c(a); y(); } }";
    let two = "class B { int n() { int a = 1; b(a, 2); /* that */ c(a); return 3; } }";
    assert_eq!(
        groups(&[one, two], 10, false),
        [[
            "int a = 1; b(a, 2); c(a);",
            "int a = 1; b(a, 2); /* that */ c(a);"
        ]]
    );
    assert!(groups(&[one, two], 30, false).is_empty());
    assert!(groups(&[one], 10, false).is_empty());
}

#[test]
fn names_and_values_may_not_matter() {
    let one = "class A { void m() { int a = 1; b(a, 2); c(a); } }";
    let two = "class B { void m() { int z = 7; b(z, 9); d(z); } }";
    assert!(groups(&[one, two], 10, false).is_empty());
    assert_eq!(groups(&[one, two], 10, true).len(), 1);
}

#[test]
fn tells_each_once() {
    // The method, not its statements too.
    let method = "void m() { int a = 1; b(a, 2); if (a) { c(a, 3, 4); d(a, 5, 6); } }";
    let one = format!("class A {{ {method} int x; }}");
    let two = format!("class B {{ int y; {method} }}");
    assert_eq!(groups(&[&one, &two], 10, false), [[method, method]]);
    // A part of it that is in a third place is told as well.
    let three = "class C { void n() { c(a, 3, 4); d(a, 5, 6); e(); } }";
    let found = groups(&[&one, &two, three], 10, false);
    assert_eq!(found.len(), 2);
    assert_eq!(found[1].len(), 3);
    // Places do not lie over each other.
    let same = "class A { void m() { f(1, 2, 3); f(1, 2, 3); f(1, 2, 3); f(1, 2, 3); } }";
    let found = groups(&[same], 9, false);
    assert_eq!(found.len(), 1);
    assert!(found[0].len() > 1);
}
