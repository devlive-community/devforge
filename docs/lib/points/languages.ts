import { desktop, extensions, filenames, id, impl, title, within, type Points } from "./types";

const at = "{path, version, text, offset}";

/** What files are, and what the editor does with them. */
export const languages: Points = {
  language: {
    does: ["Says which files are of a language and how its comments and strings are written. Commenting lines out, searches for names in code and indentation go by it.", "说明哪些文件属于某种语言，以及注释和字符串的写法。注释代码行、在代码中查找名称以及缩进都以它为准。"],
    sources: [desktop("languages", "LanguagePayload")],
    fields: {
      id: ["The language’s name in other entries, such as `toy`. Give the same one everywhere.", "其他条目引用该语言时使用的名称，如 `toy`，各处要写相同的值。"],
      extensions,
      filenames,
      lineComments: ["What starts a comment that ends with the line; the first one is used to comment lines out: `[\"//\"]`.", "单行注释的开头，如 `[\"//\"]`；注释代码行时使用第一个。"],
      blockComments: ["Pairs of what begins and ends a comment: `[[\"/*\", \"*/\"]]`.", "成对的块注释开头和结尾，如 `[[\"/*\", \"*/\"]]`。"],
      strings: ["What begins and ends a string, the longest first: `['\"\"\"', '\"']`.", "字符串的定界符，长的写在前面，如 `['\"\"\"', '\"']`。"],
      escape: ["The character that takes the meaning of the next one in a string, mostly `\\\\`.", "字符串中的转义字符，通常是 `\\\\`。"],
      wordChars: ["Characters that names hold besides letters and digits; `_` when left out. `\"_$\"` for Java.", "名称中除字母和数字外允许的字符，省略时为 `_`。Java 写 `\"_$\"`。"],
      product: ["What the user reads, such as `C#`; not translated. The `id` with a capital letter when left out.", "显示给用户的名称，如 `C#`，不翻译。省略时为首字母大写的 `id`。"],
      sourceFolders: ["Folders whose sub-folders name packages, such as `[\"kotlin\"]` for `src/main/kotlin`. Templates of new files take `$PACKAGE$` from there when no build tool says it.", "其下级文件夹对应包名的文件夹，如 `src/main/kotlin` 写 `[\"kotlin\"]`。构建工具没有说明时，新建文件模板的 `$PACKAGE$` 由此得出。"],
      namedIn: ["Endings of files that name something of the language in full (`a.b.Order`), such as `[\".xml\"]`. When it is renamed, the name is changed there too.", "会用全名（`a.b.Order`）引用该语言内容的文件后缀，如 `[\".xml\"]`。重命名时会同步修改这些文件。"],
      importedIn: ["As `namedIn`, for files that import the full name and then use the simple one; both are changed.", "同 `namedIn`，用于先导入全名、再使用简单名称的文件，两种写法都会修改。"],
      tabs: ["`true` for languages whose lines must be indented with tabs, such as makefiles, whatever the user’s settings say.", "写 `true` 表示必须用制表符缩进的语言，如 makefile，不受用户设置影响。"],
    },
  },
  textmateGrammar: {
    does: ["Colors files with a TextMate grammar. The colors come from the theme.", "用 TextMate 语法为文件着色，颜色来自主题。"],
    sources: [desktop("plugins", "GrammarPayload")],
    fields: {
      language: ["The `id` of the language.", "语言的 `id`。"],
      scopeName: ["The grammar’s own name, as its `scopeName` says: `source.toy`.", "语法文件中 `scopeName` 的值，如 `source.toy`。"],
      grammar: ["The grammar file of the package, `.tmLanguage.json` or `.tmLanguage`.", "包内的语法文件，`.tmLanguage.json` 或 `.tmLanguage`。"],
      extensions,
      filenames,
    },
    example: `[[extensions."org.devlive.devforge.platform.textmateGrammar"]]
language = "toy"
scopeName = "source.toy"
grammar = "grammars/toy.tmLanguage.json"
extensions = [".toy"]`,
  },
  languageServer: {
    does: ["Starts a language server (LSP) for the files of a project. It may bring completion, going to declarations, hover, renaming, the file structure and problems at once. Give `command` or `impl`.", "为项目中的文件启动语言服务器（LSP），可一次提供补全、跳转、悬停、重命名、文件结构和问题检查。`command` 与 `impl` 二选一。"],
    sources: [desktop("language_servers", "ServerPayload")],
    fields: {
      id: ["Names the server; `<plugin id>/<id>` in the routes of capabilities.", "服务器的标识，在功能分配中写作 `<插件 id>/<id>`。"],
      languageId: ["The language’s name in the protocol, as the server expects it.", "协议中使用的语言名，以服务器的要求为准。"],
      languageIds: ["Other names for some endings: `{ \".tsx\" = \"typescriptreact\" }`.", "某些后缀使用的其他语言名，如 `{ \".tsx\" = \"typescriptreact\" }`。"],
      extensions,
      filenames,
      command: ["A program of the package; `{target}` and `{exe}` stand for the platform and `.exe`. Needs `process = [\"@plugin:<the same path>\"]`.", "包内的程序，`{target}` 和 `{exe}` 代表平台和 `.exe`。需要权限 `process = [\"@plugin:<相同路径>\"]`。"],
      args: ["The arguments of `command`.", "`command` 的参数。"],
      impl: ["The plugin’s code that says how to start it, for a server the user installed or that is downloaded.", "由插件代码说明如何启动，适用于用户已安装或需要下载的服务器。"],
      initializationOptions: ["Sent to the server as it starts; what goes in is the server’s matter.", "启动时发送给服务器的选项，内容由服务器规定。"],
    },
    methods: [
      { name: "launch", given: "{project, server}", answers: "{command, args?, env?, cwd?, initializationOptions?, settings?} | {missing, action?} | {waiting: true}", does: ["How to start it, `command` an absolute path. `{missing: \"<text key>\"}` when there is none and you could not get it: the project’s windows show that text, with a button to your settings, until it starts. `action` (`{id, label}`) adds a button that sends you `platform.notice.action`. `{waiting: true}` while you see to it yourself, by asking, downloading or offering it; `language/start` starts it later. `settings` answer the server’s questions about its configuration.", "如何启动，`command` 为绝对路径。没有服务器又无法取得时返回 `{missing: \"<文字的键>\"}`：项目的窗口会显示这段文字和打开插件设置的按钮，直到服务器启动。`action`（`{id, label}`）会多一个按钮，点击后插件收到 `platform.notice.action`。由插件自己询问、下载或提供安装时返回 `{waiting: true}`，之后用 `language/start` 启动。`settings` 用来回答服务器对配置的询问。"] },
    ],
  },
  languageService: {
    does: ["Completion, going to declarations, renaming and the like from the plugin’s own code, beside or instead of a language server. The code answers a method for each capability it names.", "由插件自己的代码提供补全、跳转、重命名等功能，可与语言服务器并存或代替它。写明的每项功能都由代码中的同名方法回答。"],
    sources: [desktop("language_services", "ServicePayload")],
    fields: {
      id: ["Names the service; `<plugin id>/<id>` in the routes of capabilities.", "服务的标识，在功能分配中写作 `<插件 id>/<id>`。"],
      language: ["The `id` of the language.", "语言的 `id`。"],
      impl,
      extensions,
      filenames,
      within,
      capabilities: ["What it can do, by the names of the methods below, and `diagnostics` when its `languageStructure` finds all problems of the language.", "它能提供的功能，写下方的方法名；如果它的 `languageStructure` 能找出该语言的全部问题，再加上 `diagnostics`。"],
      triggers: ["Characters that ask for completions as soon as they are typed: `[\".\"]`.", "输入后立即请求补全的字符，如 `[\".\"]`。"],
      signatureTriggers: ["Characters that show the parameters of a call: `[\"(\", \",\"]`.", "输入后显示调用参数的字符，如 `[\"(\", \",\"]`。"],
      adds: ["`true` for one that knows a few places others know nothing of, such as names a framework reads. It is asked first, and its completions are added to those of the others.", "写 `true` 表示它只了解其他提供者不懂的少数位置，例如框架读取的名称。它会最先被询问，补全结果与其他提供者的合并。"],
      injected: ["`true` when it also answers for its language inside files of others, such as SQL in a string.", "写 `true` 表示它也处理嵌在其他语言文件中的内容，例如字符串中的 SQL。"],
    },
    methods: [
      { name: "completion", given: "{path, version, text, offset, trigger}", answers: "{items: [{label, kind?, detail?, insert?, start?, end?, sort?, filter?, documentation?, snippet?, edits?}], incomplete?}", does: ["What can be written at `offset`. `kind` chooses the icon; `edits` are further changes, such as an import.", "`offset` 处可以写什么。`kind` 决定图标；`edits` 是附带的修改，例如添加 import。"] },
      { name: "hover", given: at, answers: "{markdown, start?, end?}", does: ["What to show about the name there.", "悬停在名称上时显示的内容。"] },
      { name: "definition", given: at, answers: "[{path, start, end}]", does: ["Where it is declared; `[]` asks the next provider.", "声明的位置；返回 `[]` 时询问下一个提供者。"] },
      { name: "implementation, typeDefinition, references", given: at, answers: "[{path, start, end}]", does: ["What implements it, the declaration of its type, and every use of it.", "实现它的位置、它的类型的声明，以及所有使用它的位置。"] },
      { name: "typeHierarchy, callHierarchy", given: at, answers: "[{name, kind, detail?, path?, start?, end?}]", does: ["The type or method there; then asked with `{item, direction}` for what is above or below it.", "该处的类型或方法；随后用 `{item, direction}` 询问它的上一级或下一级。"] },
      { name: "signatureHelp", given: "{path, version, text, offset, trigger}", answers: "{signatures: [{label, documentation?, parameters, active?}], active?}", does: ["The parameters of the call the cursor is in.", "光标所在调用的参数。"] },
      { name: "inlayHints", given: "{path, version, text, start, end}", answers: "[{offset, label, kind?, padLeft?, padRight?}]", does: ["Small texts shown between the code, such as types.", "显示在代码之间的提示，例如类型。"] },
      { name: "prepareRename, rename", given: at, answers: "{start, end, name}", does: ["Whether the name can be renamed; then, with `newName`, the changes in all files.", "该名称能否重命名；随后带上 `newName`，返回所有文件中的修改。"] },
      { name: "prepareMove, move, moveFolder", given: at, answers: "{kind, name, from, packages?}", does: ["Moves a class or a package and what names it.", "移动类或包，并更新引用它的地方。"] },
      { name: "prepareExtract, extract", given: "{path, version, text, start, end, kind}", answers: "{start, end, type, names, occurrences}", does: ["Makes a `variable`, `constant`, `field`, `parameter` or `method` of the selected code.", "把选中的代码提取为 `variable`、`constant`、`field`、`parameter` 或 `method`。"] },
      { name: "prepareInline, inline", given: at, answers: "{kind, name, occurrences, here}", does: ["Writes what a name stands for where it is used.", "把名称所代表的内容直接写到使用它的地方。"] },
      { name: "prepareChangeSignature, changeSignature", given: at, answers: "{name, returnType, parameters, methods}", does: ["Changes a method and all its calls.", "修改方法及其所有调用。"] },
      { name: "prepareSafeDelete, safeDelete", given: at, answers: "{kind, name, usages}", does: ["Deletes a declaration and shows where it is still used.", "删除声明，并列出仍在使用它的地方。"] },
      { name: "prepareMoveMembers, moveMembers", given: "{path, version, text, offset, direction}", answers: "{class, members, targets}", does: ["Moves members to a class above (`up`) or to those below (`down`).", "把成员移到上级类（`up`）或下级类（`down`）。"] },
      { name: "quickFixes, quickFix", given: at, answers: "{fixes: [{id, title, params}]}", does: ["The fixes for the problems there; then, with `fix`, the changes of one.", "该处问题的修复方式；随后带上 `fix`，返回所选修复的修改。"] },
    ],
    notes: [
      ["All offsets are bytes of `text`. Each method may answer `null` when it knows nothing there, and those that change code `{problem}`, a key of the plugin’s messages that says why not. All details: the documentation in the source linked above.", "所有偏移量都按 `text` 的字节计算。不了解该处内容时返回 `null`；会修改代码的方法无法执行时返回 `{problem}`，值为插件消息的键，说明原因。完整细节见上方链接的源码注释。"],
    ],
  },
  languageStructure: {
    does: ["Reads the shape of a file: colors, folding, the file structure and breadcrumbs, matching tags, growing the selection, and problems of syntax.", "读取文件的结构：着色、折叠、文件结构与面包屑、标签配对、扩大选区，以及语法问题。"],
    sources: [desktop("structure", "ProviderPayload")],
    fields: {
      id: ["Names the entry; it is the language too when `language` is left out.", "条目的标识；省略 `language` 时也作为语言名。"],
      language: ["The language it reads, by which pieces of it inside other files find it.", "它读取的语言，嵌在其他文件中的片段据此找到它。"],
      impl,
      extensions,
      filenames,
      within,
    },
    methods: [
      { name: "analyze", given: "{path, version, text, injectors?, problems?, wait?}", answers: "{folds, outline, pairs, ranges, diagnostics, highlights?, injections?}", does: ["All of it at once, positions in bytes. An entry of `outline` is `{name, detail?, kind, start, end, children}`; `kind` chooses its icon. `highlights` are `[{style, spans}]`; without them the grammar colors the file.", "一次返回全部内容，位置按字节计算。`outline` 的条目为 `{name, detail?, kind, start, end, children}`，`kind` 决定图标。`highlights` 为 `[{style, spans}]`，没有时由语法文件着色。"] },
    ],
  },
  languageInjector: {
    does: ["Treats a piece of one language’s files as another language, such as JSON in a YAML block. No code is needed.", "把某种语言文件中的一段当作另一种语言处理，例如 YAML 中的 JSON。不需要代码。"],
    sources: [desktop("injection", "InjectorPayload")],
    more: [{ name: "id", type: ["text", "文本"], required: false }],
    fields: {
      id,
      host: ["The language of the files, whose `languageStructure` finds the pieces.", "文件所用的语言，由它的 `languageStructure` 找出片段。"],
      language: ["The language of the pieces.", "片段所用的语言。"],
      place: ["Where in the file, in the words the host’s plugin understands, such as `value`.", "片段在文件中的位置，取值由文件语言的插件规定，如 `value`。"],
      pattern: ["Which of those places, as the host’s plugin understands it, such as `*.json`; all when left out.", "限定其中的哪些位置，写法由文件语言的插件规定，如 `*.json`；省略时为全部。"],
    },
  },
  capabilityRoute: {
    does: ["Which provider is asked first when several can do the same for a language. Users change it in the settings.", "多个提供者都能为某种语言提供同一功能时，先询问哪一个。用户可在设置中更改。"],
    sources: [desktop("capability_routes", "RoutePayload")],
    fields: {
      language: ["The `id` of the language.", "语言的 `id`。"],
      capability: ["`completion`, `hover`, `definition`, `implementation`, `typeDefinition`, `references`, `typeHierarchy`, `callHierarchy`, `signatureHelp`, `inlayHints`, `rename`, `move`, `extract`, `inline`, `changeSignature`, `safeDelete`, `moveMembers`, `quickFix` or `diagnostics`.", "`completion`、`hover`、`definition`、`implementation`、`typeDefinition`、`references`、`typeHierarchy`、`callHierarchy`、`signatureHelp`、`inlayHints`、`rename`、`move`、`extract`、`inline`、`changeSignature`、`safeDelete`、`moveMembers`、`quickFix` 或 `diagnostics`。"],
      providers: ["The order, each as `<plugin id>/<id>` of a `languageServer` or `languageService`. Others follow after them.", "先后顺序，每项为 `languageServer` 或 `languageService` 的 `<插件 id>/<id>`。没有列出的排在后面。"],
    },
  },
  formatter: {
    does: ["Formats a file when the user chooses **Reformat Code**.", "用户执行**重新格式化代码**时格式化文件。"],
    sources: [desktop("structure", "ProviderPayload", { hidden: ["language", "within"] })],
    more: [{ name: "first", type: ["true / false", "true / false"], required: false }],
    fields: {
      id,
      impl,
      extensions,
      filenames,
      first: ["`true` to be asked before the language’s own formatter. The code answers `{pass: true}` to leave a file to the others.", "写 `true` 时先于该语言自带的格式化程序。代码返回 `{pass: true}` 表示交给其他程序处理。"],
    },
    methods: [{ name: "format", given: "{path, version, text, indentation?}", answers: "{text}", does: ["The formatted text, or `{reason}`, a key of the plugin’s messages, when it does not format this one. `indentation` (`{tabs?, size?, tabWidth?}`) goes before the plugin’s own settings.", "格式化后的文本；不处理时返回 `{reason}`，值为插件消息的键。`indentation`（`{tabs?, size?, tabWidth?}`）优先于插件自己的设置。"] }],
  },
  fileStyle: {
    does: ["Reads how a project’s files are to be written (indentation, line ends, encoding) from files of a kind of its own, such as `.editorconfig`.", "从某种文件（如 `.editorconfig`）中读取项目文件的书写规则：缩进、换行符、编码等。"],
    sources: [desktop("file_styles", "Payload")],
    more: [{ name: "id", type: ["text", "文本"], required: false }],
    fields: { id, impl, sources: ["The names of the files with the rules. The code is asked only for files that have one beside or above them.", "写有规则的文件名。只有同级或上级目录中存在这类文件时才会询问代码。"] },
    methods: [{ name: "style", given: "{path}", answers: "{tabs?, size?, tabWidth?, lineSeparator?, encoding?, bom?, trimTrailingWhitespace?, finalNewline?}", does: ["Only what a rule says about the file. `lineSeparator` is `lf`, `crLf` or `cr`.", "只返回规则对该文件写明的部分。`lineSeparator` 为 `lf`、`crLf` 或 `cr`。"] }],
  },
  fileChecker: {
    does: ["Runs a tool over a file as it is opened and saved and shows what it finds in the editor, as a linter does.", "在打开和保存文件时运行检查工具，并在编辑器中显示发现的问题，例如代码风格检查。"],
    sources: [desktop("structure", "ProviderPayload", { hidden: ["language", "within"] })],
    fields: { id, impl, extensions, filenames },
    methods: [{ name: "check", given: "{project, path}", answers: "{findings: [{line, column?, length?, severity?, message, source?, code?}]}", does: ["The problems of the file on disk, lines and columns from 1. `severity` is `error`, `warning` or `info`; `key` and `params` may stand for `message`. `null` when it does not check the file.", "磁盘上该文件的问题，行列从 1 开始。`severity` 为 `error`、`warning` 或 `info`；可以用 `key` 和 `params` 代替 `message`。不检查该文件时返回 `null`。"] }],
  },
  codeGenerator: {
    does: ["What **Generate…** offers in the editor, such as constructors or getters.", "编辑器中**生成…**提供的内容，例如构造方法或 getter。"],
    sources: [desktop("structure", "ProviderPayload", { hidden: ["language", "within"] })],
    fields: { id, impl, extensions, filenames },
    methods: [
      { name: "generateActions", given: at, answers: "[{id, title, members?}]", does: ["What can be generated there. `members` (`[{id, label, detail?, group?, selected?}]`) are offered to choose from.", "该处可以生成什么。`members`（`[{id, label, detail?, group?, selected?}]`）供用户选择。"] },
      { name: "generate", given: "{path, version, text, offset, action, members}", answers: "{edits: [{start, end, text}], cursor?}", does: ["The changes, in bytes and in order, or `{reason}`, a key of the plugin’s messages.", "按顺序排列、以字节计算的修改；无法生成时返回 `{reason}`，值为插件消息的键。"] },
    ],
  },
  liveTemplate: {
    does: ["Abbreviations that become code when Tab is pressed, such as `fori`, and code to surround a selection with.", "按 Tab 键展开为代码的缩写，如 `fori`，以及用来包围选中内容的代码。"],
    sources: [desktop("templates", "SetPayload"), desktop("templates", "Template", { under: "templates[]." })],
    more: [{ name: "id", type: ["text", "文本"], required: false }],
    fields: {
      id,
      impl: ["Code that says which contexts apply at a place. Without it the templates apply anywhere in the files.", "用来判断某处适用哪些场景的代码。省略时，模板在这些文件的任何位置都可用。"],
      extensions,
      filenames,
      templates: ["The templates; their fields follow.", "模板列表，字段如下。"],
      "templates[].abbreviation": ["What is typed: `fori`.", "输入的缩写，如 `fori`。"],
      "templates[].description": ["Shown beside it: a key of the plugin’s messages.", "显示在旁边的说明，写插件消息的键。"],
      "templates[].body": ["The code. `$NAME$` is a field to fill in, `$END$` where the cursor ends, `$SELECTION$` the selected code, `$$` a `$`.", "展开的代码。`$NAME$` 是要填写的位置，`$END$` 为最后的光标位置，`$SELECTION$` 为选中的代码，`$$` 为一个 `$`。"],
      "templates[].contexts": ["Where it applies, in the words of `impl`, such as `[\"statement\"]`; anywhere when left out.", "适用的场景，取值由 `impl` 规定，如 `[\"statement\"]`；省略时不限。"],
      "templates[].defaults": ["What the fields hold at first: `{ INDEX = \"i\" }`.", "各填写位置的初始内容，如 `{ INDEX = \"i\" }`。"],
    },
    methods: [{ name: "templateContexts", given: "{path, version, text, offset, end?}", answers: "[\"statement\"]", does: ["The contexts that apply at `offset`; `[]` where none does, as in a comment.", "`offset` 处适用的场景；都不适用时（如注释中）返回 `[]`。"] }],
  },
  lineMarker: {
    does: ["Icons beside the line numbers that lead somewhere else, such as from an interface to what implements it.", "行号旁可以跳转到别处的图标，例如从接口跳到它的实现。"],
    sources: [desktop("markers", "Payload")],
    fields: { id, impl, extensions: ["Ends of the names of the files it marks; every file when left out.", "适用文件的后缀；省略时为所有文件。"] },
    methods: [{ name: "markers", given: "{path, text}", answers: "{markers: [{line, icon?, tooltip, params?, targets: [{path, start, end}]}]}", does: ["`line` from 1; `icon` one of `arrow-right`, `arrow-up`, `arrow-down`, `leaf` and `plug`; `tooltip` a key of the plugin’s messages.", "`line` 从 1 开始；`icon` 为 `arrow-right`、`arrow-up`、`arrow-down`、`leaf` 或 `plug`；`tooltip` 为插件消息的键。"] }],
  },
  lineAnnotator: {
    does: ["A text beside every line, such as who changed it last. Users turn it on from the menu of the line numbers.", "每一行旁边的文字，例如最后修改者。用户在行号的右键菜单中开启。"],
    sources: [desktop("annotations", "Payload")],
    fields: { id, title, impl, extensions: ["Ends of the names of its files; every file when left out.", "适用文件的后缀；省略时为所有文件。"], inline: ["`true` when its lines also say what to show after the text of the line the cursor is on.", "写 `true` 表示它还会给出光标所在行末尾显示的内容。"] },
    methods: [{ name: "annotate", given: "{path, text}", answers: "{lines: [{line, text, tooltip?, inline?, key?}]}", does: ["`line` from 1; lines with the same `key` belong together. Or `{reason}`, a key of the plugin’s messages: why there is none.", "`line` 从 1 开始；`key` 相同的行属于一组。没有内容时返回 `{reason}`，值为插件消息的键，说明原因。"] }],
  },
  changeTracker: {
    does: ["Knows how a file was before it was changed, as version control does. The editor marks changed lines, puts them back and stages them.", "提供文件修改前的内容，如版本控制。编辑器据此标记修改过的行，并可以还原或暂存。"],
    sources: [desktop("change_trackers", "Payload")],
    fields: { id, title: ["What the file is compared with: a key of the plugin’s messages.", "与什么内容比较，写插件消息的键。"], impl, staging: ["`true` when it can stage a change; the code then answers `stage`.", "写 `true` 表示可以暂存修改，此时代码要回答 `stage`。"] },
    methods: [
      { name: "base", given: "{path}", answers: "{text}", does: ["The file as it was, `text` null when it does not track it.", "修改前的内容；不跟踪该文件时 `text` 为 null。"] },
      { name: "stage", given: "{path, text}", does: ["Stages the file with this text.", "以这份文本暂存该文件。"] },
    ],
  },
  inlineCompletionProvider: {
    does: ["Suggests text at the cursor in gray, accepted with Tab.", "在光标处以灰色显示建议，按 Tab 接受。"],
    sources: [desktop("inline_completions", "Payload")],
    fields: { id, impl, priority: ["Higher is asked first; the first suggestion wins. 0 when left out.", "数字大的先被询问，采用第一个建议。省略时为 0。"], extensions: ["Ends of the names of its files. With neither this nor `filenames`: every file.", "适用文件的后缀。与 `filenames` 都省略时适用于所有文件。"], filenames },
    methods: [{ name: "complete", given: "{path, workspace, version, offset, prefix, suffix}", answers: "{items: [{text, range?}], final?}", does: ["The suggestion for the place between `prefix` and `suffix`. `range` replaces text elsewhere. `final: true` asks no other provider.", "`prefix` 与 `suffix` 之间的建议。`range` 表示替换其他位置的文本。`final: true` 表示不再询问其他提供者。"] }],
  },
};
