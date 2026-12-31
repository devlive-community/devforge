## Install the build tools

Use stable Rust with the components and WASM target listed in `rust-toolchain.toml`, Node.js 22 or later, pnpm 10, and JDK 21 or later. The JDK is used to build the Java helper JARs bundled with the desktop application.

On Debian or Ubuntu, install the desktop WebView libraries as well.

```bash
sudo apt-get install libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev
```

## Start from source

```bash
git clone https://github.com/devlive-community/devforge.git
cd devforge
pnpm install --frozen-lockfile
pnpm desktop
```

`pnpm desktop` assembles the bundled plugins, starts the frontend with hot reload, and opens the desktop development build.

Run `pnpm desktop:build` to build a desktop package for your machine. Builds from the public repository are Community development builds.

## Open a project

1. Select Open on the welcome screen and choose an existing directory. DevForge opens a separate window for that project.
2. Browse files in the project view. **External Libraries** below the project’s folder holds the SDK and the dependencies; **Select Opened File** in the title bar finds an opened library file there. Resize panels with the splitters or open the terminal to run project commands.
3. For Java, select the Java Development Pack during first-run setup or manage it later in the Plugins settings.
4. Detect a JDK or download the version your project needs from Toolchains settings, then check the build import.

Continue with the [workbench guide](../workbench/) or [Java development](../java/).

## Verify the build

```bash
cargo run -p devforge-cli -- version
cargo xtask check
```

The check command runs repository conventions, Rust formatting, Clippy, tests, and protocol binding checks. With frontend dependencies installed, it also type-checks and builds the frontend.
