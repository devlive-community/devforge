# DevForge

English | [简体中文](README.zh-CN.md) | [Documentation](https://devforge.devlive.org/en/)

DevForge is a cross-platform IDE with a Rust core in which every capability is a plugin. Java is
the first complete language ecosystem; the platform is designed so that any language can reach
the same depth of code intelligence.

> **Status: early development.** Build the desktop workbench and bundled plugins from source.
> The documentation describes the features available in the current Community development build.

## Goals

- **Everything is a plugin.** Language support, build tools, frameworks, VCS and even the JDK
  manager are independent plugins that can be installed, updated, disabled and removed.
  Plugin Packs such as the Java Development Pack install a complete environment in one step.
- **Safe, declarative plugins.** Plugins declare their contributions, dependencies and
  permissions in a manifest. They run in a WebAssembly sandbox or a separate process, are
  signed, and update without a restart whenever they can be unloaded safely.
- **Deep code intelligence.** Fault-tolerant incremental parsers, persistent indexes and a
  semantic model built in Rust power completion, navigation, inspections and refactorings.
- **Ready to code.** Missing JDKs, Maven or Gradle distributions can be downloaded from the
  vendor of your choice, with mirror support for restricted networks.

## Download

Installers for macOS (Apple silicon and Intel), Windows and Linux are on the
[releases page](https://github.com/devlive-community/devforge/releases), with their checksums
in `SHA256SUMS`.

They are not signed with an Apple or Microsoft certificate yet. On macOS, allow the application
in System Settings > Privacy & Security after opening it once; on Windows, choose More info >
Run anyway.

## Editions

There is a single DevForge download. Without a license it runs as the free Community edition;
activating a license (online sign-in, license key or file, or offline activation) unlocks the
Ultimate features in the same installation.

| Edition | Contents | License |
|---------|----------|---------|
| Community | Platform, plugin system, Java, Maven, Gradle, testing, debugging, Git, terminal, toolchain manager | Apache-2.0 (this repository) |
| Ultimate | Framework support (Spring, JPA, MyBatis), database tools, HTTP client, profiler and more | Commercial, activated by license |

Building this repository produces a Community-only development build.

## Building from source

Requirements: Rust (the stable toolchain pinned in `rust-toolchain.toml`), Node.js 22+ and
pnpm 10. On Linux the desktop app also needs the WebKitGTK development libraries
(`libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev` on Debian and Ubuntu).

```bash
pnpm install
pnpm desktop               # run the desktop app with the front end hot-reloading
cargo xtask check          # the full gate every commit must pass
cargo run -p devforge-cli -- version
```

`cargo xtask check` runs the convention scanner, rustfmt, clippy, the test suite and the
dependency policy (when `cargo-deny` is installed), followed by the frontend checks once the
frontend dependencies are installed.

## Contributing

- One logical change per commit, written as an English
  [Conventional Commit](https://www.conventionalcommits.org/).
- Every commit passes `cargo xtask check` on its own.
- Rust tests live in separate `*_test.rs` files next to the code they test.
- Feature branches start from `dev`, the default branch.

## License

The Community edition is licensed under the [Apache License 2.0](LICENSE).
