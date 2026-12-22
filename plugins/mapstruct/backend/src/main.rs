//! The MapStruct plugin's process. The IDE starts it when a Java file is first opened.

use devforge_mapstruct_backend::MapStructPlugin;

fn main() {
    if let Err(error) = devforge_process_sdk::serve(MapStructPlugin) {
        eprintln!("devforge-mapstruct: {error}");
        std::process::exit(1);
    }
}
