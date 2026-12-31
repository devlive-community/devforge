A language is a plugin. DevForge itself names no language: colors, completion, checks, running and tests all come from what plugins declare. Much of it needs only `plugin.toml`; the rest is code in the plugin. This page goes from the least to the most, and every part is optional.

## Start

```bash
cargo run -p devforge-cli -- plugin new ./toy --id com.example.toy
```

Texts such as `run.test` are keys of the plugin's `locales/en.json`, see [UI, settings, and messages](../plugin-ui/).

## Files, comments, and colors

```toml
[[extensions."org.devlive.devforge.platform.language"]]
id = "toy"
product = "Toy"
extensions = [".toy"]
lineComments = ["#"]
strings = ['"']

[[extensions."org.devlive.devforge.platform.textmateGrammar"]]
language = "toy"
scopeName = "source.toy"
grammar = "grammars/toy.tmLanguage.json"
extensions = [".toy"]
```

The core has no list of languages. What it says or does for one comes from this declaration, so give these where they apply:

| Field | What it does |
| --- | --- |
| `product` | The name users read, such as `C#`; the `id` with a capital letter without it. It is offered for scratch files and heads the language in **Settings** |
| `sourceFolders` | Folders below which folders name packages, such as `kotlin` in `src/main/kotlin`. `$PACKAGE$` in templates of new files comes from there when no build tool tells it |
| `namedIn` | Endings of files that write full names of the language (`a.b.Order`), such as `.xml`. Renaming changes the name there too |
| `importedIn` | The same for files that import the full name and then write the simple one; both change |
| `artifactsIn` | Name endings of files that also name published artifacts, such as `pom.xml`. An artifact called like a renamed package stays |
| `nameFolders` | Folders whose files are called by full names, such as `META-INF`. Renaming renames those files |
| `dependencyFolders` | Folders of dependencies or caches. Search and the indexes leave them out |
| `outputFolders` | Folders of build output. They are left out when Git ignores them |
| `generatedFolders` | Folders in build output with sources the project uses. They are kept |

## Run and test with rules

Say how a test or program is recognized and which command runs it. No code is needed:

```toml
[[extensions."org.devlive.devforge.platform.runConfigurationType"]]
id = "test"
title = "run.test"
icon = "test"
places = [".toy"]           # the files the rules are for
tests = true
folders = true

[extensions."org.devlive.devforge.platform.runConfigurationType".rules]
root = ["toy.json"]
file = ["toy", "test", "{path}"]
folder = ["toy", "test", "{path}"]
lines = [{ pattern = '^\s*test "(?<name>[^"]+)"', command = ["toy", "test", "{path}", "--only", "{name}"] }]
results = [
    { pattern = '^ok (?<name>.+)$', status = "passed" },
    { pattern = '^not ok (?<name>.+?)(?:: (?<message>.*))?$', status = "failed" },
]
```

That alone gives the marks beside the lines, **Run** in the menus of the editor and the project view for one test, a file and a folder, a form for the run configuration, and the tree of test results with a way back to the source.

| Rule | Meaning |
| --- | --- |
| `lines` | Patterns for the lines where a test or program begins, tried in order. The group `name` names it, or `name = "{group}"` puts a name together. `command` runs just that one; without it, `file` runs |
| `file` | Runs the whole file. For tests it is offered only when the file has one |
| `folder` | Runs the tests of a folder; goes with `folders = true` |
| `root` | The command runs in the nearest folder above the file that has one of these files, otherwise in the project folder |
| `results` | Patterns for the lines in which the runner tells how a test ended: `name`, and `message` and `file` if they are there. `status` is `passed`, `failed` or `skipped` |
| `env` | Environment variables |

A command is a list of words, not a shell line. `{file}` is the absolute path, `{path}` the path from the folder the command runs in, `{line}` the line counted from 1, and any other name a group of the pattern. `{name:regex}` escapes the name for runners that take a regular expression. Leave `tests`, `folders`, `folder` and `results` out for programs that are not tests.

## Run and test with code

Rules read one line at a time. When that is not enough, or to debug, to check an SDK, or to have a form of your own, let the plugin's code answer:

```toml
[[extensions."org.devlive.devforge.platform.runConfigurationType"]]
id = "test"
title = "run.test.title"
icon = "test"
impl = "test"               # the name your code is asked by
places = [".rb"]            # the files whose lines it marks
produces = true             # makes a configuration from where the cursor is
tests = true                # runs tests
folders = true              # also those of a whole folder
sdk = "ruby"                # checked before anything starts
schema = { type = "object", properties = { file = { type = "string", title = "run.test.file" } } }
```

Your code answers these methods. Only `launch` is needed; lines are counted from 0.

| Method | Asked with | Answers |
| --- | --- | --- |
| `places` | `{project, path, text}` | `{places: [{line, name}]}`: the lines where a test or program begins |
| `produce` | `{project, path, text, line}` | `{name, options}`, or `null` when nothing of its kind is there |
| `folder` | `{project, path, files}` | the same, for the tests in a folder |
| `launch` | `{project, configuration, tests?}` | `{command, args?, env?, cwd?}` |
| `sdk` | `{project, configuration}` | whether the SDK it needs is there |

You need not work out which test the cursor is inside: DevForge finds it from `places` and how the code is indented, and asks `produce` with the line where that test begins. The program reports its tests with lines of the form `##devforge-test {…}`.

To offer **Debug**, name a `debugger` and add the debug adapter with that `type`; the code then also answers `debug`:

```toml
[[extensions."org.devlive.devforge.platform.debugAdapter"]]
id = "toy"
type = "toy"
impl = "adapter"
```

`debug` gets what `launch` gets and answers `{request, arguments, launch, waitFor?}`: how to start the program so that it waits for a debugger, and what it writes when it is ready. `adapter` answers how to start the debug adapter, `{command, args?}`, or where one listens, `{host, port}`. If your language can stop and look into itself, as Ruby and Lua can, the crate `devforge-native` has an adapter (`line_adapter`) that talks to a small script in the program, so you need not write the protocol yourself.

## The SDK of a language

A plugin with code can let the user choose an SDK for each project in Settings → Toolchains. Depend on `org.devlive.devforge.toolchains` and contribute a provider:

```toml
[[extensions."org.devlive.devforge.toolchains.provider"]]
id = "toy"
impl = "sdk"
kind = "toy"
product = "Toy"
files = ["*.toy", "toy.toml"]
```

`files` names the files of a project the SDK is for: whole names, or an ending after a star. Only projects with one of them are asked about it, so that a project in another language never hears of yours. Always give it.

| Field | What it does |
| --- | --- |
| `id` | Names the provider |
| `impl` | The name your code is called by |
| `kind` | The kind of SDK: the heading in `.devforge/toolchains.toml`, and what `sdk` of a run configuration type names |
| `product` | The name users see, such as `Python` |
| `files` | The files of the projects it is for. The status bar goes by them for the open file |
| `downloads` | `false` only when neither its makers nor a package manager offer it: users then have to find it themselves |

Every provider gets a tab of its own in Settings → Toolchains, called by its `product`. Nothing else has to be registered.

| Method | Gets | Answers |
| --- | --- | --- |
| `detect` | nothing | `{toolchains: [...]}`, those on this computer |
| `requirements` | `{project}` | `{requirements: [{kind, version, recommended?, source: {file, detail}}], own?}`: what the project's version files ask for, and in `own` the version your plugin takes by itself when nothing is chosen, for the status bar |
| `verify` | `{dir}` | `{toolchain}`, for a folder the user adds |
| `remoteOptions` | nothing | `{vendors: [{id, name}], versions: [{major, earlyAccess?, support?}]}`: what the download window lets one choose from |
| `listRemote` | `{version?, vendors?}` | `{packages: [{id, vendor, vendorName, version, arch, size?, system?}]}`, those that match |
| `resolve` | `{id}` | `{url, filename, checksum, checksumType?, size?}` for an archive, with `checksumUrl` in place of `checksum` where its makers publish it apart, or `{run: {program, args, env}}` for a package manager |

A `toolchain` is `{kind, vendor?, version, arch, home, source: {type: "detected", how}, executables: {name: path}}`. An archive needs a SHA-256 or SHA-512 checksum, and its host has to be in `network` under `[permissions]`. The IDE asks the user before it downloads or runs anything, shows the progress and the log, and calls `verify` with what was unpacked.

In Rust, `devforge_native::sdk` finds and describes programs, `devforge_native::wanted` reads version files, and `devforge_fetched::Releases` and `Managed` answer the three methods about downloads:

```rust
fn call_extension(&self, cx: &Cx, implementation: &str, method: &str, args: Value) -> Result<Value> {
    match (implementation, method) {
        ("sdk", "detect") => Ok(sdk::answer("toy", &installed(), &describe)),
        ("sdk", "remoteOptions" | "listRemote" | "resolve") => {
            PACKAGES.answer(method, &args).unwrap_or(Ok(Value::Null))
        }
        // requirements, verify, and the methods of the run configuration type
        _ => Err(Error::new("plugin.extension.unsupported").with("method", method)),
    }
}
```

Ask the service `devforge:toolchains/registry@1.0.0` with `bound` and `{project, kind}` which SDK a project uses before you start a program. The choice itself is kept in the project's `.devforge/toolchains.toml`.

## A whole example

`plugins/samples/language-process` is a small language with all of this: colors aside, it has its SDK, the check before a run, a mark beside each program and the run itself. To make your own:

1. Create the plugin with a process of its own. This writes `plugin.toml`, `locales/en.json` and the Rust project `backend`:

   ```bash
   cargo run -p devforge-cli -- plugin new ./toy --id com.example.toy --runtime process
   ```

2. Declare in `plugin.toml` what the language has. Each `impl` is a name you choose; your code is called with it.
3. Answer in `call_extension`, by `impl` and method, as the tables on this page say. Lines count from 0.
4. Put every text users see in `locales/en.json`. An error is `Error::new("toy.missing")`, and its text has the key `error.toy.missing`.
5. Run `cargo build --release` in `backend`, copy the program to the place `entry` names, and [pack and try it](#try-it).

## Completion, navigation, and problems

A language server brings most of it at once. `command` starts one from the package; with `impl` your code says how to start one the user has:

```toml
[[extensions."org.devlive.devforge.platform.languageServer"]]
id = "toy"
languageId = "toy"
extensions = [".toy"]
impl = "server"
```

Always say when the server is missing. A file that is only colored, with no word why, looks like a fault. Do not leave the user to find it: ask, then download or install it. If that cannot be done, or after a refusal, answer `launch` with a text of yours, and ask for the start again with `language/start` when your setting changes:

```json
{ "missing": "missing.server" }
```

DevForge shows the text in the windows of the project, with a button to your settings. It takes it away once the server starts, and does not repeat it after the user closed it. With `"action": {"id": "download", "label": "<text key>"}` it shows a second button; clicking it sends you the event `platform.notice.action` with `{id: "missing-server:<server>", action}`. Answer `{ "waiting": true }` while you ask or download.

A project may hold several builds, or have its build in a folder below. If the server only reads the folder it is given, add `folders` to the answer of `launch`, the absolute paths of the builds. The `kotlin` plugin does so.

What the server reports with `$/progress` is a background task of the project, with its messages as the log. If they come in a notification other than `window/logMessage`, name it in `logs`. A jump that finds nothing meanwhile says that the project is still being read, or could not be.

A server with `workspace.textDocumentContent` shows files of libraries by itself. `shownAs` gives them an ending that is colored, such as `{ ".class" = ".toy" }`.

In Rust, `devforge_fetched::Servers` does all of this: the question, the download as a visible task, the start afterwards, and the banner after a refusal.

The same holds for the SDK. A provider of the toolchains plugin offers it for download: `devforge_fetched::Releases` for packages of the makers, `devforge_fetched::Managed` for those the system’s package manager installs. `cargo xtask rules` refuses a language plugin without either.

A server that offers `documentSymbolProvider` also gives the file structure and breadcrumbs, unless your `languageStructure` answers an outline of its own.

Without a server, `languageStructure` (colors, folding, the outline), `languageService` (completion, definitions, hover) and `fileChecker` (problems from a tool, when a file is opened or saved) are answered by your code.

The `kind` of a completion or of an entry of the outline chooses its icon: `class`, `struct`, `interface`, `enum`, `record`, `annotation`, `typeParameter`, `method`, `function`, `constructor`, `field`, `property`, `variable`, `constant`, `enumMember`, `value`, `unit`, `operator`, `module`, `package`, `keyword`, `snippet`, `element`, `event`, `color`, `reference`, `file`, `folder`. The pictures come from the set of icons the user chose, see [Icon plugins](../plugin-icons/).

A `formatter` is called with `{path, version, text}` and answers `{text}`. Where the project says how the file is indented, the arguments also have `indentation` (`{tabs, size, tabWidth}`, each only if it is said); follow it before your own settings. In Rust, `Indentation::of(&args)` reads it.

To read such rules from a file of your own, contribute a `fileStyle`:

```toml
[[extensions."org.devlive.devforge.platform.fileStyle"]]
id = "toystyle"
impl = "style"
sources = [".toystyle"]
```

Where a file named in `sources` is beside a file or in a folder above it, `style` is called with `{path}`. Answer what the rules say, and leave out the rest: `tabs`, `size`, `tabWidth`, `lineSeparator` (`lf`, `crLf`, `cr`), `encoding`, `bom`, `trimTrailingWhitespace`, and `finalNewline`. The editor, the formatters, and saving follow it.

## New files and links in the console

```toml
[[extensions."org.devlive.devforge.platform.fileTemplate"]]
id = "file"
text = "template.file"
extension = "toy"
body = "# $NAME$\n$END$"

[[extensions."org.devlive.devforge.platform.consoleFilter"]]
id = "trace"
pattern = '^\s*at (?<link>(?<file>[^\s:]+\.toy):(?<line>\d+))'
```

## External libraries

**External Libraries** in the project view shows what a project uses from others, and a file opened from there, by going to a declaration too, is found in it. A plugin with code says where they are:

```toml
[[extensions."org.devlive.devforge.platform.projectLibraries"]]
id = "libraries"
impl = "libraries"
patterns = ["toy.lock", "**/toy.lock"]
```

Its code answers the method `libraries` with folders or archives. `devforge_native::libraries::answer` makes the answer from the SDK’s own library and the dependencies; `Host::libraries_changed` says that it is another now, such as after the user chose another SDK.

## What a language should have

- A mark beside every test and program, and **Run** in the menus of the editor and the project view.
- One test, the tests of a file, and those of a folder.
- The tree of test results, with the reason of a failure.
- With code: the SDK and the dependencies in **External Libraries**.
- With code: a check of the SDK before anything starts, and debugging if there is a debug adapter.

`plugins/samples/language-demo` is a language made with a manifest alone, `plugins/samples/language-process` a small one with code. The `ruby` plugin has everything, completion and debugging too. The [extension point reference](../extension-points/) lists every field.

## Try it

```bash
cargo run -p devforge-cli -- plugin pack ./toy --output ./toy.dfp
```

Install the `.dfp` file from the plugin manager, see [Manage plugins](../plugins/). Raise `version` in `plugin.toml` for every change you publish: of two copies of a plugin DevForge uses the newer one. [Package, sign, and publish](../plugin-publishing/) says how others get it.
