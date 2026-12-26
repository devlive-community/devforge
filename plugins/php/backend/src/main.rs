//! The PHP plugin's process. Started as `devforge-php tests …` it runs tests instead, and tells
//! the IDE about each.

use devforge_php_backend::{PhpPlugin, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(runner::COMMAND) {
        let args: Vec<String> = args.collect();
        std::process::exit(runner::main(&args));
    }
    if let Err(error) = devforge_process_sdk::serve(PhpPlugin::default()) {
        eprintln!("devforge-php: {error}");
        std::process::exit(1);
    }
}
