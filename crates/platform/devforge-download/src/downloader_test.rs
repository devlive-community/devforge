use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use devforge_base::CancellationToken;

use super::{
    DownloadConfig, DownloadRequest, Downloaded, Downloader, PartState, content_range, write_state,
};
use crate::{Algorithm, Checksum, Hasher, MirrorRule, Mirrors, NetworkConfig, ProxyConfig};

/// What the test server does.
#[derive(Debug, Default)]
struct Behavior {
    body: Vec<u8>,
    etag: Option<String>,
    /// Answers `Range` requests (honouring `If-Range`).
    ranges: bool,
    /// Every request is answered with this status and no body.
    status: Option<u16>,
    /// The next responses that fail with 503.
    failures: AtomicUsize,
    /// Closes the next full or partial response after this many body bytes.
    drop_after: Mutex<Option<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Hit {
    /// The request target: a path, or a whole URL when the server acts as a proxy.
    target: String,
    range: Option<String>,
    if_range: Option<String>,
}

struct Server {
    url: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Server {
    fn start(behavior: Behavior) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let url = format!("http://{}/file.bin", listener.local_addr().expect("addr"));
        let hits = Arc::new(Mutex::new(Vec::new()));
        let behavior = Arc::new(behavior);
        let log = Arc::clone(&hits);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let behavior = Arc::clone(&behavior);
                let log = Arc::clone(&log);
                thread::spawn(move || serve(stream, &behavior, &log));
            }
        });
        Self { url, hits }
    }

    fn hits(&self) -> Vec<Hit> {
        self.hits.lock().expect("hits").clone()
    }
}

fn serve(stream: TcpStream, behavior: &Behavior, hits: &Mutex<Vec<Hit>>) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut hit = Hit::default();
    let mut first = true;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if std::mem::take(&mut first) {
            let mut words = line.split(' ');
            let method = words.next().unwrap_or_default();
            let target = words.next().unwrap_or_default();
            hit.target = if method == "CONNECT" {
                format!("CONNECT {target}")
            } else {
                target.to_string()
            };
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "range" => hit.range = Some(value.trim().to_string()),
                "if-range" => hit.if_range = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    hits.lock().expect("hits").push(hit.clone());
    let mut out = stream;
    if hit.target.starts_with("CONNECT ") {
        // Acting as a proxy: open the tunnel, then answer the request sent through it.
        let _ = out.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
        return serve(out, behavior, hits);
    }
    if let Some(status) = behavior.status {
        let _ = write!(
            out,
            "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    }
    if behavior
        .failures
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
        .is_ok()
    {
        let _ = write!(
            out,
            "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    }
    let len = behavior.body.len();
    let start = hit
        .range
        .as_deref()
        .filter(|_| behavior.ranges)
        .filter(|_| hit.if_range.is_none() || hit.if_range == behavior.etag)
        .and_then(|r| {
            r.strip_prefix("bytes=")?
                .strip_suffix('-')?
                .parse::<usize>()
                .ok()
        });
    let mut head = match start {
        Some(start) => format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{len}\r\nContent-Length: {}\r\n",
            len - 1,
            len - start
        ),
        None => format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\n"),
    };
    if let Some(etag) = &behavior.etag {
        head.push_str(&format!("ETag: {etag}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let body = &behavior.body[start.unwrap_or(0)..];
    let cut = behavior.drop_after.lock().expect("drop").take();
    let _ = out.write_all(head.as_bytes());
    let _ = out.write_all(&body[..cut.unwrap_or(body.len()).min(body.len())]);
    let _ = out.flush();
}

fn body(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 % 251) as u8).collect()
}

fn sha256(bytes: &[u8]) -> Checksum {
    let mut hasher = Hasher::new(Algorithm::Sha256);
    hasher.update(bytes);
    Checksum::new(Algorithm::Sha256, &hasher.finish()).expect("checksum")
}

fn quick(attempts: u32) -> Downloader {
    with(DownloadConfig {
        attempts,
        ..DownloadConfig::default()
    })
}

fn with(config: DownloadConfig) -> Downloader {
    Downloader::new(DownloadConfig {
        retry_delay: Duration::from_millis(5),
        ..config
    })
    .expect("downloader")
}

/// The `Range` headers of the requests.
fn ranges(server: &Server) -> Vec<Option<String>> {
    server.hits().into_iter().map(|hit| hit.range).collect()
}

fn fetch(downloader: &Downloader, request: &DownloadRequest) -> devforge_base::Result<Downloaded> {
    downloader.download(request, &CancellationToken::new(), &mut |_| {})
}

fn leftovers(dest: &Path) -> (bool, bool) {
    (
        Downloader::part_path(dest).exists(),
        dest.with_file_name(format!(
            "{}.part.json",
            dest.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
        ))
        .exists(),
    )
}

#[test]
fn a_file_is_downloaded_and_verified() {
    let data = body(300_000);
    let server = Server::start(Behavior {
        body: data.clone(),
        etag: Some("\"v1\"".into()),
        ranges: true,
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("jdk").join("jdk.tar.gz");
    let request = DownloadRequest::new(&server.url, &dest)
        .checksum(sha256(&data))
        .size(300_000);

    let mut seen = Vec::new();
    let done = quick(1)
        .download(&request, &CancellationToken::new(), &mut |p| seen.push(p))
        .expect("download");
    assert_eq!(done.size, 300_000);
    assert_eq!((done.resumed_from, done.cached), (0, false));
    assert_eq!(fs::read(&dest).expect("read"), data);
    assert_eq!(leftovers(&dest), (false, false), "partial files are gone");
    let last = seen.last().expect("progress");
    assert_eq!((last.downloaded, last.total), (300_000, Some(300_000)));
    assert_eq!(ranges(&server), [None]);

    let again = fetch(&quick(1), &request).expect("again");
    assert!(again.cached, "a verified file is not fetched again");
    assert_eq!(server.hits().len(), 1);
}

#[test]
fn a_dropped_connection_resumes_where_it_stopped() {
    let data = body(200_000);
    let server = Server::start(Behavior {
        body: data.clone(),
        etag: Some("\"v1\"".into()),
        ranges: true,
        drop_after: Mutex::new(Some(80_000)),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    let request = DownloadRequest::new(&server.url, &dest).checksum(sha256(&data));

    fetch(&quick(3), &request).expect("download");
    assert_eq!(fs::read(&dest).expect("read"), data);
    let hits = server.hits();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[1].range.as_deref(), Some("bytes=80000-"));
    assert_eq!(hits[1].if_range.as_deref(), Some("\"v1\""));
}

#[test]
fn a_later_run_resumes_what_an_earlier_one_left() {
    let data = body(200_000);
    let server = Server::start(Behavior {
        body: data.clone(),
        etag: Some("\"v1\"".into()),
        ranges: true,
        drop_after: Mutex::new(Some(50_000)),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    let request = DownloadRequest::new(&server.url, &dest).checksum(sha256(&data));

    let error = fetch(&quick(1), &request).expect_err("dropped");
    assert_eq!(error.code(), "download.network");
    assert_eq!(
        fs::metadata(Downloader::part_path(&dest))
            .expect("part")
            .len(),
        50_000
    );

    let done = fetch(&quick(1), &request).expect("resumed");
    assert_eq!(done.resumed_from, 50_000);
    assert_eq!(fs::read(&dest).expect("read"), data);
}

#[test]
fn a_server_without_ranges_or_a_changed_file_starts_over() {
    for (ranges, etag) in [(false, "\"v1\""), (true, "\"v2\"")] {
        let data = body(120_000);
        let server = Server::start(Behavior {
            body: data.clone(),
            etag: Some(etag.into()),
            ranges,
            ..Behavior::default()
        });
        let temp = tempfile::tempdir().expect("temp");
        let dest = temp.path().join("file.bin");
        fs::write(Downloader::part_path(&dest), vec![0xAA; 40_000]).expect("part");
        let state = PartState {
            url: server.url.clone(),
            validator: Some("\"v1\"".into()),
            total: Some(120_000),
        };
        write_state(&Downloader::state_path(&dest), &state).expect("state");

        fetch(
            &quick(1),
            &DownloadRequest::new(&server.url, &dest).checksum(sha256(&data)),
        )
        .expect("download");
        assert_eq!(
            fs::read(&dest).expect("read"),
            data,
            "ranges {ranges}, etag {etag}"
        );
        assert_eq!(server.hits()[0].range.as_deref(), Some("bytes=40000-"));
    }
}

#[test]
fn a_partial_file_without_a_validator_is_not_resumed() {
    let data = body(10_000);
    let server = Server::start(Behavior {
        body: data.clone(),
        ranges: true,
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    fs::write(Downloader::part_path(&dest), vec![0xAA; 4_000]).expect("part");

    fetch(&quick(1), &DownloadRequest::new(&server.url, &dest)).expect("download");
    assert_eq!(fs::read(&dest).expect("read"), data);
    assert_eq!(ranges(&server), [None]);
}

#[test]
fn a_checksum_mismatch_throws_the_file_away() {
    let server = Server::start(Behavior {
        body: body(5_000),
        etag: Some("\"v1\"".into()),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    let request = DownloadRequest::new(&server.url, &dest).checksum(sha256(b"something else"));

    let error = fetch(&quick(3), &request).expect_err("mismatch");
    assert_eq!(error.code(), "download.checksum-mismatch");
    assert!(error.param("url").is_some());
    assert!(!dest.exists());
    assert_eq!(leftovers(&dest), (false, false));
    assert_eq!(server.hits().len(), 1, "not retried");
}

#[test]
fn a_size_mismatch_throws_the_file_away() {
    let server = Server::start(Behavior {
        body: body(5_000),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    let error = fetch(
        &quick(1),
        &DownloadRequest::new(&server.url, &dest).size(6_000),
    )
    .expect_err("size");
    assert_eq!(error.code(), "download.size-mismatch");
    assert!(!dest.exists());
    assert_eq!(leftovers(&dest), (false, false));
}

#[test]
fn server_errors_are_retried_and_client_errors_are_not() {
    let data = body(1_000);
    let busy = Server::start(Behavior {
        body: data.clone(),
        failures: AtomicUsize::new(2),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    fetch(&quick(3), &DownloadRequest::new(&busy.url, &dest)).expect("third time");
    assert_eq!(busy.hits().len(), 3);
    assert_eq!(fs::read(&dest).expect("read"), data);

    let gone = Server::start(Behavior {
        status: Some(404),
        ..Behavior::default()
    });
    let error = fetch(
        &quick(3),
        &DownloadRequest::new(&gone.url, temp.path().join("gone")),
    )
    .expect_err("404");
    assert_eq!(error.code(), "download.http-status");
    assert_eq!(
        error.param("status").map(ToString::to_string).as_deref(),
        Some("404")
    );
    assert_eq!(gone.hits().len(), 1);

    let down = Server::start(Behavior {
        status: Some(503),
        ..Behavior::default()
    });
    let error = fetch(
        &quick(2),
        &DownloadRequest::new(&down.url, temp.path().join("down")),
    )
    .expect_err("503");
    assert_eq!(error.code(), "download.http-status");
    assert_eq!(down.hits().len(), 2, "gives up after the attempts");
}

#[test]
fn a_cancel_keeps_the_partial_file_for_later() {
    let data = body(400_000);
    let server = Server::start(Behavior {
        body: data.clone(),
        etag: Some("\"v1\"".into()),
        ranges: true,
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    let request = DownloadRequest::new(&server.url, &dest).checksum(sha256(&data));
    let slow = with(DownloadConfig {
        rate_limit: Some(1_000_000),
        ..DownloadConfig::default()
    });

    let cancel = CancellationToken::new();
    let error = slow
        .download(&request, &cancel, &mut |p| {
            if p.downloaded > 0 {
                cancel.cancel();
            }
        })
        .expect_err("cancelled");
    assert!(error.is_cancelled());
    let kept = fs::metadata(Downloader::part_path(&dest))
        .expect("part")
        .len();
    assert!(kept > 0 && kept < 400_000, "kept {kept}");

    let done = fetch(&quick(1), &request).expect("resume");
    assert_eq!(done.resumed_from, kept);
    assert_eq!(fs::read(&dest).expect("read"), data);
}

#[test]
fn the_rate_limit_slows_the_download_down() {
    let data = body(200_000);
    let server = Server::start(Behavior {
        body: data,
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let limited = with(DownloadConfig {
        rate_limit: Some(1_000_000),
        ..DownloadConfig::default()
    });
    let began = Instant::now();
    fetch(
        &limited,
        &DownloadRequest::new(&server.url, temp.path().join("file.bin")),
    )
    .expect("download");
    assert!(
        began.elapsed() >= Duration::from_millis(150),
        "took {:?}",
        began.elapsed()
    );
}

#[test]
fn content_ranges_are_parsed() {
    assert_eq!(content_range("bytes 100-199/200"), Some((100, Some(200))));
    assert_eq!(content_range("bytes 0-9/*"), Some((0, None)));
    assert_eq!(content_range("items 0-9/10"), None);
    assert_eq!(content_range("bytes */200"), None);
}

/// Needs the network: `cargo test -p devforge-download -- --ignored`.
#[test]
#[ignore = "needs the network"]
fn a_file_is_downloaded_over_https() {
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("maven.sha512");
    let url = "https://archive.apache.org/dist/maven/maven-3/3.9.9/binaries/apache-maven-3.9.9-bin.tar.gz.sha512";
    let done = fetch(&quick(2), &DownloadRequest::new(url, &dest)).expect("https");
    let text = fs::read_to_string(&dest).expect("read");
    Checksum::from_file_text(Algorithm::Sha512, &text).expect("a sha512 checksum file");
    assert_eq!(done.size, text.len() as u64);
}

fn rule(from: &str, to: &str) -> MirrorRule {
    MirrorRule {
        from: from.into(),
        to: to.into(),
    }
}

#[test]
fn a_mirror_serves_the_download_and_the_original_is_the_fallback() {
    let data = body(20_000);
    let origin = Server::start(Behavior {
        body: data.clone(),
        ..Behavior::default()
    });
    let mirror = Server::start(Behavior {
        body: data.clone(),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let origin_base = origin.url.trim_end_matches("file.bin").to_string();
    let mirror_base = format!("{}cache/", mirror.url.trim_end_matches("file.bin"));
    let mirrors = Mirrors {
        custom: vec![rule(&origin_base, &mirror_base)],
        ..Mirrors::default()
    };
    let downloader = with(DownloadConfig {
        mirrors: mirrors.clone(),
        ..DownloadConfig::default()
    });

    let done = fetch(
        &downloader,
        &DownloadRequest::new(&origin.url, temp.path().join("a")),
    )
    .expect("mirror");
    assert!(done.mirror);
    assert_eq!(done.url, format!("{mirror_base}file.bin"));
    assert_eq!(mirror.hits()[0].target, "/cache/file.bin");
    assert!(origin.hits().is_empty());

    let gone = Server::start(Behavior {
        status: Some(404),
        ..Behavior::default()
    });
    let mirrors = Mirrors {
        custom: vec![rule(&origin_base, gone.url.trim_end_matches("file.bin"))],
        ..Mirrors::default()
    };
    let downloader = with(DownloadConfig {
        mirrors,
        ..DownloadConfig::default()
    });
    let done = fetch(
        &downloader,
        &DownloadRequest::new(&origin.url, temp.path().join("b")),
    )
    .expect("fallback");
    assert!(!done.mirror, "the original served it");
    assert_eq!(gone.hits().len(), 1);
    assert_eq!(fs::read(temp.path().join("b")).expect("read"), data);
}

#[test]
fn mirrors_only_never_falls_back_to_the_original() {
    let origin = Server::start(Behavior {
        body: body(1_000),
        ..Behavior::default()
    });
    let gone = Server::start(Behavior {
        status: Some(404),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let origin_base = origin.url.trim_end_matches("file.bin").to_string();
    let only = |custom: Vec<MirrorRule>| {
        with(DownloadConfig {
            mirrors: Mirrors {
                custom,
                only: true,
                ..Mirrors::default()
            },
            ..DownloadConfig::default()
        })
    };

    let error = fetch(
        &only(vec![rule(
            &origin_base,
            gone.url.trim_end_matches("file.bin"),
        )]),
        &DownloadRequest::new(&origin.url, temp.path().join("a")),
    )
    .expect_err("mirror failed");
    assert_eq!(error.code(), "download.http-status");
    let error = fetch(
        &only(Vec::new()),
        &DownloadRequest::new(&origin.url, temp.path().join("b")),
    )
    .expect_err("no rule");
    assert_eq!(error.code(), "download.no-mirror");
    assert!(origin.hits().is_empty());
}

#[test]
fn a_bad_file_from_a_preset_mirror_falls_back_to_the_original() {
    let data = body(3_000);
    let origin = Server::start(Behavior {
        body: data.clone(),
        ..Behavior::default()
    });
    let tampered = Server::start(Behavior {
        body: body(2_000),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let mirrors = Mirrors {
        preset: vec![rule(
            origin.url.trim_end_matches("file.bin"),
            tampered.url.trim_end_matches("file.bin"),
        )],
        ..Mirrors::default()
    };
    let downloader = with(DownloadConfig {
        mirrors,
        ..DownloadConfig::default()
    });

    let unverified = fetch(
        &downloader,
        &DownloadRequest::new(&origin.url, temp.path().join("a")),
    )
    .expect("no checksum");
    assert!(!unverified.mirror, "presets only serve verified downloads");
    assert!(tampered.hits().is_empty());

    let done = fetch(
        &downloader,
        &DownloadRequest::new(&origin.url, temp.path().join("b")).checksum(sha256(&data)),
    )
    .expect("verified");
    assert!(!done.mirror);
    assert_eq!(tampered.hits().len(), 1);
    assert_eq!(fs::read(temp.path().join("b")).expect("read"), data);
}

#[test]
fn downloads_go_through_the_proxy_except_for_bypassed_hosts() {
    let data = body(4_000);
    let proxy = Server::start(Behavior {
        body: data.clone(),
        ..Behavior::default()
    });
    let proxy_url = proxy.url.trim_end_matches("/file.bin").to_string();
    let temp = tempfile::tempdir().expect("temp");
    let through = |no_proxy: Vec<String>| {
        with(DownloadConfig {
            attempts: 1,
            network: NetworkConfig {
                proxy: ProxyConfig::Manual {
                    url: proxy_url.clone(),
                    no_proxy,
                },
                ca_files: Vec::new(),
            },
            ..DownloadConfig::default()
        })
    };

    let url = "http://downloads.example.invalid/jdk/file.bin";
    fetch(
        &through(Vec::new()),
        &DownloadRequest::new(url, temp.path().join("a")),
    )
    .expect("proxied");
    let targets: Vec<String> = proxy.hits().into_iter().map(|hit| hit.target).collect();
    assert_eq!(
        targets,
        ["CONNECT downloads.example.invalid:80", "/jdk/file.bin"],
        "tunnelled"
    );
    assert_eq!(fs::read(temp.path().join("a")).expect("read"), data);

    let error = fetch(
        &through(vec![".example.invalid".into()]),
        &DownloadRequest::new(url, temp.path().join("b")),
    )
    .expect_err("direct");
    assert_eq!(error.code(), "download.network");
    assert_eq!(proxy.hits().len(), 2, "bypassed");
}

#[test]
fn an_invalid_proxy_or_certificate_file_is_reported() {
    let config = |network| DownloadConfig {
        network,
        ..DownloadConfig::default()
    };
    let error = Downloader::new(config(NetworkConfig {
        proxy: ProxyConfig::Manual {
            url: "ftp://user:secret@proxy:21".into(),
            no_proxy: Vec::new(),
        },
        ca_files: Vec::new(),
    }))
    .expect_err("proxy");
    assert_eq!(error.code(), "download.proxy-invalid");
    assert!(
        !error.to_string().contains("secret"),
        "no password in errors"
    );

    let temp = tempfile::tempdir().expect("temp");
    let missing = temp.path().join("missing.pem");
    let error = Downloader::new(config(NetworkConfig {
        proxy: ProxyConfig::None,
        ca_files: vec![missing],
    }))
    .expect_err("missing");
    assert_eq!(error.code(), "download.ca-unreadable");
    let junk = temp.path().join("junk.pem");
    fs::write(&junk, "not a certificate").expect("write");
    let error = Downloader::new(config(NetworkConfig {
        proxy: ProxyConfig::None,
        ca_files: vec![junk],
    }))
    .expect_err("junk");
    assert_eq!(error.code(), "download.ca-invalid");
}

#[test]
fn a_probe_reports_the_status_and_the_proxy() {
    let server = Server::start(Behavior {
        body: body(10),
        ranges: true,
        etag: Some("\"v\"".into()),
        ..Behavior::default()
    });
    let probe = quick(1).probe(&server.url).expect("probe");
    assert_eq!(
        (probe.status, probe.proxy),
        (200, None),
        "this server answers ranges it understands only"
    );
    assert_eq!(ranges(&server), [Some("bytes=0-0".to_string())]);

    let gone = Server::start(Behavior {
        status: Some(404),
        ..Behavior::default()
    });
    assert_eq!(
        quick(1).probe(&gone.url).expect_err("404").code(),
        "download.http-status"
    );

    let proxy = Server::start(Behavior {
        body: body(10),
        ..Behavior::default()
    });
    let through = with(DownloadConfig {
        network: NetworkConfig {
            proxy: ProxyConfig::Manual {
                url: proxy.url.trim_end_matches("/file.bin").to_string(),
                no_proxy: Vec::new(),
            },
            ca_files: Vec::new(),
        },
        ..DownloadConfig::default()
    });
    let probe = through
        .probe("http://repo.example.invalid/")
        .expect("through the proxy");
    assert_eq!(
        probe.proxy.as_deref(),
        proxy
            .url
            .trim_start_matches("http://")
            .strip_suffix("/file.bin")
    );
}

#[test]
fn a_small_read_is_tried_again_when_the_server_is_busy() {
    let busy = Server::start(Behavior {
        body: b"{}".to_vec(),
        failures: AtomicUsize::new(2),
        ..Behavior::default()
    });
    let read = quick(3).read_small(&busy.url, 1024).expect("third time");
    assert_eq!(read.body, b"{}");
    assert_eq!(busy.hits().len(), 3);

    let down = Server::start(Behavior {
        status: Some(503),
        ..Behavior::default()
    });
    let error = quick(2).read_small(&down.url, 1024).expect_err("503");
    assert_eq!(error.code(), "download.http-status");
    assert_eq!(down.hits().len(), 2, "gives up after the attempts");
}

#[test]
fn small_documents_are_read_whole_up_to_a_limit() {
    let server = Server::start(Behavior {
        body: b"{\"ok\":true}".to_vec(),
        ..Behavior::default()
    });
    let read = quick(1).read_small(&server.url, 1024).expect("read");
    assert_eq!(read.status, 200);
    assert_eq!(read.body, b"{\"ok\":true}");

    let error = quick(1).read_small(&server.url, 4).expect_err("too large");
    assert_eq!(error.code(), "download.too-large");

    let gone = Server::start(Behavior {
        status: Some(404),
        ..Behavior::default()
    });
    let error = quick(1).read_small(&gone.url, 1024).expect_err("404");
    assert_eq!(error.code(), "download.http-status");
}

/// Answers every request with its own method, target, headers and body, as `201 Made`.
fn echo() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().expect("clone"));
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                let answer = format!("{head}\n{}", String::from_utf8_lossy(&body));
                let mut out = stream;
                let _ = write!(
                    out,
                    "HTTP/1.1 201 Made\r\nX-Echo: yes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
            });
        }
    });
    url
}

#[test]
fn requests_are_sent_as_written_and_any_status_answered() {
    let url = echo();
    let request = crate::HttpRequest {
        method: "PATCH".into(),
        url: format!("{url}/users/1?x=y"),
        headers: vec![
            ("Content-Type".into(), "application/json".into()),
            ("X-Token".into(), "t".into()),
        ],
        body: Some(b"{\"name\":\"a\"}".to_vec()),
        ..Default::default()
    };
    let response = quick(1).send(&request, 1 << 20).expect("send");
    assert_eq!(
        (response.status, response.reason.as_str()),
        (201, "Created")
    );
    assert!(
        response
            .headers
            .contains(&("x-echo".to_string(), "yes".to_string()))
    );
    let text = String::from_utf8_lossy(&response.body);
    assert!(text.starts_with("PATCH /users/1?x=y HTTP/1.1"), "{text}");
    assert!(text.to_ascii_lowercase().contains("x-token: t"));
    assert!(text.ends_with("{\"name\":\"a\"}"));
    assert!(!response.truncated);
    let short = quick(1)
        .send(
            &crate::HttpRequest {
                method: "GET".into(),
                url,
                ..Default::default()
            },
            8,
        )
        .expect("short");
    assert!(short.truncated);
    assert_eq!(short.body.len(), 8);
    let bad = crate::HttpRequest {
        method: "GE T".into(),
        url: "http://127.0.0.1:1/".into(),
        ..Default::default()
    };
    assert_eq!(
        quick(1).send(&bad, 8).expect_err("bad").code(),
        "download.request-invalid"
    );
}

/// A server answering one request with `pieces` of a chunked body, `pause` apart.
fn trickle(pieces: Vec<&'static str>, pause: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(stream.try_clone().expect("clone"));
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
            line.clear();
        }
        let mut out = stream;
        let _ = write!(
            out,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n"
        );
        for piece in pieces {
            if write!(out, "{:x}\r\n{piece}\r\n", piece.len())
                .and_then(|()| out.flush())
                .is_err()
            {
                return;
            }
            thread::sleep(pause);
        }
        let _ = write!(out, "0\r\n\r\n");
    });
    url
}

#[test]
fn a_stream_hands_on_the_body_as_it_arrives() {
    let url = trickle(
        vec!["data: a\n\n", "data: b\n\n"],
        Duration::from_millis(50),
    );
    let mut status = 0;
    let mut pieces: Vec<(Instant, Vec<u8>)> = Vec::new();
    let streamed = quick(1)
        .stream(
            &crate::HttpRequest {
                method: "POST".into(),
                url,
                body: Some(b"{}".to_vec()),
                ..Default::default()
            },
            Duration::from_secs(10),
            &CancellationToken::new(),
            &mut |head| status = head.status,
            &mut |piece| pieces.push((Instant::now(), piece.to_vec())),
        )
        .expect("stream");
    assert_eq!(status, 200);
    let text: Vec<u8> = pieces.iter().flat_map(|(_, p)| p.clone()).collect();
    assert_eq!(text, b"data: a\n\ndata: b\n\n");
    assert!(pieces.len() >= 2, "read as it came: {}", pieces.len());
    assert_eq!(streamed.bytes, 18);
    assert!(!streamed.cancelled);
}

#[test]
fn a_cancelled_stream_stops_reading() {
    let url = trickle(vec!["data: a\n\n"; 50], Duration::from_millis(20));
    let token = CancellationToken::new();
    let mut seen = 0;
    let streamed = quick(1)
        .stream(
            &crate::HttpRequest {
                method: "GET".into(),
                url,
                ..Default::default()
            },
            Duration::from_secs(10),
            &token,
            &mut |_| {},
            &mut |_| {
                seen += 1;
                if seen == 2 {
                    token.cancel();
                }
            },
        )
        .expect("stream");
    assert!(streamed.cancelled);
    assert!(seen < 50);
}

#[test]
fn a_stream_longer_than_its_limit_fails() {
    let url = trickle(vec!["data: a\n\n"; 20], Duration::from_millis(50));
    let error = quick(1)
        .stream(
            &crate::HttpRequest {
                method: "GET".into(),
                url,
                ..Default::default()
            },
            Duration::from_millis(200),
            &CancellationToken::new(),
            &mut |_| {},
            &mut |_| {},
        )
        .expect_err("timeout");
    assert_eq!(error.code(), "download.network");
}

#[test]
fn two_downloads_of_one_file_take_turns() {
    let data = body(400_000);
    let server = Server::start(Behavior {
        body: data.clone(),
        ..Behavior::default()
    });
    let temp = tempfile::tempdir().expect("temp");
    let dest = temp.path().join("file.bin");
    // Slow enough for the others to come while the first one runs.
    let slow = with(DownloadConfig {
        rate_limit: Some(1_000_000),
        ..DownloadConfig::default()
    });
    let request = DownloadRequest::new(&server.url, &dest)
        .size(400_000)
        .checksum(sha256(&data));
    thread::scope(|scope| {
        let running: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| fetch(&slow, &request)))
            .collect();
        for one in running {
            one.join().expect("thread").expect("downloaded");
        }
    });
    assert_eq!(server.hits().len(), 1, "the others use what the first got");
    assert_eq!(fs::read(&dest).expect("read"), data);
    assert_eq!(leftovers(&dest), (false, false));
}

/// Answers every request with a redirect to `location`; how many it got.
fn leading_to(location: String) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            let mut lines = BufReader::new(stream.try_clone().expect("clone")).lines();
            while lines
                .next()
                .is_some_and(|line| line.is_ok_and(|l| !l.is_empty()))
            {}
            let _ = write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            );
        }
    });
    (format!("http://localhost:{port}/"), asked)
}

#[test]
fn pages_of_this_computer_are_read_only_where_the_user_allows_it() {
    let server = Server::start(Behavior {
        body: b"secret".to_vec(),
        ..Behavior::default()
    });
    let reader = quick(1);
    let allowed = |hosts: &[&str]| hosts.iter().map(ToString::to_string).collect::<Vec<_>>();
    let error = reader
        .read_public(&server.url, 100, &[])
        .expect_err("this computer");
    assert_eq!(error.code(), "download.address-private");
    assert!(server.hits().is_empty());
    let read = reader.read_public(&server.url, 100, &allowed(&["127.0.0.1"]));
    assert_eq!(read.expect("allowed").body, b"secret");
    let long = reader.read_public(&server.url, 3, &allowed(&["127.0.0.1"]));
    assert_eq!(long.expect_err("long").code(), "download.too-large");

    // What an address leads to is looked at as well.
    let (link, asked) = leading_to(server.url.clone());
    let error = reader
        .read_public(&link, 100, &allowed(&["localhost"]))
        .expect_err("led to this computer");
    assert_eq!(error.code(), "download.address-private");
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(server.hits().len(), 2);
    let read = reader.read_public(&link, 100, &allowed(&["localhost", "127.0.0.1"]));
    assert_eq!(read.expect("both allowed").body, b"secret");
    let (round, asked) = leading_to("/again".into());
    let error = reader
        .read_public(&round, 100, &allowed(&["localhost"]))
        .expect_err("round and round");
    assert_eq!(error.code(), "download.network");
    assert_eq!(asked.load(Ordering::SeqCst), 11);
}

/// A name of the internet that leads home is refused before anything is sent.
#[test]
fn a_public_name_with_a_private_address_is_refused() {
    use ureq::unversioned::resolver::Resolver;
    use ureq::unversioned::transport::{NextTimeout, time::Duration as Limit};

    let limit = NextTimeout {
        after: Limit::from_secs(5),
        reason: ureq::Timeout::Resolve,
        per_read: None,
        per_write: None,
    };
    let uri = "http://localhost/".parse().expect("uri");
    let found =
        crate::public::PublicOnly::default().resolve(&uri, &ureq::config::Config::default(), limit);
    assert!(found.is_err_and(|error| crate::public::is_refusal(&error)));
}
