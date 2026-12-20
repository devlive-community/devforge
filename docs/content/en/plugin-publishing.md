## Build the package

A `.dfp` package is a zip file with the manifest at its root, the entry (`plugin.wasm` or the process executable), `locales/`, `ui/`, and any other files the plugin reads. Build the code first, copy the entry next to `plugin.toml`, then pack:

```bash
cargo build --release --target wasm32-wasip2          # a WebAssembly plugin
cp target/wasm32-wasip2/release/hello.wasm plugin.wasm
devforge-cli plugin pack . --output hello-1.0.0.dfp
```

`plugin pack` validates the manifest, checks that every file it names is present, and leaves out the top-level `backend/` source folder of process plugins.

## Sign it

Signatures tell users who made a package and that nobody changed it since. Create a key once and keep the secret half out of your repository:

```bash
devforge-cli plugin keygen ~/.devforge-keys/example
devforge-cli plugin sign hello-1.0.0.dfp --key ~/.devforge-keys/example
```

`keygen` writes `example` (secret) and `example.pub` (public). A repository may add its own countersignature with `--marketplace`. Before installing, DevForge shows how far a package is trusted: unsigned, self-signed, signed by a trusted author, or countersigned by a marketplace.

## Verify it

```bash
devforge-cli plugin verify hello-1.0.0.dfp --trust-author <public key in hex> --require trusted-author
```

`verify` checks the manifest, the files, and every signature, and prints the trust level the package reaches. Add `--json` for scripts and CI.

## Try it in DevForge

Open **File › Plugins…**, choose **Install from Disk…**, and pick the package. DevForge shows the plugin's permissions, dependencies, and signature before installing. Plugins with `dynamic = "auto"` load at once; others ask for a restart.

## Repositories

DevForge installs and updates plugins from repositories. A repository is a folder or an `https://` address holding signed metadata in The Update Framework (TUF) format, with each package stored under its plugin id. Metadata expires and is signed with separate keys, so a repository that is stale, rolled back, or tampered with is refused.

Users add repositories in **Settings › Marketplace** with a name, the address, and the `root.json` they trust it with; a company can mirror the plugins it approves this way. Each repository can also revoke a version, which turns it off where it is installed.

## Before you publish

- Run `devforge-cli plugin verify` in CI on every package.
- Ask only for the permissions the plugin uses; users see them before installing.
- Ship English messages in `locales/en.json` and leave other languages to language packs.
- State the platform range in `[compatibility]` and raise it once you have tested a new release.
