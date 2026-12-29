use super::*;

fn source(path: &str, text: &str) -> Source {
    read(Path::new(path), text)
}

#[test]
fn the_top_of_a_source_is_read() {
    let java = "/* import x.Y;\n */ package a.b;\n\nimport c.D; import static e.F.g; // import h.I;\n/** import j.K; */\n// import l.M;\nimport n.*;\nclass A {\n  String s = \"\nimport o.P;\n";
    let read = source("A.java", java);
    assert_eq!(read.package, "a.b");
    let imports: Vec<_> = read
        .imports
        .iter()
        .map(|(name, line)| (name.as_str(), *line))
        .collect();
    assert_eq!(imports, [("c.D", 3), ("e.F.g", 3), ("n.*", 6)]);
    let kotlin = source("a.kt", "package a\nimport b.C as D\nfun x() {}\n");
    assert_eq!(
        (kotlin.package.as_str(), kotlin.imports[0].0.as_str()),
        ("a", "b.C")
    );
}

#[test]
fn packages_that_use_each_other_are_a_cycle() {
    let sources = [
        source(
            "A.java",
            "package p.a;\nimport p.b.B;\nimport p.b.B.Inner;\nimport java.util.List;",
        ),
        source("B.java", "package p.b;\nimport static p.c.C.run;"),
        source("C.java", "package p.c;\nimport p.a.*;\nimport p.c.Other;"),
        source("D.java", "package p.d;\nimport p.a.A;"),
        source("E.java", "package p;\nimport p.d.D;"),
    ];
    let report = report(&sources);
    assert_eq!(report.cycles, [["p.a", "p.b", "p.c"]]);
    assert_eq!(report.packages.len(), 5);
    assert!(report.uses.contains(&Use {
        from: "p.a".into(),
        to: "p.b".into(),
        count: 2
    }));
    assert_eq!(report.uses.len(), 5);
    assert_eq!(
        places(&sources, "p.b", "p.c"),
        [Place {
            path: "B.java".into(),
            line: 1,
            text: "p.c.C.run".into()
        }]
    );
}

#[test]
fn separate_cycles_stay_apart_and_long_chains_are_walked() {
    let names: Vec<String> = (0..20_000).map(|n| format!("p{n:05}")).collect();
    let mut edges: Vec<(&str, &str)> = names
        .windows(2)
        .map(|two| (two[0].as_str(), two[1].as_str()))
        .collect();
    assert!(cycles(&edges).is_empty());
    edges.extend([("x", "y"), ("y", "x"), ("y", "p00000")]);
    assert_eq!(cycles(&edges), [["x", "y"]]);
}

#[test]
fn sources_of_tests_are_known() {
    assert!(is_test(Path::new("core/src/test/java/A.java")));
    assert!(is_test(Path::new("src/integrationTest/java/A.java")));
    assert!(!is_test(Path::new("src/main/java/test/A.java")));
}
