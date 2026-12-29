use super::*;

fn list(hosts: &[&str]) -> Vec<String> {
    hosts.iter().map(ToString::to_string).collect()
}

#[test]
fn a_host_is_allowed_by_its_name_or_the_one_above() {
    let allowed = list(&["Example.com", "*.corp.test"]);
    for host in [
        "example.com",
        "EXAMPLE.com.",
        "a.corp.test",
        "a.b.corp.test",
    ] {
        assert!(allows(&allowed, host), "{host}");
    }
    for host in [
        "a.example.com",
        "corp.test",
        ".corp.test",
        "evilcorp.test",
        "example.com.evil",
    ] {
        assert!(!allows(&allowed, host), "{host}");
    }
}

/// A server that answers every connection with what it was sent, and its port.
fn server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let mut piece = [0; 4096];
            let count = client.read(&mut piece).unwrap_or_default();
            let _ = client.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
            let _ = client.write_all(&piece[..count]);
        }
    });
    port
}

fn ask(proxy: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy)).expect("connect");
    stream.write_all(request.as_bytes()).expect("send");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("read");
    answer
}

#[test]
fn requests_reach_allowed_hosts_only() {
    let target = server();
    let proxy = port(&list(&["localhost"])).expect("proxy");
    assert_eq!(port(&list(&["localhost"])).expect("again"), proxy);
    let answer = ask(
        proxy,
        &format!(
            "GET http://localhost:{target}/a?b HTTP/1.1\r\nHost: other.test\r\nProxy-Connection: keep-alive\r\nX: y\r\n\r\n"
        ),
    );
    assert!(answer.contains("GET /a?b HTTP/1.1\r\n"), "{answer}");
    assert!(answer.contains(&format!("Host: localhost:{target}\r\n")));
    assert!(answer.contains("X: y\r\n"));
    assert!(!answer.contains("other.test") && !answer.contains("Proxy-Connection"));

    let refused = ask(proxy, "GET http://other.test/ HTTP/1.1\r\n\r\n");
    assert!(refused.starts_with("HTTP/1.1 403 "), "{refused}");
    assert!(refused.contains("other.test"));
    let refused = ask(
        proxy,
        &format!("CONNECT 127.0.0.1:{target} HTTP/1.1\r\n\r\n"),
    );
    assert!(refused.starts_with("HTTP/1.1 403 "), "{refused}");
    assert!(ask(proxy, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 400 "));
}

#[test]
fn a_tunnel_passes_on_what_is_sent() {
    let target = server();
    let proxy = port(&list(&["localhost"])).expect("proxy");
    let mut stream = TcpStream::connect(("127.0.0.1", proxy)).expect("connect");
    write!(stream, "CONNECT localhost:{target} HTTP/1.1\r\n\r\n").expect("ask");
    let mut opened = [0; 39];
    stream.read_exact(&mut opened).expect("opened");
    assert!(opened.starts_with(b"HTTP/1.1 200 "));
    stream.write_all(b"anything").expect("send");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("read");
    assert!(answer.ends_with("anything"), "{answer}");
}
