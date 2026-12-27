//! The Lua plugin's process.

fn main() {
    let plugin = devforge_lua_backend::LuaPlugin::default();
    if let Err(error) = devforge_process_sdk::serve(plugin) {
        eprintln!("devforge-lua: {error}");
        std::process::exit(1);
    }
}
