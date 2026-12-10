## Desktop and core

Tauri hosts the desktop window. The React frontend renders the workbench and editor, and the DevForge Protocol connects it to the Rust core. The core owns projects, workspace models, virtual files, documents, commands, settings, and background tasks.

Plugins contribute project importers and language services. Build tools publish a model of modules and dependencies that language services can use in the same workspace.

## Plugin host

The host loads manifests, resolves dependencies, checks platform compatibility, and dispatches contributions. Process and WebAssembly plugins use host interfaces for granted capabilities. Plugin UI modules are packaged with their own plugin and rendered by the workbench.

The application ships the plugins listed in its [desktop bundle list](https://github.com/devlive-community/devforge/blob/dev/crates/app/devforge-desktop/bundled-plugins.toml). The [bundled plugin catalog](../../plugins/) uses the same list.

## Contributing and verification

Start from the repository’s `dev` branch and keep each commit focused. Install the dependencies, then run `cargo xtask check` from the root to check formatting, Clippy, Rust tests, protocol bindings, and the frontend.

The documentation lives in `docs/` and uses a Next.js static export. Use `pnpm --filter @devforge/docs dev` for a local preview and `pnpm --filter @devforge/docs build` to build and validate the exported links.
