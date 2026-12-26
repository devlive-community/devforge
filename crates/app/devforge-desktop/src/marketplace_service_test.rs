use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use devforge_download::{DownloadConfig, Downloader};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_repository::Offer;

use super::Service;

/// An HTTP server on this computer that answers each request with the next of what it is given,
/// the last one again and again, and remembers what it was asked. `{base}` in an answer is its
/// address.
pub(crate) struct Fake {
    pub base: String,
    pub asked: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    pub fn start(answer: impl Fn(&str, &str) -> (String, Vec<u8>) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (log, own) = (Arc::clone(&asked), base.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut text = Vec::new();
                let mut part = [0u8; 4096];
                // The head, then as much body as it says.
                loop {
                    let read = stream.read(&mut part).unwrap_or(0);
                    text.extend_from_slice(&part[..read]);
                    let seen = String::from_utf8_lossy(&text).to_string();
                    let Some((head, body)) = seen.split_once("\r\n\r\n") else {
                        if read == 0 {
                            break;
                        }
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")?
                                .trim()
                                .parse()
                                .ok()
                        })
                        .unwrap_or(0usize);
                    if body.len() >= length || read == 0 {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&text).to_string();
                let (head, body) = answer(&request, &own);
                log.lock().expect("log").push(request);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        Self { base, asked }
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("log").clone()
    }
}

fn offer(edition: &str) -> Offer {
    let text = format!(
        "schema = 1\n[plugin]\nid = \"org.example.notes\"\nname = \"plugin.name\"\nversion = \"1.0.0\"\nedition = \"{edition}\"\n"
    );
    Offer {
        path: "org.example.notes/1.0.0.dfp".to_string(),
        length: 7,
        manifest: Manifest::parse(&text).expect("manifest"),
        texts: Default::default(),
        revoked: None,
    }
}

fn downloader() -> Downloader {
    Downloader::new(DownloadConfig::default()).expect("downloader")
}

const FOUND: &str = "302 Found\r\nLocation: {base}/file?sign=secret\r\nX-Forge-Attempt-Id: a1\r\nX-Forge-Receipt: r1";

#[test]
fn the_license_key_goes_to_the_service_only_and_only_for_a_paid_edition() {
    let fake = Fake::start(|request, base| {
        if request.starts_with("GET /app/plugins/") {
            (FOUND.replace("{base}", base), Vec::new())
        } else {
            ("200 OK".to_string(), b"package".to_vec())
        }
    });
    let service = Service::hasty(&format!("{}/app/", fake.base));
    let (bytes, receipt) = service
        .download(&downloader(), &offer("ultimate"), Some("DFL1.key"))
        .expect("download");
    assert_eq!(bytes, b"package");
    let asked = fake.asked();
    assert!(asked[0].starts_with(
        "GET /app/plugins/org.example.notes/versions/1.0.0/download?source=ultimate "
    ));
    assert!(asked[0].contains("Bearer DFL1.key"));
    assert!(asked[1].starts_with("GET /file?sign=secret "));
    assert!(!asked[1].contains("DFL1.key"), "{}", asked[1]);

    service
        .complete(&downloader(), &receipt.expect("receipt"), "abc", 7)
        .expect("counted");
    let told = &fake.asked()[2];
    assert!(
        told.starts_with("POST /app/downloads/a1/complete "),
        "{told}"
    );
    assert!(
        told.contains("Bearer r1") && told.contains("\"size\":7"),
        "{told}"
    );

    service
        .download(&downloader(), &offer("community"), Some("DFL1.key"))
        .expect("free");
    let asked = fake.asked();
    assert!(asked[3].contains("source=community") && !asked[3].contains("DFL1.key"));

    // Nothing is asked without a key.
    let error = service
        .download(&downloader(), &offer("ultimate"), None)
        .expect_err("no key");
    assert_eq!(error.code(), "marketplace.license.required");
    assert_eq!(fake.asked().len(), 5);
}

#[test]
fn a_refusal_says_why_and_a_busy_service_is_asked_again() {
    for (status, problem, code) in [
        (
            "401 Unauthorized",
            "license_required",
            "marketplace.license.required",
        ),
        (
            "403 Forbidden",
            "license_expired",
            "marketplace.license.expired",
        ),
        (
            "403 Forbidden",
            "license_revoked",
            "marketplace.license.revoked",
        ),
        (
            "403 Forbidden",
            "license_machine_removed",
            "marketplace.license.machine-removed",
        ),
        (
            "403 Forbidden",
            "license_other_edition",
            "marketplace.license.other-edition",
        ),
        (
            "403 Forbidden",
            "license_untrusted",
            "marketplace.license.untrusted",
        ),
        (
            "404 Not Found",
            "not_found",
            "marketplace.package-withdrawn",
        ),
        (
            "503 Service Unavailable",
            "licensing_unavailable",
            "marketplace.service-unavailable",
        ),
    ] {
        let fake = Fake::start(move |_, _| {
            (
                status.to_string(),
                format!("{{\"error\":\"{problem}\"}}").into_bytes(),
            )
        });
        let error = Service::hasty(&fake.base)
            .download(&downloader(), &offer("ultimate"), Some("key"))
            .expect_err("refused");
        assert_eq!(error.code(), code);
        assert_eq!(fake.asked().len(), 1, "{problem} is final");
    }

    let turns = Mutex::new(0);
    let fake = Fake::start(move |request, base| {
        let mut turn = turns.lock().expect("turns");
        *turn += 1;
        match *turn {
            1 => ("429 Too Many Requests".to_string(), Vec::new()),
            2 => (
                FOUND.replace("{base}", base),
                request.as_bytes()[..0].to_vec(),
            ),
            _ => ("200 OK".to_string(), b"package".to_vec()),
        }
    });
    Service::hasty(&fake.base)
        .download(&downloader(), &offer("community"), None)
        .expect("after a while");
    assert_eq!(fake.asked().len(), 3);

    let fake = Fake::start(|_, _| ("429 Too Many Requests".to_string(), Vec::new()));
    let error = Service::hasty(&fake.base)
        .download(&downloader(), &offer("community"), None)
        .expect_err("busy");
    assert_eq!(error.code(), "marketplace.busy");
}
