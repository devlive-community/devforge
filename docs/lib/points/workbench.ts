import { desktop, extensions, id, impl, module, order, title, type Points } from "./types";

/** Menus, windows, looks and files. */
export const workbench: Points = {
  actionGroup: {
    does: [
      "A group of menu entries, or a submenu. Actions, file templates and other groups name it in their `groups` or `group` to be in it.",
      "菜单中的一组条目或一个子菜单。动作、文件模板和其他菜单组在自己的 `groups` 或 `group` 中写上它，就会放进来。",
    ],
    sources: [desktop("plugins", "GroupPayload")],
    fields: {
      id: ["The name others put into `groups`, such as `ProjectView.Popup.New.Toy`; unique among all plugins.", "其他条目在 `groups` 中引用的名称，如 `ProjectView.Popup.New.Toy`，在所有插件中不能重复。"],
      text: ["What the submenu is called: a key of the plugin’s messages. Without `popup` it is not shown.", "子菜单的名称，写插件消息的键。没有 `popup` 时不显示。"],
      popup: ["`true` makes a submenu; `false`, the default, puts the entries into the parent menu between two separators.", "`true` 为子菜单；默认的 `false` 会把条目直接放进上级菜单，并用分隔线隔开。"],
      when: ["When it is shown; written as the `when` of an action.", "什么时候显示，写法与动作的 `when` 相同。"],
      groups: ["The groups it is in itself.", "它自己所在的菜单组。"],
    },
    example: `[[extensions."org.devlive.devforge.platform.actionGroup"]]
id = "ProjectView.Popup.New.Toy"
text = "plugin.toy.name"
popup = true
groups = ["ProjectView.Popup.New.Languages"]`,
  },
  toolWindow: {
    does: [
      "A panel at the left, the right or the bottom of the project window. Give exactly one of `view`, `module` and `webview`: it says how the panel is drawn.",
      "项目窗口左侧、右侧或底部的面板。`view`、`module`、`webview` 三者写其中一个，决定面板如何绘制。",
    ],
    sources: [desktop("plugins", "ToolWindowPayload")],
    fields: {
      id: ["Names the window; its full id is `<plugin id>.<id>`, which `sdk.openToolWindow` takes.", "窗口的标识，完整 id 为 `<插件 id>.<id>`，`sdk.openToolWindow` 使用它。"],
      title,
      anchor: ["Which side it is on at first: `left` (the default), `right` or `bottom`. Users can move it.", "最初位于哪一侧：`left`（默认）、`right` 或 `bottom`。用户可以移动它。"],
      icon: ["The picture of its button: the name of a built-in icon such as `terminal`. Without one the button shows the first letter of the title.", "按钮上的图标，写内置图标的名称，如 `terminal`。省略时按钮显示名称的第一个字。"],
      view: ["A view the host draws: a TOML file of the package with trees, lists and forms.", "由宿主绘制的视图：包内的一个 TOML 文件，描述树、列表和表单。"],
      module,
      webview: ["An HTML page below `ui/`, shown in a sandboxed frame. Needs the permission `ui = [\"webview\"]`.", "`ui/` 下的 HTML 页面，在沙箱框架中显示。需要权限 `ui = [\"webview\"]`。"],
      order: ["Where its button stands on its side: lower comes first. 0 when left out.", "按钮在该侧的排列位置，数字小的在前。省略时为 0。"],
      button: ["`false` gives it no button at first: users open it from “…”. For windows few people need all day.", "写 `false` 时默认不显示按钮，用户从“…”中打开。适合大多数人不常用的窗口。"],
    },
    example: `[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "notes"
title = "toolwindow.notes"
anchor = "right"
icon = "terminal"
module = "ui/notes/index.js"`,
  },
  statusBarWidget: {
    does: ["An entry of the status bar at the bottom of the window: a fixed text, or one that a UI module draws, with a popup if it likes.", "窗口底部状态栏中的一项：固定的文字，或由 UI 模块绘制，可以带弹出内容。"],
    sources: [desktop("plugins", "WidgetPayload")],
    fields: {
      id: ["Names the entry; its full id is `<plugin id>.<id>`.", "条目的标识，完整 id 为 `<插件 id>.<id>`。"],
      text: ["What it shows: a key of the plugin’s messages. With `module` it is the entry’s name, shown while the module loads or when it fails.", "显示的文字，写插件消息的键。使用 `module` 时它是条目的名称，在模块加载期间或加载失败时显示。"],
      tooltip: ["The text shown when the pointer rests on it: a key of the plugin’s messages.", "鼠标停留时显示的说明，写插件消息的键。"],
      alignment: ["The side of the status bar: `right` (the default) or `left`.", "位于状态栏哪一侧：`right`（默认）或 `left`。"],
      order,
      module,
    },
    example: `[[extensions."org.devlive.devforge.platform.statusBarWidget"]]
id = "current"
text = "status.current"
alignment = "right"
order = 5
module = "ui/current.js"`,
  },
  settingsPage: {
    does: [
      "A page of the settings dialog that the plugin draws itself. Plain settings need none: declare them in `[settings]` and the host draws the page.",
      "设置对话框中由插件自己绘制的页面。普通设置不需要它：写在 `[settings]` 中，宿主会绘制页面。",
    ],
    sources: [desktop("plugins", "ModulePagePayload")],
    fields: {
      id: ["Names the page. `sdk.openSettings(id)` of the same plugin opens it.", "页面的标识，同一插件可用 `sdk.openSettings(id)` 打开它。"],
      title,
      parent: ["The `id` of the page it is listed below, such as `languages`; at the top level when left out.", "上级页面的 `id`，如 `languages`；省略时位于最外层。"],
      module,
      sdks: ["`true` for the page where users choose SDKs: messages about a missing SDK lead there. The toolchains plugin has it.", "写 `true` 表示这里用来选择 SDK，缺少 SDK 的提示会打开它。目前由工具链插件使用。"],
    },
    example: `[[extensions."org.devlive.devforge.platform.settingsPage"]]
id = "toy"
title = "settings.toy"
parent = "languages"
module = "ui/settings.js"`,
  },
  theme: {
    does: ["Colors for the workbench, the editor and the terminal. Users choose it in **Settings > Appearance > Theme**.", "工作台、编辑器和终端的配色。用户在**设置 > 外观 > 主题**中选择。"],
    sources: [desktop("plugins", "ThemePayload")],
    fields: {
      id: ["Names the theme; its full id is `<plugin id>.<id>`. The user’s choice is kept under it, so do not change it.", "主题的标识，完整 id 为 `<插件 id>.<id>`。用户的选择按它保存，请不要更改。"],
      label: title,
      base: ["`light` or `dark`: colors the file does not name are taken from this one, and pictures choose their light or dark form by it.", "`light` 或 `dark`：文件中没有写的颜色沿用它的颜色，图片也据此选择浅色或深色形式。"],
      file: ["The JSON file of the package with the `colors`; see [Theme plugins](../plugin-themes/).", "包内写有 `colors` 的 JSON 文件，参见[开发主题插件](../plugin-themes/)。"],
    },
    example: `[[extensions."org.devlive.devforge.platform.theme"]]
id = "dusk"
label = "theme.dusk"
base = "dark"
file = "themes/dusk.json"`,
  },
  iconTheme: {
    does: ["Pictures for files, folders and the symbols of code (classes, methods and the like). Users choose the set in **Settings > Appearance > Icons**.", "文件、文件夹以及代码符号（类、方法等）的图标。用户在**设置 > 外观 > 图标**中选择。"],
    sources: [desktop("plugins", "KeySchemePayload")],
    fields: {
      id: ["Names the set; its full id is `<plugin id>.<id>`. The user’s choice is kept under it.", "图标集的标识，完整 id 为 `<插件 id>.<id>`，用户的选择按它保存。"],
      label: title,
      file: ["The JSON file of the package that says which picture is for what; see [Icon plugins](../plugin-icons/).", "包内的 JSON 文件，说明各图标的用途，参见[开发图标插件](../plugin-icons/)。"],
    },
    example: `[[extensions."org.devlive.devforge.platform.iconTheme"]]
id = "mine"
label = "icons.mine"
file = "icons.json"`,
  },
  keymap: {
    does: ["Another set of default keys for the actions. Users choose it in **Settings > Appearance > Keymap**; keys they set themselves go first.", "操作的另一套默认按键。用户在**设置 > 外观 > 快捷键**中选择，自己设置的按键仍然优先。"],
    sources: [desktop("plugins", "KeySchemePayload")],
    fields: {
      id: ["Names the scheme; its full id is `<plugin id>.<id>`. The user’s choice is kept under it.", "方案的标识，完整 id 为 `<插件 id>.<id>`，用户的选择按它保存。"],
      label: title,
      file: ["The JSON file of the package with the `keybindings`; see [Shortcut plugins](../plugin-keymaps/).", "包内写有 `keybindings` 的 JSON 文件，参见[开发快捷键插件](../plugin-keymaps/)。"],
    },
    example: `[[extensions."org.devlive.devforge.platform.keymap"]]
id = "mine"
label = "keymap.mine"
file = "keymaps/mine.json"`,
  },
  editorKeys: {
    does: ["Another way to type and move in the editor, such as Vim’s: a UI module gets every key before the editor does.", "编辑器中另一种输入和移动方式，如 Vim：UI 模块会在编辑器之前收到每次按键。"],
    sources: [desktop("editor_keys", "Payload")],
    fields: {
      id,
      module,
      setting: ["The `key` of a yes/no setting of the plugin that turns it on. Without one it is always on.", "本插件一个是否类设置的 `key`，用来开启它。省略时一直开启。"],
    },
    notes: [["What the module is given and answers: [UI, settings, and messages](../plugin-ui/).", "模块收到和返回的内容参见[界面、设置与消息](../plugin-ui/)。"]],
  },
  fileEditor: {
    does: ["Shows a kind of file in a way of its own instead of as text, such as a notebook as cells, or a picture.", "用专门的方式显示某种文件，而不是显示文本，例如把笔记本显示为单元格，或显示图片。"],
    sources: [desktop("file_editors", "Payload")],
    fields: {
      id,
      title: ["What the button that switches to it is called: a key of the plugin’s messages.", "切换按钮上的名称，写插件消息的键。"],
      extensions: ["Ends of the names of its files, with the dot and in lower case. With `binary` it may be left out: any file that is not text and that no other editor takes.", "适用文件的后缀，带点、小写。使用 `binary` 时可以省略，表示接受其他编辑器都不处理的非文本文件。"],
      binary: ["`true` for files that are not text. The module then gets their bytes and cannot change them.", "写 `true` 表示文件不是文本。此时模块得到的是字节，不能修改文件。"],
      module,
      textModule: ["For `binary`: a second UI module that gives the file’s text, which AI reads. It is run without opening the file.", "用于 `binary`：另一个 UI 模块，给出文件中的文字供 AI 读取。不打开文件也会运行。"],
    },
    notes: [["What the module gets as `file`: [UI, settings, and messages](../plugin-ui/).", "模块通过 `file` 得到的内容参见[界面、设置与消息](../plugin-ui/)。"]],
  },
  codeBlock: {
    does: ["Draws the code blocks of a language as a picture, in the Markdown preview and in AI answers.", "把某种语言的代码块画成图，用于 Markdown 预览和 AI 回答。"],
    sources: [desktop("code_blocks", "Payload")],
    fields: {
      id,
      languages: ["The words after the opening fence it takes, in lower case: `sample` for a block that starts with three backticks and `sample`.", "代码块开头三个反引号后面的语言名，小写，如 `sample`。"],
      extensions: ["Ends of the names of files that are one such block as a whole; they are drawn beside their text.", "整个文件就是一个这种代码块时的后缀，图会显示在文本旁边。"],
      module: ["The UI module that draws: its default export gives a function from the text to `{ svg, width, height }`. Needs the permission `ui = [\"ui-module\"]`.", "负责绘制的 UI 模块：默认导出返回一个函数，把文本变为 `{ svg, width, height }`。需要权限 `ui = [\"ui-module\"]`。"],
    },
  },
  fileTemplate: {
    does: ["An entry under **New** in the project view that makes a file with a text to begin with. Users can change it on the plugin’s settings page.", "项目视图**新建**菜单中的一项，创建带有初始内容的文件。用户可以在插件的设置页中修改它。"],
    sources: [desktop("file_templates", "Payload")],
    fields: {
      id: ["Names the template. What users changed is kept under it, so do not change it. `edit` and ids starting with `own.` are taken.", "模板的标识。用户的修改按它保存，请不要更改。`edit` 和以 `own.` 开头的已被占用。"],
      text: ["The name of the menu entry: a key of the plugin’s messages.", "菜单条目的名称，写插件消息的键。"],
      extension: ["The ending of the new file without the dot, such as `java`; the user types the name. Give this or `file`.", "新文件的扩展名，不带点，如 `java`；文件名由用户输入。与 `file` 二选一。"],
      file: ["The whole name instead: `Dockerfile`, made without asking for a name, or a pattern such as `$NAME$_test.go`.", "完整的文件名：`Dockerfile` 这样的名称不再询问，也可以写成 `$NAME$_test.go`。"],
      icon: ["The name of a built-in icon for the entry; without one it has the icon of such files.", "菜单条目使用的内置图标名称；省略时使用这类文件的图标。"],
      group: ["The menu group it goes to, declared with `actionGroup`. Without one it stands in **New** itself. Several templates belong in a submenu named as the plugin.", "所在的菜单组，用 `actionGroup` 声明。省略时直接位于**新建**中。有多个模板时，应放进与插件同名的子菜单。"],
      append: ["For a fixed `file`: when it is there already, add the lines it lacks instead of refusing.", "用于固定的 `file`：文件已存在时补上缺少的行，而不是拒绝创建。"],
      body: ["The text of the new file, with the variables below. Empty when left out.", "新文件的内容，可使用下面的变量。省略时为空文件。"],
    },
    notes: [
      [
        "In `body` and `file`: `$NAME$` is the name without folders and ending, `$PACKAGE$` the package of the folder, `$FOLDER$` the folder’s name as code can use it, `$DATE$` today as `YYYY-MM-DD`, `$END$` where the cursor goes, `$$` a `$`. `#if ($PACKAGE$)…#end` keeps what is between only when the variable is not empty.",
        "`body` 和 `file` 中可以使用：`$NAME$` 为不含文件夹和扩展名的名称，`$PACKAGE$` 为所在文件夹的包名，`$FOLDER$` 为可用于代码的文件夹名，`$DATE$` 为当天日期（`YYYY-MM-DD`），`$END$` 为光标位置，`$$` 为一个 `$`。`#if ($PACKAGE$)…#end` 只在变量不为空时保留中间的内容。",
      ],
    ],
  },
  fileOperation: {
    does: ["Hears of files before they are deleted, such as to keep their history.", "在文件被删除之前得到通知，例如用来保存历史记录。"],
    sources: [desktop("file_operations", "Payload")],
    fields: { id, impl },
    methods: [
      {
        name: "deleting",
        given: "{paths}",
        does: ["The files and folders about to be deleted, which are still there. They are deleted once it answered, failed or took too long.", "即将删除的文件和文件夹，此时仍然存在。返回、失败或超时后才会删除。"],
      },
    ],
    notes: [["After a file or folder was renamed or moved, running plugins get the event `platform.files.moved` with `{from, to}`.", "文件或文件夹重命名或移动后，正在运行的插件会收到事件 `platform.files.moved`，内容为 `{from, to}`。"]],
  },
  fileSystem: {
    does: ["Files that are not on disk, under a scheme of their own, such as decompiled sources. They open read-only.", "不在磁盘上的文件，使用自己的协议名，例如反编译的源码。打开后只能阅读。"],
    sources: [desktop("file_systems", "Payload")],
    fields: {
      scheme: ["The word before `:///` in the paths of its files, such as `decompiled`.", "这类文件路径中 `:///` 之前的名称，如 `decompiled`。"],
      impl,
      opens: ["Names of files that open through it instead of as they are: `[\"*.class\"]`.", "改为通过它打开的文件名，如 `[\"*.class\"]`。"],
      extension: ["The ending its files get in place of their own, without the dot, so that they are colored as that language: `java`.", "用来替换原扩展名的扩展名，不带点，使文件按该语言着色，如 `java`。"],
      title: ["What the view is called in the editor’s switch: a key of the plugin’s messages. For one with `views`.", "编辑器切换按钮中显示的名称，写插件消息的键。与 `views` 一起使用。"],
      views: ["The `scheme` of another file system this one is a second view of, such as bytecode beside decompiled source.", "另一个文件系统的 `scheme`，表示本项是同一文件的另一种视图，例如反编译源码旁的字节码。"],
    },
    methods: [{ name: "read", given: "{path}", answers: "{text}", does: ["The text of the file at `path`, given with its scheme.", "返回 `path` 处文件的文本，`path` 带有协议名。"] }],
  },
  onboarding: {
    does: ["A step of the wizard shown at the first start: settings to choose, drawn by the host.", "首次启动向导中的一步：由宿主绘制的若干设置。"],
    sources: [desktop("onboarding", "Payload")],
    fields: {
      id,
      title,
      description: ["A sentence below the title: a key of the plugin’s messages.", "标题下的说明，写插件消息的键。"],
      settings: ["The full keys of the settings to show, of any plugin: `[\"java.indentSize\"]`. A step none of whose settings exist is left out.", "要显示的设置的完整键，可以属于任意插件，如 `[\"java.indentSize\"]`。所列设置都不存在时，不显示这一步。"],
      order: ["Where the step stands: lower comes first; 0–9 belong to the platform. 50 when left out.", "步骤的位置，数字小的在前，0–9 留给平台。省略时为 50。"],
    },
  },
  projectGenerator: {
    does: ["Makes a project in a new folder, from a template or a service. The welcome window lists it with a form drawn from `schema`.", "在新文件夹中创建项目，可以来自模板或在线服务。欢迎窗口会列出它，并按 `schema` 绘制表单。"],
    sources: [desktop("new_projects", "Payload")],
    fields: {
      id,
      title,
      description: ["A sentence about what it makes: a key of the plugin’s messages.", "说明会创建什么，写插件消息的键。"],
      icon: ["The name of a built-in icon, such as `package`.", "内置图标的名称，如 `package`。"],
      impl,
      schema: ["The form: a JSON Schema object whose `properties` are the fields, written as settings are.", "表单：一个 JSON Schema 对象，`properties` 为各字段，写法与设置相同。"],
      nameFrom: ["The field whose last part names the project, such as `url` of a repository. Without one the user types a name.", "用哪个字段的最后一段作为项目名，如仓库的 `url`。省略时由用户输入名称。"],
      minutes: ["How many minutes making a project may take, 1 to 120; 5 when left out.", "创建项目最多可用的分钟数，1 到 120；省略时为 5。"],
    },
    methods: [
      { name: "generate", given: "{directory, name, options}", does: ["Writes the project into `directory`, which is empty; `options` holds what the form had. When it fails, the folder is removed.", "把项目写入空文件夹 `directory`，`options` 为表单的内容。失败时会删除该文件夹。"] },
      { name: "choices", given: "{key, options}", answers: "[{value, label?, detail?, group?}]", does: ["What can be chosen in the field `key`, for fields with `x-choices = \"provider\"`.", "字段 `key` 的可选项，用于写有 `x-choices = \"provider\"` 的字段。"] },
    ],
  },
  account: {
    does: ["Sign-in to a service, such as a code host. Accounts are listed on the **Accounts** settings page and lent to plugins with the permission `accounts = [\"credentials\"]`.", "登录某个服务，如代码托管平台。账号列在**账号**设置页中，并提供给拥有 `accounts = [\"credentials\"]` 权限的插件使用。"],
    sources: [desktop("accounts", "Payload")],
    fields: {
      id: ["Names the service. The code gets it with every call as `service`.", "服务的标识。每次调用都会以 `service` 传给插件代码。"],
      title,
      impl,
      host: ["The address of the service, such as `github.com`. Without one the user is asked, as for a server of their own.", "服务的地址，如 `github.com`。省略时询问用户，适用于自建的服务。"],
    },
    methods: [
      { name: "accounts", answers: "[{id, host, login}]", does: ["The accounts signed in.", "已登录的账号。"] },
      { name: "signInMethods", given: "{host}", answers: "{device, tokenPage}", does: ["Whether users sign in with a code shown to them (`device`), and the page where a token is made, if there is one.", "是否支持用显示的验证码登录（`device`），以及用来创建令牌的页面（如果有）。"] },
      { name: "deviceStart", given: "{host}", answers: "{session, userCode, verificationUri, interval, expiresIn}", does: ["Begins such a sign-in: the code to show, the page to type it on, how often to ask and for how long, in seconds.", "开始验证码登录：要显示的验证码、输入它的页面，以及询问间隔和有效时间（秒）。"] },
      { name: "devicePoll", given: "{session}", answers: "{status, account?}", does: ["`pending`, `slowDown`, `denied`, `expired`, or `done` with the account.", "`pending`、`slowDown`、`denied`、`expired`，或带有账号的 `done`。"] },
      { name: "tokenSignIn", given: "{host, token}", does: ["Checks the token and answers the account.", "检查令牌并返回账号。"] },
      { name: "signOut", given: "{id}", does: ["Forgets the account.", "移除该账号。"] },
      { name: "credential", given: "{host}", answers: "{username, password}", does: ["What reaches `host`; null without an account for it.", "访问 `host` 使用的凭据；没有对应账号时为 null。"] },
    ],
  },
};
