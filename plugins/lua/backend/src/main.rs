//! The Lua plugin's process, and the parts of its debugger (see
//! [`devforge_lua_backend::debugging`]).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match devforge_lua_backend::debugging::part(&args) {
        Ok(false) => devforge_process_sdk::serve(devforge_lua_backend::LuaPlugin::default()),
        other => other.map(|_| ()),
    };
    if let Err(error) = outcome {
        eprintln!("devforge-lua: {error}");
        std::process::exit(1);
    }
}
