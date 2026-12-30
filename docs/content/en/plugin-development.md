## Scaffold a minimal plugin

The DevForge CLI scaffolds and packages plugins. Run these commands from the repository root with a target directory that does not already exist.

```bash
cargo run -p devforge-cli -- plugin new ./hello-devforge --id com.example.hello
cargo run -p devforge-cli -- plugin pack ./hello-devforge --output ./hello-devforge.dfp
cargo run -p devforge-cli -- plugin verify ./hello-devforge.dfp
```

The scaffold includes `plugin.toml` and `locales/en.json`. This minimal template contains a manifest. Add contributions for your extension points, or scaffold the relevant entry configuration with `--runtime wasm` or `--runtime process`.

## Declare contributions and permissions

A manifest defines a plugin ID, version, platform compatibility, dependencies, and contributions. Typical contributions include commands, settings pages, tool windows, grammars, language servers, project importers, and run configuration types. Declare the additional permissions the plugin needs.

DevForge supports process and WebAssembly plugins. The process SDK and WIT interfaces expose host capabilities through each runtime. Use public platform contracts and contribution interfaces.

## Add UI and messages

A tool window can use a declarative view, a plugin UI module, or a sandboxed WebView. User-facing plugin messages are defined in its English message file. A language pack can add translations.

## Long work and questions

Whatever may take longer than a moment runs as a background task: `start_project_task` of the process SDK when it is for a project, so that only its windows show it, otherwise `start_task`. A task never works in silence. The user sees its newest line below its title, and all of them under **Show details**.

| Call | What it does |
| --- | --- |
| `task.progress(fraction, step)` | How far it got, from 0 to 1, and the step it is at, a key of your messages. Each new step is also a line of the log |
| `task.log(level, text)` | A line as it is, such as the output of a tool |
| `task.say(text, params)` | A line in the user's language: a key of your messages with its parameters |
| `task.run(command, started)` | Runs a program and logs its command line and all it prints while it runs. `started` gets the program, to end it when the task is cancelled |
| `host.task_note(event)` | Shows in your task what a service of another plugin tells about your call. Call it for the event `SERVICE_NOTE`. The JVM Bridge plugin tells this way what it waits for |

Name the task's key as `task` when you download something: the platform then logs what it asks the user, the address, the size, and the progress.

Ask with a notice only where the question belongs: `host.notice(window, …)` in one window, `host.notice_project(project, …)` in the windows of a project. `host.notice_everywhere(…)` is for what concerns every project. A project in another language must not be asked about yours.

## Package and verify

Use `plugin pack` to assemble a `.dfp` package. For distribution, `plugin keygen`, `plugin sign`, and `plugin verify` create keys, add signatures, and verify package contents. Keep private keys separate from your plugin source. See [Manage plugins](../plugins/) for installation.

## Go further

- [Language plugins](../plugin-language/): colors, running, tests, debugging and completion for a language.
- [Theme plugins](../plugin-themes/), [icon plugins](../plugin-icons/) and [shortcut plugins](../plugin-keymaps/).
- [Manifest reference](../plugin-manifest/): every table and field of `plugin.toml`.
- [UI, settings, and messages](../plugin-ui/): actions, settings pages, tool windows, first-run steps, and themes.
- [Package, sign, and publish](../plugin-publishing/): signatures, verification, and repositories.
- [Extension point reference](../extension-points/) and [API reference](../api-reference/), generated from the sources.
- The [sample plugins](https://github.com/devlive-community/devforge/tree/dev/plugins/samples) in the repository.
