## Manage toolchains

Open Settings → Toolchains. Plugins contribute detection for JDKs, build tools such as Maven and Gradle, and the SDKs of Python, Go, Node.js, Rust, Kotlin, PHP, Ruby, Lua, .NET, and C/C++. Detect installations on this machine, add one from a folder with **Add folder…**, or choose a version with **Download…**. JDK downloads also let you choose a vendor.

Where a version comes from depends on the kind:

| Kind | Source |
| --- | --- |
| JDK, Maven, Gradle, Go, Node.js, .NET, Rust, Kotlin | The makers’ own packages, checked and unpacked into `.devforge/toolchains` in your home folder |
| Python | The packages of python-build-standalone, installed the same way |
| PHP, Ruby, Lua, C/C++ | Your system’s package manager: Homebrew, winget, or apt, dnf, or pacman |

A package manager installs for the whole system and may install or update other packages it needs. The dialog says so before you start. Without a package manager, install Homebrew first on macOS; on Windows, winget comes with App Installer.

Each tool kind can have a default version. A project with an explicit requirement uses the matching version where available. At the top of each kind, **This project uses** sets the version of the project in the window whatever its files ask for; programs, tests, debugging, builds and the language service use it. Removing an entry forgets the toolchain without deleting its installation folder.

## See and switch the SDK in the status bar

The status bar shows the SDK this project uses for the language of the open file, such as `Python 3.12`. Point at it to see why that one is used: chosen for this project, asked for by the project’s files, found automatically, or the default. Click it to choose another: the choice holds for this project only and is kept in `.devforge/toolchains.toml`. **Choose automatically** takes the choice back, and **Manage SDKs…** opens the settings at that language. “JDK: automatic” means that nothing is set for the project.

## Which SDK a project uses

For Python, Go, Node.js, Rust, PHP, Ruby, Lua, .NET, and C/C++, DevForge takes the first of these:

1. the interpreter a Python run configuration names;
2. the one chosen under **This project uses**;
3. the one named in the language's own settings page;
4. for Python, the virtual environment in the project;
5. the default of the kind;
6. the one on the `PATH`.

Detection also looks where version managers keep theirs, such as pyenv, conda, uv, nvm, fnm, Volta, n, asdf, mise, goenv, and rustup. When the choice changes, the language service of the open project follows. A CMake build folder configured with another compiler is configured again.

The page opens at the language of the project, and looks for its SDKs when none is known yet. **Detect** looks only for the kind that is shown. A project is asked only about the languages it has files of.

The choice is kept with the project, in `.devforge/toolchains.toml`. You can write the file yourself and commit it; the rest of it stays as it is when a choice changes:

```toml
[python]
version = "3.12"

[jdk]
version = "21"
vendor = "temurin"    # only where there are several
```

Without a choice, a version file of the project counts when the SDK it would use by itself does not fit:

| Language | Files |
| --- | --- |
| Java | `.java-version`, `.sdkmanrc`, and the build files |
| Python | `.python-version`, `pyproject.toml`, `setup.cfg`; none when the project has a virtual environment |
| Node.js | `.nvmrc`, `.node-version`, `package.json` (`volta`, `engines`) |
| Go | `.go-version`, `go.work`, `go.mod`; Go 1.21 and later gets the version of a module by itself |
| Rust | `Cargo.toml` (`rust-version`); `rust-toolchain.toml` is followed by rustup |
| Ruby | `Gemfile`, `.ruby-version` |
| PHP | `.php-version`, `composer.json` |
| Lua | `.lua-version` |
| .NET | `global.json` |

All but Java, Rust, and .NET also read `.tool-versions` and `mise.toml`. Only files in the project's own folder are read. When no SDK on this machine fits, a notice says which version is needed.

## Follow downloads and imports

Toolchain installation resolves the download, fetches it, unpacks it, and verifies it. Read progress in the background tasks panel. Some Java services prepare their own runtime. After selecting a project JDK, allow background dependency resolution and language-service preparation to finish.

## Configure network access

Settings → Network includes environment and manual proxies, proxy exceptions, extra certificate authorities, preset and custom mirrors, and download rate limits. Use the network check to confirm connectivity.

Toolchain and plugin downloads have their own sources and verification data. When a download fails, start with the relevant resource and task message.

See [Toolchains](../../plugins/toolchains/) and [Java and build tools](../java/).
