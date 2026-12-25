use super::*;

#[test]
fn reads_the_report() {
    let report = br#"{"comments":[
        {"file":"a","line":2,"endLine":2,"column":6,"endColumn":8,"level":"info","code":2086,"message":"Quote","fix":null},
        {"file":"a","line":3,"endLine":4,"column":1,"endColumn":2,"level":"error","code":1009,"message":"Parse","fix":null}
    ]}"#;
    let found = findings(report).expect("a report");
    assert_eq!(
        found,
        json!({ "findings": [{
            "line": 2, "column": 6, "length": 2, "severity": "info",
            "message": "Quote", "source": "ShellCheck", "code": "SC2086",
        }] })
    );
    assert!(findings(b"shellcheck: no").is_none());
}
