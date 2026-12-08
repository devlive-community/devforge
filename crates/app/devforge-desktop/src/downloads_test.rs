use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use devforge_base::PluginId;
use devforge_download::ProxyConfig;
use devforge_settings::Layer;
use serde_json::{Value, json};

use super::Downloads;
use crate::settings::SettingsService;

fn downloads(values: &[(&str, Value)]) -> Downloads {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    for (key, value) in values {
        settings
            .settings()
            .set(Layer::User, &format!("network.{key}"), Some(value.clone()))
            .expect(key);
    }
    Downloads::new(settings)
}

#[test]
fn the_defaults_download_directly_without_mirrors() {
    let config = downloads(&[]).config().expect("config");
    assert_eq!(config.network.proxy, ProxyConfig::None);
    assert!(config.network.ca_files.is_empty());
    assert!(config.mirrors.custom.is_empty() && config.mirrors.preset.is_empty());
    assert!(!config.mirrors.only);
    assert_eq!(config.rate_limit, None);
}

#[test]
fn the_settings_describe_the_proxy_mirrors_and_rate() {
    let config = downloads(&[
        ("proxyMode", json!("manual")),
        ("proxyUrl", json!(" http://proxy.corp:3128 ")),
        ("noProxy", json!(["localhost", " ", ".corp"])),
        ("caFiles", json!(["/etc/corp-ca.pem"])),
        ("mirror", json!("huaweicloud")),
        ("mirrorRules", json!([{ "from": "https://repo1.maven.org/maven2/", "to": "https://nexus.corp/maven/" }])),
        ("mirrorsOnly", json!(true)),
        ("rateLimit", json!(512)),
    ])
    .config()
    .expect("config");
    assert_eq!(
        config.network.proxy,
        ProxyConfig::Manual {
            url: "http://proxy.corp:3128".into(),
            no_proxy: vec!["localhost".into(), ".corp".into()]
        }
    );
    assert_eq!(
        config.network.ca_files,
        [std::path::PathBuf::from("/etc/corp-ca.pem")]
    );
    assert_eq!(config.mirrors.custom.len(), 1);
    assert!(!config.mirrors.preset.is_empty());
    assert!(config.mirrors.only);
    assert_eq!(config.rate_limit, Some(512 * 1024));
}

#[test]
fn incomplete_settings_are_reported() {
    let error = downloads(&[("proxyMode", json!("manual"))])
        .config()
        .expect_err("no proxy");
    assert_eq!(error.code(), "download.proxy-missing");
    let error = downloads(&[(
        "mirrorRules",
        json!([{ "from": "repo", "to": "https://m/" }]),
    )])
    .config()
    .expect_err("bad rule");
    assert_eq!(error.code(), "download.mirror-invalid");
    let error = downloads(&[]).check("ftp://x").expect_err("bad url");
    assert_eq!(error.code(), "download.url-invalid");
}

#[test]
fn a_check_reaches_the_address() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0; 1024];
            let _ = stream.read(&mut buffer);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx");
        }
    });
    let probe = downloads(&[]).check(&url).expect("check");
    assert_eq!((probe.status, probe.proxy), (200, None));
}
