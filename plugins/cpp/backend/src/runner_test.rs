use super::*;

fn heard(text: &str) -> (Vec<String>, String) {
    let mut out = Vec::new();
    let mut teller = Teller::new(&mut out, Path::new("/work"));
    follow(text.as_bytes(), &mut teller);
    teller.end();
    let text = String::from_utf8(out).expect("text");
    let (events, shown): (Vec<&str>, Vec<&str>) = text
        .lines()
        .partition(|line| line.starts_with(devforge_native::tests::MARKER));
    let events = events.iter().map(|line| {
        let event = line.trim_start_matches(devforge_native::tests::MARKER);
        let event: Value = serde_json::from_str(event).expect("json");
        let status = event["status"].as_str().unwrap_or("+");
        let message = event["message"].as_str().unwrap_or_default();
        let told = format!(
            "{status} {} {message}",
            event["id"].as_str().expect("an id")
        );
        told.trim_end().to_string()
    });
    (events.collect(), shown.join("\n"))
}

#[test]
fn what_ctest_writes_becomes_a_tree() {
    let (events, shown) = heard(
        "UpdateCTestConfiguration  from :/work/build/DartConfiguration.tcl
Test project /work/build
Constructing a list of tests
test 1
      Start  1: Cart.Adds

1: Test command: /work/build/checks \"a\"
1: Working Directory: /work/build
1: Test timeout computed to be: 10000000
1: said
 1/5 Test  #1: Cart.Adds ........................   Passed    0.38 sec
test 2
      Start  2: Cart.Differs
2: /work/cart.cc:12: Failure
2: Expected equality of these values:
 2/5 Test  #2: Cart.Differs .....................***Failed    0.00 sec
      Start  3: ends
 3/5 Test  #3: ends .............................***Exception: SegFault  0.10 sec
 4/5 Test  #4: off ..............................***Not Run (Disabled)   0.00 sec
      Start  5: hangs
",
    );
    assert_eq!(
        events,
        [
            "+ Cart.Adds",
            "passed Cart.Adds",
            "+ Cart.Differs",
            "failed Cart.Differs Expected equality of these values:",
            "+ ends",
            "failed ends Exception: SegFault",
            "+ off",
            "skipped off Not Run (Disabled)",
            "+ hangs",
            "failed hangs",
        ]
    );
    assert!(shown.starts_with("\nsaid\n 1/5 Test  #1"), "{shown}");
}

#[test]
fn a_tests_command_is_what_is_debugged() {
    let text = json!({ "tests": [
        { "name": "gone" },
        { "name": "a", "command": ["/out/checks", "--gtest_filter=a"], "properties": [
            { "name": "WORKING_DIRECTORY", "value": "/data" },
            { "name": "ENVIRONMENT", "value": ["A=b=c"] },
        ] },
    ] });
    let all = singles(text.to_string().as_bytes(), Path::new("/out"));
    let debugged = Debugged {
        program: "/out/checks".into(),
        args: vec!["--gtest_filter=a".into()],
        cwd: "/data".into(),
        env: vec![("A".into(), "b=c".into())],
        commands: Vec::new(),
    };
    let name = "a".to_string();
    assert_eq!(all, [Single { name, debugged }]);
    assert_eq!(pattern(&["a.b".into(), "c".into()]), "^(a\\.b|c)$");
}
