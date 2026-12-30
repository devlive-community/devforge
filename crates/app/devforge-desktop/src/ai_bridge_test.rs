use std::io::{Read, Write};

use super::*;

#[test]
fn a_command_reaches_a_port_through_the_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listen");
    let port = listener.local_addr().expect("address").port();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let _ = client.read(&mut [0; 1024]);
            let _ = client.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
        }
    });
    let socket = door(port).expect("door");
    assert_eq!(door(port).expect("again"), socket);
    let mode = std::fs::metadata(&socket)
        .expect("socket")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // What answers is the "proxy", whatever is asked for.
    let line = "test \"$(curl -s -m 5 http://example.test/)\" = hi || exit 9; exit 7";
    let arguments = ["-c", line].map(OsString::from);
    assert_eq!(run(socket, OsStr::new("sh"), &arguments).expect("run"), 7);
}
