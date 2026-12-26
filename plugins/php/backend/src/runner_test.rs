use serde_json::json;

use super::*;

#[test]
fn what_phpunit_tells_becomes_a_tree() {
    let lines = r"PHPUnit 11.5.2 by Sebastian Bergmann and contributors.
##teamcity[testCount count='4' flowId='1']
##teamcity[testSuiteStarted name='unit' flowId='1']
##teamcity[testSuiteStarted name='Shop\OrderTest' locationHint='php_qn:///work/OrderTest.php::\Shop\OrderTest' flowId='1']
##teamcity[testStarted name='testTotal' locationHint='php_qn:///work/OrderTest.php::\Shop\OrderTest::testTotal' flowId='1']
##teamcity[testFinished name='testTotal' duration='3' flowId='1']
##teamcity[testSuiteStarted name='Shop\OrderTest::testEach' locationHint='php_qn:///work/OrderTest.php::\Shop\OrderTest::testEach' flowId='1']
##teamcity[testStarted name='testEach with data set #0' locationHint='php_qn:///work/OrderTest.php::\Shop\OrderTest::testEach with data set #0' flowId='1']
##teamcity[testFailed name='testEach with data set #0' message='Failed asserting that 1 is |'2|'.' details='/work/OrderTest.php:12|n' duration='1' type='comparisonFailure' actual='1' expected='2' flowId='1']
##teamcity[testFinished name='testEach with data set #0' duration='1' flowId='1']
##teamcity[testSuiteFinished name='Shop\OrderTest::testEach' flowId='1']
##teamcity[testStarted name='testLater' locationHint='php_qn:///work/OrderTest.php::\Shop\OrderTest::testLater' flowId='1']
##teamcity[testIgnored name='testLater' message='caf|0x00e9' details='' duration='0' flowId='1']
##teamcity[testFinished name='testLater' duration='0' flowId='1']
##teamcity[testSuiteFinished name='Shop\OrderTest' flowId='1']
##teamcity[testSuiteFinished name='unit' flowId='1']";
    let mut out = Vec::new();
    let mut teller = Teller::new(&mut out, Path::new("/work"));
    lines.lines().for_each(|line| teller.line(line));
    let out = String::from_utf8(out).expect("text");
    let mut said = out.lines();
    assert!(
        said.next()
            .is_some_and(|line| line.starts_with("PHPUnit 11"))
    );
    let events: Vec<Value> = said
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
    let class = "\\Shop\\OrderTest";
    assert_eq!(
        short,
        [
            format!("started {class} -"),
            format!("started {class}::testTotal -"),
            format!("finished {class}::testTotal passed"),
            format!("started {class}::testEach with data set #0 -"),
            format!("finished {class}::testEach with data set #0 failed"),
            format!("started {class}::testLater -"),
            format!("finished {class}::testLater skipped"),
            format!("finished {class} failed"),
        ]
    );
    assert_eq!(events[1]["parent"], class);
    assert_eq!(events[3]["location"]["test"], "testEach");
    assert_eq!(events[4]["message"], "Failed asserting that 1 is '2'.");
    assert_eq!(
        events[4]["trace"],
        "Failed asserting that 1 is '2'.\n- 2\n+ 1\n/work/OrderTest.php:12"
    );
    assert_eq!(events[6]["message"], json!("café"));
}
