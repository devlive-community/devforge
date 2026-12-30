use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::window::head;
use super::*;

fn ask(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream.write_all(request.as_bytes()).expect("ask");
    let mut said = String::new();
    stream.read_to_string(&mut said).expect("answer");
    said
}

fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    (listener, port)
}

#[test]
fn the_browser_s_visit_is_answered_from_the_other_computer() {
    // There: who waits for the sign-in.
    let (there, port) = listener();
    std::thread::spawn(move || {
        for mut stream in there.incoming().flatten() {
            let request = head(&mut stream).expect("request");
            assert!(request.contains("state=mine"), "{request}");
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nthanks");
        }
    });
    let door = Arc::new(Door::default());
    let window = Arc::clone(&door);
    door.open(port, || {
        window.hear(Visit::Waiting { port });
        Ok(())
    })
    .expect("open");
    // Here: the window, at a port of its own as both are one computer.
    let (here, at) = listener();
    let ended = Arc::new(AtomicBool::new(false));
    let waiting = {
        let (door, ended) = (Arc::clone(&door), Arc::clone(&ended));
        std::thread::spawn(move || {
            let pass = |request| {
                let came = Visit::Came {
                    id: 1,
                    port,
                    request,
                };
                door.hear(came).map(|answer| answer.response)
            };
            wait(&here, || ended.load(Ordering::SeqCst), pass);
        })
    };
    let other = ask(at, "GET /favicon.ico HTTP/1.1\r\n\r\n");
    assert!(other.starts_with("HTTP/1.1 404"), "{other}");
    let said = ask(at, "GET /callback?code=1&state=mine HTTP/1.1\r\n\r\n");
    assert!(said.ends_with("thanks"), "{said}");
    waiting.join().expect("it waits no longer");
}

#[test]
fn only_the_port_of_the_sign_in_is_reached() {
    let door = Door::default();
    let (_there, port) = listener();
    let request = "GET /callback?x=1 HTTP/1.1\r\n\r\n".to_string();
    let came = |port| Visit::Came {
        id: 7,
        port,
        request: request.clone(),
    };
    let nothing = Some(Answer {
        id: 7,
        response: String::new(),
    });
    assert_eq!(door.hear(came(port)), nothing);
    let refused = door.open(port, || {
        door.hear(Visit::Taken { port });
        Ok(())
    });
    assert_eq!(refused.expect_err("taken").code(), "mcp.sign-in-port");
    assert_eq!(door.hear(came(port)), nothing);
}
