//! The Go plugin's process. The IDE starts it with a project that has Go modules. Started as
//! `devforge-go tests …` it runs tests instead, and tells the IDE about each.

use devforge_go_backend::{GoPlugin, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(runner::COMMAND) {
        let args: Vec<String> = args.collect();
        std::process::exit(runner::main(&args));
    }
    if let Err(error) = devforge_process_sdk::serve(GoPlugin::new()) {
        eprintln!("devforge-go: {error}");
        std::process::exit(1);
    }
}
