//! The C# plugin's process. Started as `devforge-csharp tests …` it runs tests instead, and
//! tells the IDE about each; as `devforge-csharp debug …` it builds a program and debugs it.

use devforge_csharp_backend::{CsharpPlugin, debugging, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some(runner::COMMAND) => {
            std::process::exit(runner::main(&args.collect::<Vec<_>>(), None));
        }
        Some(debugging::COMMAND) => {
            std::process::exit(debugging::main(&args.collect::<Vec<_>>()));
        }
        _ => {}
    }
    if let Err(error) = devforge_process_sdk::serve(CsharpPlugin::default()) {
        eprintln!("devforge-csharp: {error}");
        std::process::exit(1);
    }
}
