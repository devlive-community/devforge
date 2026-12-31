## The plugin table

Every package has a `plugin.toml` at its root. It starts with the schema version and the `[plugin]` table:

```toml
schema = 1

[plugin]
id = "com.example.hello"        # reverse domain name, lowercase
name = "plugin.name"            # a key of locales/en.json
version = "1.0.0"               # semantic version
license = "Apache-2.0"          # SPDX expression, or Commercial
runtime = "wasm"                # wasm | process; omit for data-only plugins
entry = "plugin.wasm"           # the component or executable inside the package
kind = "plugin"                 # plugin | pack | language-pack
dynamic = "auto"                # or false when every change needs a restart
category = "language"           # optional: offered at the first run as a language to work with

[plugin.vendor]
name = "Example"
url = "https://example.com"
```

<!-- fields:plugin -->

`[plugin.vendor]` says who makes it:

<!-- fields:vendor -->

The manifest’s other tables, each described below:

<!-- fields:manifest -->

## Compatibility and dependencies

```toml
[compatibility]
platform = ">=0.1.0, <1.0.0"
api = { "devforge:platform" = "^1.0" }
os = ["macos", "linux", "windows"]     # empty: every system
arch = ["x86_64", "aarch64"]           # empty: every architecture

[dependencies]
"org.devlive.devforge.toolchains" = ">=0.1.0, <1.0.0"

[optional-dependencies]
"org.devlive.devforge.git" = ">=0.1.0"

[incompatible]
"com.example.legacy" = "<2.0.0"
```

<!-- fields:compatibility -->

Version ranges are written as `^1.2`, `>=0.1.0, <1.0.0`, or `*`.

A plugin loads only when the platform version, its required dependencies, and the system match. Optional dependencies are loaded first when present. The plugin manager explains what is missing.

## Permissions

A plugin reaches nothing outside its package unless the manifest asks for it. The user sees the requested permissions before installing.

| Category | Entries | Lets the plugin |
| --- | --- | --- |
| `fs` | `project:r`, `project:rw` | read, or also write, the files of the open project |
| | `temp:rw`, `plugin-data:rw` | use temporary files, and a folder of its own that stays |
| | `user:~/.m2:r` | read one folder of the user |
| `process` | `@toolchain:<name>`, `@plugin:<path in package>`, `@shell` | start an SDK’s programs, a program of its package, or any command |
| `network` | `repo.maven.apache.org`, `*.example.com` | reach these hosts |
| | `@settings:<key>`, `*` | reach the address in a setting, or every host |
| `workspace` | `model:read`, `model:write` | read or change the project model: modules and dependencies |
| | `documents:read`, `documents:write` | read or change open files, unsaved changes included |
| | `index:read`, `vcs:read` | read the indexes, and the state of version control |
| `ui` | `toolwindow`, `statusbar`, `settings`, `editor` | add to these places |
| | `notifications`, `dialogs` | show notices and dialogs |
| | `ui-module`, `webview` | bring a UI module, or a web page |
| `secrets` | `own` | keep passwords in the system’s keychain, and read only its own |
| `accounts` | `credentials` | use the accounts the user signed in to |
| `ai` | `complete`, `ask`, `tools`, `agent`, `organization`, `audit` | use AI as described below |

```toml
[permissions]
fs = ["project:r"]
network = ["@settings:example.server"]
```

`ai = ["organization"]` lets a plugin set the organization's AI policy (`ai/organization`): a layer the user cannot widen, which can switch AI off, allow only some providers, lock the models of each role, forbid `@web`, cap the agent's mode, and with `hosts` let provider plugins reach only a private gateway. `ai = ["audit"]` hands the plugin each finished AI request's audit record (the event `ai.audited`, without request or answer text) to send to a central audit.

`ai = ["agent"]` lets a plugin run agent sessions (`ai/agentStart`, `ai/agentStatus`, `ai/agentStop`) in folders inside its own data folder, such as a Git worktree it made for a background task. A call that needs approval waits for the user, who finds the session in the agent’s window; the plugin hears `ai.agentFinished` when a session ends.

`ai = ["ask"]` lets a plugin ask the user's edit model about a file (`ai/ask`), as the user's AI settings allow. A question that holds the text of other files too (a review's) names them in `files`: each must lie inside the project and pass the AI ignore rules, and the request log lists them all.

## Activation

Code starts only when needed. Activation events list what starts it; a plugin with none starts when one of its extensions is first used.

```toml
[activation]
on = ["workspaceContains:**/pom.xml"]
```

| Event | Starts the plugin |
| --- | --- |
| `onStartup` | with DevForge. For what must be there from the first moment only: it makes every start slower |
| `workspaceContains:<glob>` | when a project is opened that has a matching file, such as `workspaceContains:**/*.toy` |

`onLanguage:`, `onFileType:`, `onView:`, `onCommand` as `command:`, and `onPlugin:` are accepted too, for later versions. They need not be written: a plugin with code starts anyway as soon as one of its commands, windows, services, or extensions is used.

## Contributions

Contributions go to extension points by their full id. The [extension point reference](../extension-points/) lists every point and the shape of its entries.

```toml
[[extensions."org.devlive.devforge.platform.fileTemplate"]]
id = "class"
text = "template.class"
extension = "java"
body = "public class $NAME$ {\n    $END$\n}\n"
```

Instead of `extension`, `file` gives the whole name: `$NAME$_test.go`, or `Dockerfile`, which is then made without asking for a name. `append = true` adds the missing lines to a file of a fixed name that exists already. `icon` names a built-in icon, and `group` puts the entry in a menu group you declare with the `actionGroup` point, such as a submenu of `ProjectView.Popup.New.Languages`. In `body`, `$PACKAGE$`, `$FOLDER$` and `$DATE$` are filled in too, and `#if ($PACKAGE$)…#end` stays only when there is a package.

Users can change every template without anything more in the manifest: DevForge adds **Templates for new files** to the settings page of your plugin, or makes that page if the plugin has no settings of its own. If the templates are in a submenu, its last entry leads there. Only what a user changes is kept, by the `id` of the template, so keep the ids the same from version to version. The ids `edit` and those that start with `own.` are taken.

Offer only the files of your own language or tool. For several templates, declare a submenu whose `text` is the name of your plugin (`plugin.<name>.name`), so that the menu, the plugin, and its settings page are called the same.

Actions, settings, and services have their own tables.

## Actions

An action is a command that users find in a menu, by a shortcut, or by searching for it:

```toml
[[actions]]
id = "com.example.hello.say"
command = "com.example.hello.say"
text = "action.say"
when = "window.kind == 'project'"
groups = ["Editor.Popup.Vcs"]
keybinding = "CmdOrCtrl+Alt+H"
```

<!-- fields:action -->

`when` compares keys with values, joined by `&&`, `||`, and `!`:

| Key | Value |
| --- | --- |
| `window.kind` | `project` or `welcome` |
| `os` | `macos`, `windows`, or `linux` |
| `item.kind` | in the project view: `file` or `dir` |

The menus for `groups`:

| Group | Where |
| --- | --- |
| `MainMenu.File`, `.Edit`, `.Navigate`, `.Refactor`, `.Run`, `.Vcs`, `.Window` | the main menu |
| `Editor.Popup`, with `.Ai`, `.Clipboard`, `.Code`, `.Navigate`, `.Refactor`, `.Run`, `.Vcs` | the context menu of the editor |
| `EditorTab.Popup`, with `.Close`, `.Path`, `.Split` | the context menu of a tab |
| `ProjectView.Popup`, with `.Edit`, `.New`, `.New.Languages`, `.New.Files`, `.Path`, `.Refactor`, `.Run`, `.Vcs` | the context menu of the project view |
| `ProjectView.Library`, with `.Path` | the context menu of files in **External Libraries**, which can only be read |

## Services

A service is code that other plugins call by the name of its interface:

```toml
[[services]]
interface = "example:hello/greeter@1.0.0"
impl = "greeter"
```

<!-- fields:service -->

Settings are described in [UI, settings, and messages](../plugin-ui/).

## Points of your own

A plugin may open points for other plugins. Their full id is the plugin id followed by the name.

```toml
[[extension-points]]
name = "archetype"
declarative = true          # entries are data
dynamic = true              # may change without a restart
```

<!-- fields:extension-point -->

## Resources

Large external components are declared, not packaged. They are downloaded on first use, checked against their hash, and shared between plugins.

The user is asked before the download, by the `version`, `size`, and `license` declared here, so fill them in. In `resources/ensure`, `component` adds a `name`, `why` (the key of one of your texts that says what it is for), and `setting` (the setting that names a program of the user's own). `net/download` takes the same `component`, with `version`, `size`, and `license`, for a file that is not declared; without it the user sees only the name of the file. Set `wanted` when the user has started something that waits for the component: they are then asked again after declining. Set `asked` only when the user has just chosen exactly this download. `net/allow` with `components` asks about several at once. A download that was declined fails with `download.declined`: show the error, and keep the rest of the plugin working.

```toml
[[resources]]
id = "server"
version = "1.40.0"
kind = "archive"                 # archive | file | jar
platform = "linux-x86_64"        # or any
url = "https://example.com/server-1.40.0.tar.gz"
mirrors = ["@settings:example.mirror"]
sha256 = "…"
size = 52428800
license = "EPL-2.0"
```

<!-- fields:resource -->

## Packs and language packs

A pack installs other plugins together. A language pack translates the platform and other plugins.

```toml
[plugin]
kind = "pack"

[pack]
members = [
  { id = "org.devlive.devforge.java", version = "^0.1" },
  { id = "org.devlive.devforge.gradle", version = "^0.1", optional = true },
]
```

The fields of a member:

<!-- fields:member -->

```toml
[plugin]
kind = "language-pack"

[language-pack]
locale = "fr-FR"
native-name = "Français"
targets = [{ plugin = "org.devlive.devforge.platform", version = ">=0.1.0", file = "translations/platform.json" }]
```

<!-- fields:language-pack -->

Run `devforge-cli plugin verify` on the package to check the manifest before publishing.
