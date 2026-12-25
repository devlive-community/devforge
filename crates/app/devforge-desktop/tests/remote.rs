//! A window's link to the real `devforge-server`, started here instead of over a connection.
#![cfg(feature = "shell")]

use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use devforge_desktop::Outbound;
use devforge_desktop::remote::Reach;
use devforge_desktop::remote::client::{Here, LOST, Link, RECONNECT};
use devforge_desktop::remote::link::{Errand, Start};
use serde_json::{Value, json};

struct Told(mpsc::Sender<Errand>);

impl Here for Told {
    fn errand(&self, errand: Errand) {
        let _ = self.0.send(errand);
    }
    fn menu(&self) {}
}

/// A system other than this one, as the shortcuts tell them apart.
fn far_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "windows"
    } else {
        "macos"
    }
}

fn reach(home: &Path) -> Reach {
    Reach {
        title: "far".into(),
        program: env!("CARGO_BIN_EXE_devforge-server").into(),
        args: ["--home", &home.display().to_string()]
            .map(String::from)
            .to_vec(),
    }
}

struct Page {
    link: Arc<Link>,
    heard: mpsc::Receiver<Value>,
    next: u64,
}

impl Page {
    fn new(link: &Arc<Link>) -> Self {
        let (tell, heard) = mpsc::channel();
        link.page(move |outbound| match outbound {
            Outbound::Json(text) => tell
                .send(serde_json::from_str(&text).expect("a message"))
                .is_ok(),
            Outbound::Bytes(_) => true,
        })
        .expect("connected");
        let mut page = Self {
            link: Arc::clone(link),
            heard,
            next: 1,
        };
        page.ask(
            devforge_protocol::INITIALIZE,
            json!({ "protocolVersion": "1.0", "clientName": "t", "clientVersion": "0", "locale": "en" }),
        );
        page
    }

    fn until(&self, found: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self.heard.recv_timeout(Duration::from_secs(60));
            let message = message.expect("an answer in time");
            if found(&message) {
                return message;
            }
        }
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let request = json!({ "type": "request", "id": id, "method": method, "params": params });
        self.link.message(&request.to_string()).expect("sent");
        self.until(|message| message["type"] == "response" && message["id"] == id)
    }
}

#[test]
fn a_window_works_with_the_core_at_the_other_end() {
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let other = tempfile::tempdir().expect("other");
    std::fs::write(project.path().join("a.txt"), "far away").expect("file");
    let (tell, told) = mpsc::channel();
    let start = |path: &Path| Start {
        path: path.display().to_string(),
        os: far_os().into(),
        locale: "en".into(),
        ..Start::default()
    };
    let missing = Link::open(
        reach(home.path()),
        start(&project.path().join("none")),
        Arc::new(Told(tell.clone())),
    );
    assert_eq!(missing.expect_err("missing").code(), "project.not-found");

    let link = Link::open(
        reach(home.path()),
        start(project.path()),
        Arc::new(Told(tell)),
    )
    .expect("open");
    let real = devforge_base::path::canonical(project.path()).expect("path");
    assert_eq!(Path::new(&link.project.path), real);
    let mut page = Page::new(&link);

    // The shortcuts are those of the system the user sits at.
    let keys = page.ask("menus/main", Value::Null).to_string();
    let wanted = if far_os() == "macos" {
        "Cmd+O"
    } else {
        "Ctrl+O"
    };
    assert!(keys.contains(&format!("\"{wanted}\"")), "{keys}");

    page.ask("shell/openUrl", json!({ "url": "https://example.org/" }));
    let errand = || told.recv_timeout(Duration::from_secs(20)).expect("errand");
    let url = "https://example.org/".to_string();
    assert_eq!(errand(), Errand::OpenUrl { url });
    let notice = json!({ "title": "Done\nnow", "body": "x".repeat(300) });
    page.ask("shell/notify", notice);
    let Errand::Notify { title, body } = errand() else {
        panic!("no notice");
    };
    assert_eq!((title.as_str(), body.chars().count()), ("Done now", 200));
    page.ask("project/open", json!({ "path": other.path() }));
    let path = devforge_base::path::canonical(other.path()).expect("path");
    let path = path.display().to_string();
    assert_eq!(errand(), Errand::OpenProject { path });
    assert!(link.file("org.example.none/ui/index.js").is_none());

    // Lost, and back.
    link.cut();
    page.until(|message| message["method"] == LOST);
    let refused = json!({ "type": "request", "id": 99, "method": "menus/main", "params": null });
    assert!(link.message(&refused.to_string()).is_err());
    let back = page.ask(RECONNECT, Value::Null);
    assert!(back["error"].is_null(), "{back}");
    let answer = Page::new(&link).ask("menus/main", Value::Null);
    assert!(answer["error"].is_null(), "{answer}");
}
