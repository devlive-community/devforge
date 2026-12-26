use std::net::TcpListener;

use super::*;

#[test]
fn messages_of_any_size_cross_a_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bound");
    let port = listener.local_addr().expect("address").port();
    let kernel = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accepted");
        let (mut reader, mut writer) = shake(stream, "ROUTER", "").expect("greeted");
        let got = reader.receive().expect("a message");
        writer.0.write_all(&[COMMAND, 5]).expect("a command");
        writer.0.write_all(b"\x04PING").expect("a command");
        writer.send(&got).expect("sent");
        got
    });
    let (mut reader, mut writer) = connect("127.0.0.1", port, "DEALER", "me").expect("connected");
    let sent = vec![b"a".to_vec(), Vec::new(), vec![7; 70_000]];
    writer.send(&sent).expect("sent");
    assert_eq!(reader.receive().expect("a message"), sent);
    assert_eq!(kernel.join().expect("kernel"), sent);
    assert!(reader.receive().is_err(), "it is gone");
}

#[test]
fn another_program_on_the_port_is_told_from_a_kernel() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bound");
    let port = listener.local_addr().expect("address").port();
    let other = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accepted");
        let _ = stream.write_all(&[b'x'; 100]);
        let _ = stream.read(&mut [0; 64]);
    });
    assert!(connect("127.0.0.1", port, "DEALER", "me").is_err());
    other.join().expect("other");
}
