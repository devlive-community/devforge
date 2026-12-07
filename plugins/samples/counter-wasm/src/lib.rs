//! Sample WASM plugin: a counter that survives updates.
//!
//! Commands: `counter.increment` (returns the new count), `counter.get`, and `counter.trap`,
//! which traps on purpose so hosts can test their failure handling. The count is the plugin's
//! state, handed from one version to the next on update.

use std::cell::Cell;

wit_bindgen::generate!({
    path: "../../../wit/platform",
    world: "plugin-world",
});

use devforge::platform::logging::{Level, log};
use devforge::platform::types::Error;
use exports::devforge::platform::plugin::Guest;

thread_local! {
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn error(code: &str) -> Error {
    Error {
        code: code.to_string(),
        params: Vec::new(),
    }
}

struct Counter;

impl Guest for Counter {
    fn activate() -> Result<(), Error> {
        log(Level::Info, "counter activated");
        Ok(())
    }

    fn deactivate() {
        log(Level::Info, "counter deactivated");
    }

    fn handle_command(id: String, _args: String) -> Result<String, Error> {
        match id.as_str() {
            "counter.increment" => {
                let next = COUNT.with(|count| {
                    count.set(count.get() + 1);
                    count.get()
                });
                Ok(next.to_string())
            }
            "counter.get" => Ok(COUNT.with(Cell::get).to_string()),
            "counter.trap" => panic!("trap requested"),
            _ => Err(error("counter.unknown-command")),
        }
    }

    fn handle_event(_topic: String, _event: String) {}

    fn call_extension(_implementation: String, _method: String, _args: String) -> Result<String, Error> {
        Err(error("counter.no-extensions"))
    }

    fn export_state() -> Option<String> {
        Some(COUNT.with(Cell::get).to_string())
    }

    fn import_state(state: String) -> Result<(), Error> {
        let count = state.parse().map_err(|_| error("counter.bad-state"))?;
        COUNT.with(|c| c.set(count));
        Ok(())
    }
}

export!(Counter);
