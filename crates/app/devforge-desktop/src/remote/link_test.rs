use super::*;

#[test]
fn frames_come_out_as_they_went_in() {
    let mut line = b"Welcome to the machine\n".to_vec();
    line.extend_from_slice(MARK);
    write(&mut line, Kind::Message, b"{}").expect("message");
    write(&mut line, Kind::Bytes, &[0, 10, 255]).expect("bytes");
    write_json(&mut line, Kind::Errand, &Errand::CloseWindow).expect("errand");
    let mut from = line.as_slice();
    skip_to_mark(&mut from).expect("mark");
    let mut next = || read(&mut from).expect("frame");
    assert_eq!(next(), Some((Kind::Message, b"{}".to_vec())));
    assert_eq!(next(), Some((Kind::Bytes, vec![0, 10, 255])));
    let (_, errand) = next().expect("errand");
    assert_eq!(parse::<Errand>(&errand).expect("json"), Errand::CloseWindow);
    assert_eq!(next(), None);
}

#[test]
fn what_is_no_frame_is_refused() {
    assert!(read(&mut b"hello".as_slice()).is_err());
    assert!(read(&mut [3, 0, 0, 0, 9, 1].as_slice()).is_err());
    assert!(read(&mut [3, 255, 255, 255, 255].as_slice()).is_err());
    let said = skip_to_mark(&mut b"sh: devforge-server: not found\n".as_slice());
    assert_eq!(said, Err("sh: devforge-server: not found".into()));
}

#[test]
fn a_file_keeps_its_line_breaks() {
    let head = FileHead {
        id: 7,
        mime: Some("text/css".into()),
        policy: None,
    };
    let frame = file_frame(&head, b"a\nb").expect("frame");
    assert_eq!(
        split_file(&frame).expect("file"),
        (head, b"a\nb".as_slice())
    );
}
