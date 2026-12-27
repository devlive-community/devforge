//! The Ruby plugin's process.

fn main() {
    let plugin = devforge_ruby_backend::RubyPlugin::default();
    if let Err(error) = devforge_process_sdk::serve(plugin) {
        eprintln!("devforge-ruby: {error}");
        std::process::exit(1);
    }
}
