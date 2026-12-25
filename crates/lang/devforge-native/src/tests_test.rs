use super::*;

#[test]
fn lines_come_whole_however_they_were_cut() {
    let mut lines = Lines::default();
    let mut seen = Vec::new();
    for part in ["on", "e\r\ntw", "o\n\nth", "ree"] {
        lines.take(part, |line| seen.push(line.to_string()));
    }
    assert_eq!(seen, ["one", "two", ""]);
    lines.rest(|line| seen.push(line.to_string()));
    lines.rest(|line| seen.push(line.to_string()));
    assert_eq!(seen[3..], ["three"]);
}

#[test]
fn events_are_lines_with_a_mark() {
    let mut out = Vec::new();
    let mut tree = Tree::new(&mut out);
    tree.test("a", None, "b\nc", &Value::Null);
    tree.end_with("a", Ended::Failed, Some(3), Some("no"), "");
    let text = String::from_utf8(out).expect("text");
    let events: Vec<Value> = text
        .lines()
        .map(|line| {
            let event = line.strip_prefix(MARKER).expect("marked");
            serde_json::from_str(event).expect("json")
        })
        .collect();
    assert_eq!(events[0]["name"], "b\nc");
    assert_eq!(events[1]["status"], "failed");
    assert_eq!(events[1]["trace"], Value::Null);
}
