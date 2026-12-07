//! A small plugin exercising the platform world from the guest side.

use std::cell::{Cell, RefCell};

wit_bindgen::generate!({
    path: "../../../../../wit/platform",
    world: "plugin-world",
});

use devforge::platform::logging::{Level, log};
use devforge::platform::{http, secrets, settings, vfs};
use devforge::platform::types::Error;
use exports::devforge::platform::plugin::Guest;

thread_local! {
    static COUNTER: Cell<u64> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn error(code: &str) -> Error {
    Error {
        code: code.to_string(),
        params: Vec::new(),
    }
}

/// The plugin only exchanges plain strings in tests, so no escaping is needed.
fn unquote(json: &str) -> String {
    json.trim_matches('"').to_string()
}

fn quote(text: &str) -> String {
    format!("\"{text}\"")
}

struct Hello;

impl Guest for Hello {
    fn activate() -> Result<(), Error> {
        log(Level::Info, "hello plugin activated");
        Ok(())
    }

    fn deactivate() {
        log(Level::Info, "hello plugin deactivated");
    }

    fn handle_command(id: String, args: String) -> Result<String, Error> {
        match id.as_str() {
            "hello.echo" => Ok(format!("{{\"echo\":{args}}}")),
            "hello.setting" => Ok(settings::get("hello.greeting").unwrap_or_else(|| "null".into())),
            "hello.events" => Ok(format!("{}", EVENTS.with(|e| e.borrow().len()))),
            "hello.trap" => panic!("requested trap"),
            "hello.read" => vfs::read_text(&unquote(&args)).map(|text| quote(&text)),
            "hello.write" => vfs::write(&unquote(&args), b"written").map(|()| "null".into()),
            "hello.fetch" => http::send(&http::Request {
                method: "GET".into(),
                url: unquote(&args),
                headers: Vec::new(),
                body: None,
                timeout_ms: None,
            })
            .map(|response| response.status.to_string()),
            "hello.secret" => secrets::get("token").map(|value| quote(&value.unwrap_or_default())),
            "hello.spin" => loop {
                COUNTER.with(|c| c.set(c.get().wrapping_add(1)));
            },
            "hello.grow" => {
                let mut blocks = Vec::new();
                loop {
                    blocks.push(vec![1_u8; 1 << 20]);
                    if blocks.len() > 4096 {
                        return Ok("unbounded".into());
                    }
                }
            }
            _ => Err(error("hello.unknown-command")),
        }
    }

    fn handle_event(topic: String, _event: String) {
        EVENTS.with(|e| e.borrow_mut().push(topic));
    }

    fn call_extension(implementation: String, method: String, _args: String) -> Result<String, Error> {
        match (implementation.as_str(), method.as_str()) {
            ("counter", "increment") => {
                let next = COUNTER.with(|c| {
                    c.set(c.get() + 1);
                    c.get()
                });
                Ok(next.to_string())
            }
            _ => Err(error("hello.unknown-extension")),
        }
    }

    fn export_state() -> Option<String> {
        Some(COUNTER.with(Cell::get).to_string())
    }

    fn import_state(state: String) -> Result<(), Error> {
        let value = state.parse().map_err(|_| error("hello.bad-state"))?;
        COUNTER.with(|c| c.set(value));
        Ok(())
    }
}

export!(Hello);
