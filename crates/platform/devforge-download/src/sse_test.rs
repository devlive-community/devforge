use super::{SseEvent, SseParser};

fn event(event: &str, data: &str) -> SseEvent {
    SseEvent {
        event: event.to_string(),
        data: data.to_string(),
        ..SseEvent::default()
    }
}

#[test]
fn events_end_at_a_blank_line_and_join_their_data() {
    let mut parser = SseParser::new();
    let events = parser.push(b"event: delta\ndata: {\"a\":1}\n\ndata: one\ndata: two\n\n");
    assert_eq!(
        events,
        [event("delta", "{\"a\":1}"), event("message", "one\ntwo")]
    );
}

#[test]
fn pieces_split_anywhere_give_the_same_events() {
    let text = b"event: a\r\ndata: x\r\n\r\n: keepalive\n\nid: 7\ndata:y\n\n";
    let whole = SseParser::new().push(text);
    for size in 1..text.len() {
        let mut parser = SseParser::new();
        let events: Vec<SseEvent> = text
            .chunks(size)
            .flat_map(|piece| parser.push(piece))
            .collect();
        assert_eq!(events, whole, "pieces of {size}");
    }
    assert_eq!(whole.len(), 2);
    assert_eq!(whole[1].id.as_deref(), Some("7"));
    assert_eq!(whole[1].data, "y");
}

#[test]
fn comments_unknown_fields_and_empty_events_give_nothing() {
    let mut parser = SseParser::new();
    assert!(
        parser
            .push(b": ping\n\nfoo: bar\n\nevent: lonely\n\n")
            .is_empty()
    );
    assert_eq!(
        parser.push(b"retry: 3000\ndata: z\n\n")[0].retry,
        Some(3000)
    );
}

#[test]
fn an_unfinished_event_is_dropped_at_the_end() {
    let mut parser = SseParser::new();
    assert!(parser.push(b"data: half").is_empty());
    parser.finish();
    assert!(parser.push(b"\n\n").is_empty());
}
