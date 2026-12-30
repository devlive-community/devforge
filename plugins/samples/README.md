# Sample plugins

Small plugins that show the two runtimes open to third parties and that the plugin lifecycle
tests (`crates/app/devforge-sample-plugins`) build, pack and run, and plugins made of a
declarative view, a UI module or a sandboxed page alone.

| Sample | Runtime | Build |
|--------|---------|-------|
| `counter-wasm` | WASM component (`wasm32-wasip2`) | `cargo build --release --target wasm32-wasip2` |
| `counter-process` | separate process speaking framed JSON-RPC | `cargo build --release` |
| `module-demo` | none: a UI module (plain ES module, no build) | nothing to build; copy the folder into the user plugin directory as `org.devlive.devforge.sample.module-demo` |
| `webview-demo` | none: an HTML page in a sandboxed frame | nothing to build; copy the folder into the user plugin directory as `org.devlive.devforge.sample.webview-demo` |
| `language-demo` | none: a language whose tests and programs run by rules of the manifest | nothing to build; copy the folder into the user plugin directory as `org.devlive.devforge.sample.language-demo` |
| `language-process` | separate process, with the Rust SDK: a language with an SDK, and programs that run with it | `cargo build --release -p toy-language`, then copy `target/release/toy-language` to `bin/` |
| `views-demo` | none: a declarative view only | nothing to build; copy the folder into the user plugin directory as `org.devlive.devforge.sample.views-demo` |

Both keep a counter: `counter.increment` returns the new count, `counter.get` reads it, and the
count is handed from one version to the next on update. `counter.trap` (WASM) and
`counter.crash` (process) fail on purpose so hosts can test quarantine and restarts.

Each sample but `language-process` is its own Cargo workspace, outside the main one. All are packed with
`devforge-cli plugin pack` after its entry (`plugin.wasm` or `bin/counter-process`) has been
copied next to `plugin.toml`.
