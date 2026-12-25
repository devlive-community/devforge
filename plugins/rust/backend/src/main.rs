//! The Rust plugin's process. The IDE starts it with a project that has a Cargo package. Started
//! as `devforge-rust work …` it builds, tests or debugs instead.

use devforge_rust_backend::{RustPlugin, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(runner::COMMAND) {
        let args: Vec<String> = args.collect();
        std::process::exit(runner::main(&args));
    }
    if let Err(error) = devforge_process_sdk::serve(RustPlugin::new()) {
        eprintln!("devforge-rust: {error}");
        std::process::exit(1);
    }
}
