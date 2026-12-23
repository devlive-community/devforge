use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::json;

use super::Site;
use crate::headless::Headless;

fn ask(address: &str, request: &str) -> String {
    let mut stream = TcpStream::connect(address).expect("connect");
    stream.write_all(request.as_bytes()).expect("ask");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("answer");
    answer
}

#[test]
fn only_the_page_it_served_reaches_the_core() {
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let page = tempfile::tempdir().expect("page");
    std::fs::write(page.path().join("index.html"), "<head></head>").expect("page");
    let (host, _) =
        Headless::start(home.path(), &[], &json!({ "appearance.language": "en" })).expect("start");
    let site = Site::new(host, page.path(), project.path(), None).expect("site");
    let address = format!("127.0.0.1:{}", site.port);
    let token = site.token.clone();
    std::thread::spawn(move || site.serve());

    let get = |path: &str, host: &str| {
        ask(
            &address,
            &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"),
        )
    };
    assert!(get("/", &address).contains("__DEVFORGE_BOOT__"));
    assert!(get("/", "example.com").starts_with("HTTP/1.1 403"));
    assert!(get("/../secret", &address).starts_with("HTTP/1.1 404"));
    assert!(get("/none.js", &address).starts_with("HTTP/1.1 404"));
    let send = |token: &str| {
        let head = format!("POST /send HTTP/1.1\r\nHost: {address}\r\nX-Token: {token}\r\n");
        ask(&address, &format!("{head}Content-Length: 2\r\n\r\n{{}}"))
    };
    assert!(send("guess").starts_with("HTTP/1.1 403"));
    // Known, but the page has not connected yet.
    assert!(send(&token).starts_with("HTTP/1.1 400"));
}
