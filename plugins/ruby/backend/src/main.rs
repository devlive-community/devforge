//! The Ruby plugin's process, and its debug adapter (see [`devforge_ruby_backend::debugging`]).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if devforge_ruby_backend::debugging::part(&args) {
        return;
    }
    let plugin = devforge_ruby_backend::RubyPlugin::default();
    if let Err(error) = devforge_process_sdk::serve(plugin) {
        eprintln!("devforge-ruby: {error}");
        std::process::exit(1);
    }
}
