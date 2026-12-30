//! The plugin's process: the IDE starts it and talks to it over stdin and stdout.

fn main() {
    if let Err(error) = devforge_process_sdk::serve(toy_language::Toy) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
