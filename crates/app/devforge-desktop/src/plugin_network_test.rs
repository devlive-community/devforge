use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use devforge_base::PluginId;
use devforge_settings::Layer;
use serde_json::{Value, json};

use super::PluginNetwork;
use crate::downloads::Downloads;
use crate::settings::SettingsService;

fn network(values: &[(&str, Value)]) -> PluginNetwork {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    for (key, value) in values {
        settings
            .settings()
            .set(Layer::User, key, Some(value.clone()))
            .expect(key);
    }
    PluginNetwork::new(Arc::new(Downloads::new(Arc::clone(&settings))), settings)
}

fn plugin() -> PluginId {
    PluginId::parse("org.example.catalog").expect("id")
}

fn grants(list: &[&str]) -> Vec<String> {
    list.iter().map(|g| (*g).to_string()).collect()
}

/// Reads a whole request, however many pieces it comes in; its head, and how long its body is. A
/// connection closed with bytes unread is reset on Windows, and the client then sees no answer.
fn read_request(stream: &mut std::net::TcpStream) -> (String, usize) {
    let mut seen = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        if let Some(end) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&seen[..end]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|n| n.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if seen.len() >= end + 4 + length {
                return (String::from_utf8_lossy(&seen[..end]).into_owned(), length);
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return (String::new(), 0),
            Ok(n) => seen.extend_from_slice(&buffer[..n]),
        }
    }
}

/// Answers every connection with `body` as JSON; returns its base URL.
fn server(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            read_request(&mut stream);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

#[test]
fn hosts_are_granted_literally_by_domain_or_through_a_setting() {
    let net = network(&[("network.noProxy", json!(["https://intranet.corp:8443/x"]))]);
    let p = plugin();
    let allowed = |list: &[&str], url: &str| net.check(&p, &grants(list), url).is_ok();
    assert!(allowed(
        &["api.foojay.io"],
        "https://api.foojay.io/disco/v3.0/packages"
    ));
    assert!(!allowed(&["api.foojay.io"], "https://foojay.io/"));
    assert!(allowed(&["*.example.com"], "https://cdn.example.com/a"));
    assert!(!allowed(&["*.example.com"], "https://example.com/a"));
    assert!(allowed(
        &["@settings:network.noProxy"],
        "https://intranet.corp/a"
    ));
    assert!(!allowed(&[], "https://api.foojay.io/"));
    let denied = net
        .check(&p, &grants(&["a.com"]), "https://b.com/")
        .expect_err("denied");
    assert_eq!(denied.code(), "net.denied");
    let invalid = net
        .check(&p, &grants(&["a.com"]), "file:///etc/passwd")
        .expect_err("not http");
    assert_eq!(invalid.code(), "net.url-invalid");
}

#[test]
fn a_granted_url_is_read_and_others_are_not_contacted() {
    let base = server("{\"result\":[1,2]}");
    let net = network(&[]);
    let read = net
        .fetch(
            &plugin(),
            &grants(&["127.0.0.1"]),
            json!({ "url": format!("{base}/packages") }),
        )
        .expect("fetch");
    assert_eq!(read["status"], 200);
    assert_eq!(read["contentType"], "application/json");
    assert_eq!(read["text"], "{\"result\":[1,2]}");

    let error = net
        .fetch(
            &plugin(),
            &grants(&["127.0.0.1"]),
            json!({ "url": base, "maxBytes": 4 }),
        )
        .expect_err("too large");
    assert_eq!(error.code(), "download.too-large");
    let error = net
        .fetch(
            &plugin(),
            &grants(&["127.0.0.1"]),
            json!({ "url": base, "maxBytes": 0 }),
        )
        .expect_err("no limit");
    assert_eq!(error.code(), "net.limit-invalid");
    let error = net
        .fetch(&plugin(), &grants(&["example.com"]), json!({ "url": base }))
        .expect_err("denied");
    assert_eq!(error.code(), "net.denied");
}

#[test]
fn downloads_stay_inside_the_plugin_data_folder() {
    let net = network(&[]);
    let p = plugin();
    let data = tempfile::tempdir().expect("dir");
    let url = server(r#"{"ok":true}"#);
    let host = url
        .trim_start_matches("http://")
        .split(':')
        .next()
        .expect("host");
    let granted = grants(&[host]);
    for path in ["../escape.bin", "/etc/x", "", "a/../../b"] {
        let error = net
            .download(
                &p,
                &granted,
                Some(data.path()),
                json!({ "url": format!("{url}/f"), "path": path }),
            )
            .expect_err(path);
        assert_eq!(error.code(), "net.path-outside", "{path}");
    }
    let none = net
        .download(&p, &granted, None, json!({ "url": url, "path": "f" }))
        .expect_err("no data folder");
    assert_eq!(none.code(), "net.no-data");
    let algorithm = net
        .download(
            &p,
            &granted,
            Some(data.path()),
            json!({ "url": url, "path": "f", "checksum": { "algorithm": "md5", "value": "00" } }),
        )
        .expect_err("md5");
    assert_eq!(algorithm.code(), "net.checksum-unknown");
}

#[test]
fn a_granted_file_is_downloaded_and_checked() {
    let tasks = Arc::new(crate::tasks::Tasks::new());
    let net = network(&[]).with_tasks(Arc::clone(&tasks));
    let p = plugin();
    let start = json!({ "key": "get", "title": "task.get" });
    tasks.plugin_notification(&p, "task/start", start);
    let data = tempfile::tempdir().expect("dir");
    let url = server(r#"{"ok":true}"#);
    let host = url
        .trim_start_matches("http://")
        .split(':')
        .next()
        .expect("host");
    let sha = "4062edaf750fb8074e7e83e0c9028c94e32468a8b6f1614774328ef045150f93";
    let done = net
        .download(
            &p,
            &grants(&[host]),
            Some(data.path()),
            json!({
                "url": format!("{url}/f.json"),
                "path": "cache/f.json",
                "task": "get",
                "checksum": { "algorithm": "sha256", "value": sha },
            }),
        )
        .expect("downloaded");
    let path = data.path().join("cache").join("f.json");
    assert_eq!(
        std::fs::read_to_string(&path).expect("file"),
        r#"{"ok":true}"#
    );
    assert_eq!(done["size"], json!(11));
    let began = std::time::Instant::now();
    let texts = loop {
        let id = tasks.list()[0].id;
        let lines = tasks.logs(id, 0).into_iter().map(|line| line.text);
        let texts: Vec<String> = lines.collect();
        if texts.len() == 2 || began.elapsed().as_secs() > 5 {
            break texts;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    };
    assert_eq!(texts, ["tasks.line.downloading", "tasks.line.downloaded"]);
    let wrong = net
        .download(
            &p,
            &grants(&[host]),
            Some(data.path()),
            json!({
                "url": format!("{url}/g.json"),
                "path": "g.json",
                "checksum": { "algorithm": "sha256", "value": "00".repeat(32) },
            }),
        )
        .expect_err("checksum");
    assert!(wrong.code().starts_with("download."), "{}", wrong.code());
}

#[test]
fn requests_are_sent_to_granted_hosts_and_answered_whatever_the_status() {
    let net = network(&[]);
    let url = server("{\"ok\":true}");
    let params = json!({ "method": "POST", "url": format!("{url}/x"), "body": "{}",
                         "headers": [["Content-Type", "application/json"]] });
    let denied = net.request(&plugin(), &grants(&["example.com"]), params.clone());
    assert_eq!(denied.expect_err("denied").code(), "net.denied");
    let answer = net
        .request(&plugin(), &grants(&["*"]), params)
        .expect("answer");
    assert_eq!(answer["status"], 200);
    assert_eq!(answer["body"], "{\"ok\":true}");
    assert_eq!(answer["binary"], false);
    assert!(
        answer["headers"]
            .as_array()
            .expect("headers")
            .contains(&json!(["content-type", "application/json"]))
    );
}

/// Answers one connection with `content_type` and `pieces` of a chunked body, `pause_ms` apart.
fn trickle(content_type: &'static str, pieces: Vec<&'static [u8]>, pause_ms: u64) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        read_request(&mut stream);
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nTransfer-Encoding: chunked\r\n\r\n"
        );
        for piece in pieces {
            let _ = write!(stream, "{:x}\r\n", piece.len());
            let _ = stream.write_all(piece);
            if write!(stream, "\r\n")
                .and_then(|()| stream.flush())
                .is_err()
            {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(pause_ms));
        }
        let _ = write!(stream, "0\r\n\r\n");
    });
    url
}

fn collect(net: &PluginNetwork, params: Value) -> (devforge_base::Result<Value>, Vec<Value>) {
    let told = std::sync::Mutex::new(Vec::new());
    let tell = |event: Value| told.lock().expect("told").push(event);
    let outcome = net.stream(&plugin(), &grants(&["127.0.0.1"]), params, &tell);
    (outcome, told.into_inner().expect("told"))
}

#[test]
fn server_sent_events_reach_the_plugin_one_by_one() {
    let net = network(&[]);
    let url = trickle(
        "text/event-stream",
        vec![
            b"event: delta\ndata: {\"t\":\"Hel\"}\n\n",
            b"event: delta\nda",
            b"ta: {\"t\":\"lo\"}\n\n",
        ],
        20,
    );
    let (outcome, told) = collect(
        &net,
        json!({ "stream": "s1", "method": "POST", "url": url, "body": "{}", "sse": true }),
    );
    let answer = outcome.expect("stream");
    assert_eq!(answer["cancelled"], json!(false));
    assert_eq!(told[0]["head"]["status"], json!(200));
    let events: Vec<&Value> = told.iter().filter_map(|t| t.get("event")).collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], json!("delta"));
    assert_eq!(events[1]["data"], json!("{\"t\":\"lo\"}"));
    assert!(told.iter().all(|t| t["stream"] == json!("s1")));
}

#[test]
fn other_answers_arrive_as_text_without_splitting_characters() {
    let net = network(&[]);
    // "é" is two bytes, split between the pieces.
    let url = trickle("application/json", vec![b"{\"a\":\"\xc3", b"\xa9\"}"], 10);
    let (outcome, told) = collect(
        &net,
        json!({ "stream": "s2", "method": "GET", "url": url, "sse": true }),
    );
    outcome.expect("stream");
    let text: String = told
        .iter()
        .filter_map(|t| t.get("data").and_then(Value::as_str))
        .collect();
    assert_eq!(text, "{\"a\":\"é\"}");
}

#[test]
fn a_stream_is_cancelled_by_name_and_names_are_not_shared() {
    let net = Arc::new(network(&[]));
    let url = trickle("text/plain", vec![b"x"; 200], 10);
    let reader = {
        let net = Arc::clone(&net);
        thread::spawn(move || collect(&net, json!({ "stream": "s3", "method": "GET", "url": url })))
    };
    thread::sleep(std::time::Duration::from_millis(100));
    let busy = collect(
        &net,
        json!({ "stream": "s3", "method": "GET", "url": "http://127.0.0.1:1/" }),
    )
    .0
    .expect_err("busy");
    assert_eq!(busy.code(), "net.stream-busy");
    net.cancel_stream(&plugin(), json!({ "stream": "s3" }));
    let (outcome, told) = reader.join().expect("reader");
    assert_eq!(outcome.expect("stream")["cancelled"], json!(true));
    assert!(told.len() < 200);
}

#[test]
fn streams_need_a_granted_host_and_a_sane_timeout() {
    let net = network(&[]);
    let denied = net
        .stream(
            &plugin(),
            &grants(&["a.com"]),
            json!({ "stream": "s", "method": "GET", "url": "http://127.0.0.1:1/" }),
            &|_| {},
        )
        .expect_err("denied");
    assert_eq!(denied.code(), "net.denied");
    let limit = net
        .stream(
            &plugin(),
            &grants(&["127.0.0.1"]),
            json!({ "stream": "s", "method": "GET", "url": "http://127.0.0.1:1/", "timeoutMs": 0 }),
            &|_| {},
        )
        .expect_err("limit");
    assert_eq!(limit.code(), "net.limit-invalid");
}

/// Leads `/start` to `/there` with a cookie, answers anything else with the bytes of its body.
fn leading() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (head, sent) = read_request(&mut stream);
            let _ = if head.starts_with("GET /start") {
                write!(
                    stream,
                    "HTTP/1.1 302 Found\r\nLocation: /there\r\nSet-Cookie: id=1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
            } else {
                let body = format!("{sent}");
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
        }
    });
    url
}

#[test]
fn a_redirect_is_followed_unless_asked_to_be_kept() {
    let net = network(&[]);
    let url = format!("{}/start", leading());
    let ask = |keep: bool| {
        net.request(
            &plugin(),
            &grants(&["*"]),
            json!({ "method": "GET", "url": url, "keepRedirects": keep }),
        )
        .expect("answer")
    };
    assert_eq!(ask(false)["status"], 200);
    let kept = ask(true);
    assert_eq!(kept["status"], 302);
    let headers = kept["headers"].as_array().expect("headers");
    assert!(headers.contains(&json!(["location", "/there"])));
    assert!(headers.contains(&json!(["set-cookie", "id=1"])));
}

#[test]
fn a_body_may_be_bytes_that_are_not_text() {
    let net = network(&[]);
    let send = |body: &str| {
        net.request(
            &plugin(),
            &grants(&["*"]),
            json!({ "method": "POST", "url": leading(), "bodyBase64": body }),
        )
    };
    assert_eq!(send("AP/+gA==").expect("answer")["body"], "4");
    let wrong = send("not base64!").expect_err("refused");
    assert_eq!(wrong.code(), "download.request-invalid");
}

#[test]
fn a_download_needs_the_user_s_agreement_unless_they_just_chose_it() {
    use crate::download_consent::DownloadConsent;

    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let never = Some(json!("never"));
    settings
        .settings()
        .set(Layer::User, crate::settings::DOWNLOADS, never)
        .expect("set");
    let consent = DownloadConsent::new(Arc::clone(&settings), Arc::default());
    let net = PluginNetwork::new(Arc::new(Downloads::new(Arc::clone(&settings))), settings)
        .with_consent(Arc::new(consent));
    let data = tempfile::tempdir().expect("dir");
    let url = server("hello");
    let get = |more: Value| {
        let mut params = json!({ "url": format!("{url}/tool.zip"), "path": "tool.zip" });
        let all = params.as_object_mut().expect("object");
        all.extend(more.as_object().cloned().unwrap_or_default());
        net.download(
            &plugin(),
            &grants(&["127.0.0.1"]),
            Some(data.path()),
            params,
        )
    };
    // By its file's name when the plugin says nothing of it.
    let refused = get(json!({})).expect_err("not allowed");
    assert_eq!(refused.code(), "download.not-allowed");
    assert!(refused.to_string().contains("tool.zip"), "{refused}");
    let named = json!({ "component": { "name": "Tool", "urls": ["https://example.org/other"] } });
    let refused = get(named).expect_err("not allowed");
    assert!(refused.to_string().contains("Tool"), "{refused}");
    assert!(!data.path().join("tool.zip").exists());
    get(json!({ "asked": true })).expect("chosen by the user");
}
