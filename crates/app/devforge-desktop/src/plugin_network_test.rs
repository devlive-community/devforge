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

/// Answers every connection with `body` as JSON; returns its base URL.
fn server(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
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
