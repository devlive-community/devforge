use serde_json::Value;

use super::*;

#[test]
fn the_result_of_a_run_becomes_a_tree() {
    let text = r#"<?xml version="1.0" encoding="utf-8"?>
<TestRun id="1" xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
  <Results>
    <UnitTestResult testId="a" testName="Shop.OrderTests.Total" duration="00:00:01.2340000" outcome="Passed" />
    <UnitTestResult testId="b" testName="Shop.OrderTests.Adds(a: 1, b: &quot;&gt;&quot;)" duration="00:00:00.0010000" outcome="Failed">
      <Output><StdOut>Message</StdOut><ErrorInfo><Message>Assert.Equal() Failure
Expected: 2 &#xE9;</Message><StackTrace>   at Shop.OrderTests.Adds() in /work/OrderTests.cs:line 9</StackTrace></ErrorInfo></Output>
    </UnitTestResult>
    <UnitTestResult testId="c" testName="later, maybe" duration="00:00:00" outcome="NotExecuted" />
  </Results>
  <TestDefinitions>
    <UnitTest name="x" id="a"><Execution id="1" /><TestMethod codeBase="a.dll" className="Shop.OrderTests" name="Total" /></UnitTest>
    <UnitTest name="y" id="b"><TestMethod className="Shop.OrderTests" name="Adds" /></UnitTest>
    <UnitTest name="z" id="c"><TestMethod className="Shop.OrderTests" name="Later" /></UnitTest>
  </TestDefinitions>
</TestRun>"#;
    let mut out = Vec::new();
    tell(&mut Tree::new(&mut out), Path::new("/work"), text);
    let out = String::from_utf8(out).expect("text");
    let events: Vec<Value> = out
        .lines()
        .map(|line| {
            let event = line
                .strip_prefix(devforge_native::tests::MARKER)
                .expect("an event");
            serde_json::from_str(event).expect("json")
        })
        .collect();
    let short: Vec<String> = events
        .iter()
        .map(|e| {
            let text = |key: &str| e[key].as_str().unwrap_or("-").to_string();
            format!("{} {} {}", text("event"), text("id"), text("status"))
        })
        .collect();
    let adds = "Shop.OrderTests::Adds(a: 1, b: \">\")";
    assert_eq!(
        short,
        [
            "started Shop.OrderTests -".to_string(),
            "started Shop.OrderTests::Total -".into(),
            "finished Shop.OrderTests::Total passed".into(),
            format!("started {adds} -"),
            format!("finished {adds} failed"),
            "started Shop.OrderTests::Later(later, maybe) -".into(),
            "finished Shop.OrderTests::Later(later, maybe) skipped".into(),
            "finished Shop.OrderTests failed".into(),
        ]
    );
    assert_eq!(events[2]["millis"], 1234);
    assert_eq!(events[4]["message"], "Assert.Equal() Failure");
    let trace = events[4]["trace"].as_str().expect("trace");
    assert!(trace.contains("Expected: 2 é") && trace.ends_with("OrderTests.cs:line 9"));
    assert_eq!(events[5]["location"]["test"], "Later");
}

#[test]
fn the_process_that_waits_for_a_debugger_is_recognized() {
    assert_eq!(waiting("Process Id: 4211, Name: dotnet"), Some(4211));
    assert_eq!(waiting("Process Id: x, Name: dotnet"), None);
    assert_eq!(waiting("the Process Id: 12 of mine"), None);
}
