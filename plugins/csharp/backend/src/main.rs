//! The C# plugin's process. Started as `devforge-csharp tests …` it runs tests instead, and
//! tells the IDE about each.

use devforge_csharp_backend::{CsharpPlugin, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(runner::COMMAND) {
        let args: Vec<String> = args.collect();
        std::process::exit(runner::main(&args));
    }
    if let Err(error) = devforge_process_sdk::serve(CsharpPlugin::default()) {
        eprintln!("devforge-csharp: {error}");
        std::process::exit(1);
    }
}
