use std::sync::Mutex;

use devforge_base::{Error, Result};

use super::{Spool, Upload, send_pending};

#[derive(Default)]
struct Sent {
    seen: Mutex<Vec<(String, Vec<u8>)>>,
    fail_after: Option<usize>,
}

impl Upload for Sent {
    fn send(&self, kind: &str, body: &[u8]) -> Result<()> {
        let mut seen = self.seen.lock().expect("lock");
        if self.fail_after.is_some_and(|n| seen.len() >= n) {
            return Err(Error::new("download.network"));
        }
        seen.push((kind.to_string(), body.to_vec()));
        Ok(())
    }
}

#[test]
fn sends_waiting_reports_oldest_first() {
    let dir = tempfile::tempdir().expect("dir");
    let spool = Spool::new(dir.path().join("spool"));
    spool.put("usage", b"u2", 20).expect("put");
    spool.put("usage", b"u1", 10).expect("put");
    spool.put("crash", b"c1", 15).expect("put");
    spool.put("crash", b"c2", 15).expect("put same time");
    assert_eq!(spool.pending().len(), 4);

    // Crashes not agreed to are dropped, not sent.
    let sent = Sent::default();
    assert_eq!(
        send_pending(&spool, &sent, |kind| kind == "usage").expect("send"),
        2
    );
    let seen = sent.seen.lock().expect("lock").clone();
    assert_eq!(
        seen,
        [
            ("usage".to_string(), b"u1".to_vec()),
            ("usage".to_string(), b"u2".to_vec())
        ]
    );
    assert!(spool.pending().is_empty());
}

#[test]
fn keeps_what_could_not_be_sent() {
    let dir = tempfile::tempdir().expect("dir");
    let spool = Spool::new(dir.path().to_path_buf());
    for at in 0..5 {
        spool.put("usage", b"u", at).expect("put");
    }
    let sent = Sent {
        fail_after: Some(2),
        ..Sent::default()
    };
    assert_eq!(
        send_pending(&spool, &sent, |_| true)
            .expect_err("offline")
            .code(),
        "download.network"
    );
    assert_eq!(spool.pending().len(), 3);
    spool.prune(1);
    assert_eq!(spool.pending().len(), 1);
    spool.clear("usage");
    assert!(spool.pending().is_empty());
}
