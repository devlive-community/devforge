use std::time::Duration;

use serde_json::json;

use super::{Frame, in_proc_pair};
use crate::{Message, RequestId};

#[test]
fn carries_messages_and_binary_frames_both_ways() {
    let (client, server) = in_proc_pair();
    client
        .send(&Message::request(1, "index/status", json!(null)))
        .expect("send");
    server
        .send_binary(RequestId(1), vec![0x92, 1, 2])
        .expect("send");

    assert_eq!(
        server.recv().expect("recv"),
        Message::request(1, "index/status", json!(null))
    );
    assert_eq!(
        client.recv_frame(None).expect("recv"),
        Some(Frame::Binary {
            id: RequestId(1),
            bytes: vec![0x92, 1, 2]
        })
    );
    assert_eq!(
        client
            .recv_frame(Some(Duration::from_millis(10)))
            .expect("recv"),
        None
    );
}

#[test]
fn reports_a_closed_peer() {
    let (client, server) = in_proc_pair();
    drop(server);
    assert_eq!(
        client
            .send(&Message::Cancel { id: RequestId(1) })
            .expect_err("closed")
            .code(),
        "protocol.transport.closed"
    );
    assert_eq!(
        client.recv().expect_err("closed").code(),
        "protocol.transport.closed"
    );
}
