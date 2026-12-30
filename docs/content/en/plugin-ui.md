## Messages

Every text a user sees is a key into the plugin's own messages, never literal text. English lives in `locales/en.json` as a flat object; other languages come from language packs, so a plugin ships English only.

```json
{
  "plugin.name": "Hello",
  "action.say": "Say Hello",
  "settings.greeting": "Greeting",
  "counter.value": "{count, plural, one {# click} other {# clicks}}"
}
```

Messages use ICU message format. Keep apostrophes out of messages that have placeholders; ICU treats them as quotes. Errors returned by a plugin are codes with parameters, translated by the same files.

## Actions and menus

An action puts a command in menus, the context menus of the editor and the project view, and the keymap. `when` decides where it is offered; the user can rebind `keybinding` in Settings.

```toml
[[actions]]
id = "com.example.hello.say"
command = "com.example.hello.say"
text = "action.say"
when = "window.kind == 'project'"
groups = ["ProjectView.Popup.New"]
keybinding = "CmdOrCtrl+Alt+H"
```

What each field does, the keys for `when`, and all menus for `groups` are listed in the [manifest reference](../plugin-manifest/).

## Settings

Settings are JSON Schema, written in the manifest or kept in a file. The settings dialog draws the page with its own controls; values are stored per user, and a project or an organization policy can override them.

```toml
[settings]
page = { id = "hello", title = "settings.title", parent = "languages" }

[[settings.properties]]
key = "greeting"               # stored as hello.greeting
type = "string"
default = "Hello"
title = "settings.greeting"
description = "settings.greeting.hint"

[[settings.properties]]
key = "repeat"
type = "integer"
minimum = 1
maximum = 10
default = 1
title = "settings.repeat"
```

The `[settings]` table:

<!-- fields:settings -->

Its `page`:

<!-- fields:settings-page -->

Each setting:

<!-- fields:setting -->

A page that is divided into groups can show the settings of other plugins: `page = { parent = "ai", group = "models" }` puts them there instead of on a page of their own. The AI page has the groups `models`, `agent`, `tools`, and `organization`.

Without a `page` table, the page is named after the plugin. Use `schema = "settings.schema.json"` instead of `properties` for a long list. Raise `version` when stored values need migrating.

A setting that names a program or a folder of the user’s computer says so, and can have the plugin find it:

```toml
[[settings.properties]]
key = "compiler"
type = "string"
x-choices = "file"             # a program; "directory" for a folder
x-detect = "settings"          # an implementation of the plugin's code
default = ""
title = "settings.compiler"
```

The page then has a button to browse for it, and a line that says what was found. For `x-detect`, the plugin’s code is asked `detect` with `{key, value, project?}` and answers `{choices: [{value, detail?}], uses?, downloads?}`: the paths it found, the one it uses by itself first; the path that the setting’s own value comes to, or null when nothing is there; and whether the plugin downloads one when none is found. The user may choose the program or a folder it is in, so accept both.

With settings sync, the values of switches, numbers, and choices (`enum`) are shared between the computers of a user; texts, lists, and objects are not, as they may hold a password or a path. Set `"x-sync" = true` on a setting to share it anyway, or `"x-sync" = false` on one that is about a single computer or gives a consent.

## Tool windows

A tool window is a panel at the left, right, or bottom of a project window. It is drawn in one of three ways:

| Kind | Key | Permission | Use for |
| --- | --- | --- | --- |
| Declarative view | `view = "ui/views/x.toml"` | `toolwindow` | trees, lists, and forms the host draws |
| UI module | `module = "ui/x.js"` | `toolwindow`, `ui-module` | interactive panels made of the host's components |
| Sandboxed page | `webview = "ui/x.html"` | `toolwindow`, `webview` | existing web content |

```toml
[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "counter"
anchor = "bottom"
button = false                 # optional: opened from “…” until the user wants a button
title = "toolwindow.counter"
icon = "terminal"
module = "ui/module/index.js"
```

A UI module is a plain ES module. Its default export receives the host SDK (React, the component library, and `t` for messages) and returns the component to mount. Style it with the host's components and design variables (`var(--df-…)`) so it follows every theme.

```js
export default function define(sdk) {
  const { React, ui } = sdk;
  return function Panel() {
    const [count, setCount] = React.useState(0);
    return React.createElement(ui.Button, { onClick: () => setCount((n) => n + 1) }, sdk.t("counter.value", { count }));
  };
}
```

What the SDK holds:

| Name | What it does |
| --- | --- |
| `apiVersion`, `plugin` | The version of this interface, `1`, and the plugin’s id |
| `React` | The host’s React. Do not bundle your own |
| `ui` | The host’s components, such as `Button`, `Empty`, `Spinner`, and `Tabs`; also `CodeField` (a small code editor), `Markdown`, and `ConsoleText` |
| `t(key, values?)` | The text of a key of the plugin’s messages, in the user’s language |
| `backend.call(method, params?)` | Calls the plugin’s own code and resolves with its answer; the code is started if need be |
| `backend.on(topic, handler)` | Hears what the plugin’s code emits under `topic`; returns a function that stops it |
| `run(command, args?)` | Runs a command, also one of DevForge |
| `onCommand(command, handler)` | Takes one of the plugin’s own commands when a menu or shortcut runs it; returns a stop |
| `openFile(path, at?)` | Opens a file in the editor; `at` is `{line, from, to}`, the line from 0 |
| `activeFile()`, `onActiveFile(listener)` | The path of the file the user works in, or `null`, and a call each time it changes |
| `openToolWindow(id)` | Opens a tool window by its full id, `<plugin>.<window>` |
| `openSettings(page, part?)` | Opens one of the plugin’s own `settingsPage` pages; `part` is given to its module |
| `openProject(path)` | Opens a folder as a project in its own window, or shows the window it has |
| `openUrl(url)` | Opens an `http` or `https` address in the browser |
| `showDiff({title?, left, right})` | Compares two texts (`{title?, text}`) or two pictures (`{title?, picture}`) |
| `showMerge({title?, ours, base, theirs})` | Shows a three-way merge; resolves with the text applied, or `null` |
| `applyChanges({title, changes})` | Changes several files as one step that can be undone, see below |
| `saveFiles()` | Saves every file with unsaved changes. Call it before something reads them from disk |
| `pickFile()`, `pickFolder()` | Lets the user choose a file or folder; its path, or `null` |
| `saveFile(name)`, `saveText(name, text)` | Asks where to save; `saveText` writes the text too |
| `linksIn(line, folder?)` | Finds the files and addresses in a line of a program’s output |
| `ai.commitMessage(diff, root?)` | A commit message for a diff, by the model the user chose for commits |
| `ai.toAgent({files?, path?})` | Opens the Agent with these attached to the next message |

`saveText`, `openSettings`, `ai`, and `ai.toAgent` may be missing in older versions: check before calling, as in `sdk.openSettings?.("page")`. Calls that fail reject with `{code, params}`; show it with `sdk.t("error." + code, params)`.

`sdk.pickFile()` and `sdk.saveFile(name)` open the system file dialogs. They return the full path of the file the user chose, or `null` when the user cancels. The plugin's own backend code reads or writes the file.

`sdk.openProject(path)` opens a folder as a project in its own window, or shows the window that already has it.

`sdk.applyChanges({ title, changes })` edits files as one change that the user can undo. Each entry of `changes` has a `path`, `kind: "edit"`, and `edits` with `start` and `end` in bytes, the `old` text, and the new `text`. A file open in an editor is changed there and left unsaved.

`sdk.run(command, args)` runs a command. One of the plugin’s own commands that its code does not register goes to its UI modules (`sdk.onCommand`), and `<plugin>.<window>.<name>` opens that tool window first, as a menu action does.

`sdk.linksIn(line, folder)` finds the files and web addresses in a line of a program's output, as the run console does. Each link has `start` and `end` in the line and `open()`. `folder` is where the program ran.

## Keys of the editor

A plugin can edit with the keys of another editor. Its module gets every key pressed in a text editor before the editor does. It needs the `ui-module` permission, and `setting` names a yes/no setting of the plugin that turns it on.

```toml
[[extensions."org.devlive.devforge.platform.editorKeys"]]
id = "sample"
module = "ui/keys/index.js"
setting = "enabled"
```

The default export receives the SDK and returns a function that is called for each editor with the editor and the plugin's settings. It returns `key(event)`, which says whether the key was handled, `typing()`, which says whether typed text goes into the file, and optionally `moved()`, called when the text or the selection changed by something else.

```js
export default function define(sdk) {
  return function attach(editor, settings) {
    return {
      typing: () => true,
      key(event) {
        if (!event.ctrlKey || event.key !== "j") return false;
        const { head } = editor.selection();
        editor.change([{ from: head, to: head, insert: "\n" }], head + 1);
        return true;
      },
    };
  };
}
```

The editor has `text()`, `selection()`, `select(anchor, head)`, `change(edits, head)`, `group(on)` for what is undone together, `undo(times)`, `redo(times)`, `run(command)`, `save()`, `close()`, `scroll(where)`, `page()`, `indent()`, `copy(text)`, `paste()`, and `show({ block, mode, line })` for a block cursor and the line below the text. The `vim` plugin is a complete example.

## File editors

A plugin can show a kind of file its own way instead of as text, such as a notebook as its cells. This needs the `ui-module` permission:

```toml
[[extensions."org.devlive.devforge.platform.fileEditor"]]
id = "notebook"
title = "editor.notebook"
extensions = [".ipynb"]
module = "ui/notebook/index.js"
```

The component gets the file as `file`:

```js
export default function define(sdk) {
  return function Editor({ file }) {
    // file.path, file.name, file.readonly
    // file.text()                    its text now, with changes not saved
    // file.setText(text, group)      changes it; edits of one group are undone together
    // file.onText(listener)          something else changed it, such as undoing
    // file.onCommand(handler)        a command of the menus; return true when it was carried out
    // file.onClosed(listener)        no tab has it open any more
  };
}
```

The IDE saves, undoes and tells changes on disk, as for any file. A text field undoes its own typing; mark one that only takes the keys with `data-undo="file"`, and undoing there undoes in the file. A switch above the editor shows the text instead: the component goes then, but `onClosed` is only called once the file is closed. `ui.CodeField` takes a file name as `language` to color its text, and `ui.Markdown` and `ui.ConsoleText` show `text` of those kinds.

For files that are not text, add `binary = true`; without `extensions` the editor takes any such file that no other one names. Its component gets another `file`, for reading only:

```js
// file.path, file.name, file.size
// await file.bytes(from, length)      a Uint8Array of at most 1 MiB; fails with an Error to show
// await file.entries()                the files in a ZIP archive: {root, entries}; open one with sdk.openFile(root + name)
```

Files with one of its `extensions` open in it even when their bytes look like text. If such files have a text, name a second module with `textModule`, so that the AI can read them: the Agent's file tool and `@file` then get what it gives. Its default export gives a function instead of a component, which takes the same `file` and resolves with the text, or rejects with an `Error` to show. It runs without the editor being open.

`sdk.ai.toAgent({ files, path })` opens the AI Agent with something for the user's next message: `files` are attached (pictures, and texts of up to 256 KB), and the file at `path` is mentioned. Of a document outside the project, the text its `textModule` gives is attached instead. It returns `false`, and does nothing, when there is no Agent, or when a file outside the project has no such module.

When the file changes on disk, the component gets a new `file` with the new size. Read it again and keep the user's place.

## Draw blocks of code

A `codeBlock` plugin draws code blocks of a language in Markdown previews and AI answers, and whole files if it names `extensions`:

```toml
[[extensions."org.devlive.devforge.platform.codeBlock"]]
id = "sample"
languages = ["sample"]
extensions = [".sample"]
module = "ui/sample/index.js"
```

The default export gives a function instead of a component. It takes the text and `{ dark }`, and resolves with `{ svg, width, height }`. Reject with an `Error` whose message says what is wrong with the text. The SVG is shown as a picture, so nothing in it runs or loads.

## The first-run wizard

A plugin can add a step to the wizard shown on first start. A step shows settings (of any plugin) with the same controls as the settings dialog; it needs no UI code. Steps with no setting that exists are left out.

```toml
[[extensions."org.devlive.devforge.platform.onboarding"]]
id = "style"
title = "onboarding.style"
description = "onboarding.style.hint"
settings = ["hello.greeting", "editor.tabSize"]
order = 50                     # smaller first; 0–9 belong to the platform
```

See the [sample plugins](https://github.com/devlive-community/devforge/tree/dev/plugins/samples) for a declarative view, a UI module, and a sandboxed page you can copy.
