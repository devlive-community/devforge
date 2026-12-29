use std::thread::sleep;
use std::time::Duration;

use devforge_ai::Delta;
use serde_json::Map;

use super::Pace;

fn start() -> Delta {
    Delta::Start { model: "m".into() }
}

fn text() -> Delta {
    Delta::Text {
        index: 0,
        text: "a".into(),
    }
}

fn told(pace: &Pace) -> (u64, Option<u64>) {
    let mut fields = Map::new();
    pace.tell(&mut fields);
    let of = |name: &str| fields.get(name).and_then(serde_json::Value::as_u64);
    (of("ms").expect("ms"), of("first"))
}

#[test]
fn the_first_token_of_the_model_that_answers_counts() {
    let mut pace = Pace::start();
    pace.hear(&start());
    assert_eq!(told(&pace).1, None);
    pace.hear(&text());
    let early = told(&pace).1.expect("first");
    sleep(Duration::from_millis(30));
    pace.hear(&text());
    assert_eq!(told(&pace).1, Some(early));
    // Another model takes over.
    pace.hear(&start());
    assert_eq!(told(&pace).1, None);
    pace.hear(&text());
    let (ms, first) = told(&pace);
    assert!(first.expect("first") >= early + 30 && ms >= first.expect("first"));
}
