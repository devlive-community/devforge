//! The C and C++ plugin's process. The IDE starts it with a project that has a CMake file. Started
//! as `devforge-cpp work …` it builds, tests or debugs instead.

use devforge_cpp_backend::{CppPlugin, runner};

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(runner::COMMAND) {
        let args: Vec<String> = args.collect();
        std::process::exit(runner::main(&args));
    }
    if let Err(error) = devforge_process_sdk::serve(CppPlugin::new()) {
        eprintln!("devforge-cpp: {error}");
        std::process::exit(1);
    }
}
