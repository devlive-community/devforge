//! The plugin's process: the IDE starts it and talks to it over stdin and stdout.

fn main() {
    if let Err(error) = devforge_process_sdk::serve(backend::Backend::default()) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
