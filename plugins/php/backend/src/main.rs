//! The PHP plugin's process. Started as `devforge-php tests …` it runs tests instead, and tells
//! the IDE about each; as `devforge-php debug …` it has a program debugged.

use devforge_php_backend::{PhpPlugin, debugging, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some(runner::COMMAND) => std::process::exit(runner::main(&args.collect::<Vec<_>>())),
        Some(debugging::COMMAND) => std::process::exit(debugging::main(&args.collect::<Vec<_>>())),
        _ => {}
    }
    if let Err(error) = devforge_process_sdk::serve(PhpPlugin::default()) {
        eprintln!("devforge-php: {error}");
        std::process::exit(1);
    }
}
