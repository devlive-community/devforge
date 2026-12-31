import { desktop, id, impl, title, type Points } from "./types";

/** Running, testing, debugging and what a project is made of. */
export const running: Points = {
  runConfigurationType: {
    does: [
      "A kind of thing that can be run: a program, a test, a build. It gives run marks beside lines, **Run** in the context menus, the form of a run configuration, and a tree of test results. Say how with `rules`, needing no code, or with `impl`.",
      "一种可以运行的内容：程序、测试或构建。它带来行号旁的运行标记、右键菜单中的**运行**、运行配置表单和测试结果树。用不需要代码的 `rules`，或用 `impl` 说明如何运行。",
    ],
    sources: [desktop("run_configurations", "TypePayload")],
    fields: {
      id: ["Names the type; its full id is `<plugin id>/<id>`, kept in the project’s run configurations. Do not change it.", "类型的标识，完整 id 为 `<插件 id>/<id>`，会写入项目的运行配置，请不要更改。"],
      title,
      description: ["A sentence shown where a type is chosen: a key of the plugin’s messages.", "选择类型时显示的说明，写插件消息的键。"],
      icon: ["The name of a built-in icon, such as `play` or `test`.", "内置图标的名称，如 `play` 或 `test`。"],
      schema: ["The form of a configuration: a JSON Schema object whose `properties` are its fields. Needed with `impl`; with `rules` the form is made for you.", "配置表单：一个 JSON Schema 对象，`properties` 为各字段。使用 `impl` 时需要；使用 `rules` 时自动生成。"],
      impl: ["The name the platform calls the plugin’s code by. Give this or `rules`.", "平台调用插件代码时使用的实现名称。与 `rules` 二选一。"],
      rules: ["How tests and programs are found and run without code; its fields are described in [Language plugins](../plugin-language/).", "不写代码时，如何识别和运行测试或程序；字段说明见[开发语言插件](../plugin-language/)。"],
      debugger: ["The `type` of the `debugAdapter` that debugs it. The code then answers `debug`.", "用于调试的 `debugAdapter` 的 `type`。此时代码要回答 `debug`。"],
      tests: ["`true` when it runs tests: the console then shows them as a tree, and failed ones can be run again.", "写 `true` 表示运行的是测试：控制台以树显示结果，并可重新运行失败的测试。"],
      produces: ["`true` when the code can make a configuration from the place of the cursor (`produce`), as **Run** in the context menus needs.", "写 `true` 表示代码能根据光标位置生成配置（`produce`），右键菜单中的**运行**需要它。"],
      places: ["Ends of the names of the files in which lines are marked: `[\".rb\"]`. The code then answers `places`.", "在哪些文件的行旁显示标记，写后缀，如 `[\".rb\"]`。此时代码要回答 `places`。"],
      folders: ["`true` when it can run the tests of a whole folder. The code then answers `folder`.", "写 `true` 表示能运行整个文件夹中的测试。此时代码要回答 `folder`。"],
      sdk: ["The kind of SDK it needs, such as `python`. The code is asked `sdk` before anything starts; when it is missing, the user is told and led to choose one.", "所需 SDK 的类型，如 `python`。启动前会调用代码的 `sdk`；缺少时提示用户并引导其选择。"],
      builds: ["`true` when the project is built first. The code answers `module`, and the module’s `buildSystem` builds it.", "写 `true` 表示运行前先构建项目。代码回答 `module`，由该模块的 `buildSystem` 构建。"],
      attaches: ["`true` for programs that run elsewhere already: starting one only connects the debugger, and `launch` is not asked.", "写 `true` 表示程序已在别处运行：启动时只连接调试器，不会调用 `launch`。"],
      threads: ["`true` when the code can tell what a program’s threads do (`threads`).", "写 `true` 表示代码能给出程序各线程的状态（`threads`）。"],
      insteadOf: ["Full ids of types this one goes before where both could run a line, such as a framework’s application before a plain program.", "两种类型都能运行某一行时，本类型优先于这里列出的类型（完整 id），例如框架应用优先于普通程序。"],
      addresses: ["Patterns for lines in which a web program says where it listens, with the group `port` and optionally `scheme` and `path`. Users can then open it.", "匹配 Web 程序输出的监听地址，包含 `port` 分组，可选 `scheme` 和 `path`。用户可以据此打开页面。"],
    },
    methods: [
      { name: "launch", given: "{project, configuration: {name, type, options}, tests?}", answers: "{command, args?, env?, cwd?}", does: ["The program to start; `cwd` is the project when left out. `tests` are the ids of the tests to run again.", "要启动的程序；省略 `cwd` 时为项目文件夹。`tests` 为需要重新运行的测试 id。"] },
      { name: "debug", given: "{project, configuration, tests?}", answers: "{request, arguments, launch?, waitFor?, waitSeconds?}", does: ["How the adapter begins: `request` is `launch` or `attach`. `launch` is a program to start first, and `waitFor` what it writes once the debugger can connect.", "如何开始调试：`request` 为 `launch` 或 `attach`。`launch` 是需要先启动的程序，`waitFor` 是它可以被连接时输出的文字。"] },
      { name: "sdk", given: "{project, configuration}", does: ["Fails with an error that says what is missing when the SDK is not there.", "SDK 不存在时返回错误，说明缺少什么。"] },
      { name: "places", given: "{project, path, text}", answers: "{places: [{line, name, location?}]}", does: ["The lines, from 0, on which a program or test begins. `location` is what the test’s results name it by.", "程序或测试开始的行，从 0 计算。`location` 与测试结果中的标识相同。"] },
      { name: "produce", given: "{project, path, text, line}", answers: "{name, options}", does: ["The configuration for what is at `line`, from 0; `null` when nothing is.", "`line`（从 0 计算）处内容对应的配置；没有时返回 `null`。"] },
      { name: "folder", given: "{project, path, files}", answers: "{name, options}", does: ["The configuration for the tests of a folder; `files` are its files with an ending of `places`.", "运行文件夹中测试的配置；`files` 为其中符合 `places` 后缀的文件。"] },
      { name: "locate", given: "{project, location}", answers: "{path, line?}", does: ["Where a test is written, the line from 1.", "测试所在的位置，行号从 1 开始。"] },
      { name: "module", given: "{project, configuration}", answers: "{module, tests}", does: ["The module to build first, and whether its tests too.", "需要先构建的模块，以及是否包含测试。"] },
      { name: "threads", given: "{project, pid, program}", answers: "{text, deadlock?}", does: ["The threads of the running program as text.", "以文本给出正在运行的程序的线程。"] },
    ],
  },
  buildSystem: {
    does: ["Brings the project’s modules up to date before a run, and builds, rebuilds or cleans the whole project.", "在运行前更新项目的模块，并可构建、重新构建或清理整个项目。"],
    sources: [desktop("run_configurations", "BuildSystemPayload")],
    fields: {
      id: ["The key that the modules of the project model carry in their `properties`, written by the plugin’s `projectImporter`.", "项目模型中模块的 `properties` 里的键，由插件的 `projectImporter` 写入。"],
      impl,
      actions: ["What it can do to a whole project: `build`, `rebuild`, `clean`, `check`.", "能对整个项目执行的操作：`build`、`rebuild`、`clean`、`check`。"],
    },
    methods: [
      { name: "build", given: "{project, module, tests}", answers: "{command, args?, env?, cwd?}", does: ["What builds the module; `null` when there is nothing to do.", "构建该模块的命令；无需构建时返回 `null`。"] },
      { name: "make", given: "{project, action}", answers: "{steps}", does: ["The commands to run one after the other; none when the project is not one of its.", "依次执行的命令；项目不属于它时返回空列表。"] },
    ],
    example: `[[extensions."org.devlive.devforge.platform.buildSystem"]]
id = "toy"
impl = "build"
actions = ["build", "clean"]`,
  },
  executionTarget: {
    does: ["Another place to run configurations in than this computer, such as a container or a server.", "本机以外的运行位置，例如容器或服务器。"],
    sources: [desktop("execution_targets", "TypePayload")],
    fields: {
      id,
      title,
      description: ["A sentence about it: a key of the plugin’s messages.", "说明，写插件消息的键。"],
      schema: ["The form that describes one such place: a JSON Schema object.", "描述一个运行位置的表单：JSON Schema 对象。"],
      impl,
      platforms: ["The systems it is offered on: `macos`, `linux`, `windows`; all when left out.", "在哪些系统上提供：`macos`、`linux`、`windows`；省略时为全部。"],
    },
    methods: [
      { name: "launch", given: "{project, target, launch, debug?}", answers: "{launch, cleanup?}", does: ["A program of this computer that runs the given one there. `cleanup` is run once it ended.", "本机上的一个程序，由它在该位置运行给定的程序。`cleanup` 在结束后执行。"] },
      { name: "check", given: "{project, target}", answers: "{about}", does: ["Tries the place and says what it found in a line.", "测试该位置，并用一行文字说明结果。"] },
    ],
  },
  coverage: {
    does: ["Measures which lines a run went through; the editor and the project view show it.", "统计运行经过了哪些代码行，并显示在编辑器和项目视图中。"],
    sources: [desktop("coverage", "MeasurerPayload")],
    fields: { id, impl, types: ["The run configuration types it measures, as `<plugin id>/<id>`.", "适用的运行配置类型，写作 `<插件 id>/<id>`。"] },
    methods: [
      { name: "attach", given: "{project, configuration, launch}", answers: "{launch, data}", does: ["The command to run instead, and what the code needs later to find the results.", "改为执行的命令，以及之后查找结果所需的数据。"] },
      { name: "report", given: "{project, configuration, data}", answers: "{files: [{path, covered, partly, missed}]}", does: ["The lines of each file that ran, ran in part and did not, from 1.", "各文件中已执行、部分执行和未执行的行，从 1 开始。"] },
    ],
  },
  debugAdapter: {
    does: ["Connects a debugger over the Debug Adapter Protocol. Run configuration types name it in `debugger`. Give `command` or `impl`.", "通过调试适配器协议连接调试器，由运行配置类型的 `debugger` 引用。`command` 与 `impl` 二选一。"],
    sources: [desktop("debugger", "AdapterPayload"), desktop("debugger", "ExceptionFilter", { under: "exceptions[]." })],
    fields: {
      id,
      type: ["The word that run configuration types write in `debugger`.", "运行配置类型在 `debugger` 中填写的名称。"],
      command: ["An adapter in the package. Needs `process = [\"@plugin:<the same path>\"]`.", "包内的适配器程序。需要权限 `process = [\"@plugin:<相同路径>\"]`。"],
      args: ["The arguments of `command`.", "`command` 的参数。"],
      impl: ["The plugin’s code that says how to start the adapter or where it listens.", "由插件代码说明如何启动适配器或它监听的位置。"],
      exceptions: ["The kinds of exceptions it can stop at; their fields follow.", "可以在哪些异常处暂停，字段如下。"],
      reloads: ["`true` when it can put changed code into the running program. The code then answers `reload`.", "写 `true` 表示能把修改后的代码应用到正在运行的程序。此时代码要回答 `reload`。"],
      "exceptions[].id": ["The filter’s name in the adapter, such as `uncaught`.", "适配器中的过滤器名称，如 `uncaught`。"],
      "exceptions[].title": ["What it is called: a key of the plugin’s messages.", "显示的名称，写插件消息的键。"],
      "exceptions[].default": ["Whether it is on until the user chooses; `false` when left out.", "用户选择之前是否开启；省略时为 `false`。"],
    },
    methods: [
      { name: "adapter", given: "{project, type, arguments}", answers: "{command, args?, env?, cwd?}", does: ["How to start the adapter, or `{host, port}` of one that listens already.", "如何启动适配器；已在监听时返回 `{host, port}`。"] },
      { name: "reload", given: "{project}", answers: "{request, arguments?}", does: ["Builds what changed and answers the request that tells the adapter.", "编译修改过的内容，并返回通知适配器的请求。"] },
    ],
  },
  consoleFilter: {
    does: ["Links places in a program’s output, such as the lines of a stack trace. No code is needed.", "为程序输出中的位置加上链接，例如堆栈中的每一行。不需要代码。"],
    sources: [desktop("console_filters", "Payload")],
    fields: {
      id,
      pattern: [
        "A regular expression tried on each line. Its groups: `file` (required) the path or name, `line` and `column` from 1, `package` the folders with dots, `link` the text to link. With `message` the line is a problem too, a warning when the group `warning` matches.",
        "对每一行尝试的正则表达式。分组含义：`file`（必需）为路径或文件名，`line` 和 `column` 从 1 开始，`package` 为用点分隔的文件夹，`link` 为显示成链接的文字。有 `message` 时该行还会列为问题，`warning` 分组匹配时为警告。",
      ],
    },
  },
  projectImporter: {
    does: ["Reads a project’s build files into the project model: modules, source folders and dependencies.", "把项目的构建文件读入项目模型：模块、源码目录和依赖。"],
    sources: [desktop("workspace", "ImporterPayload")],
    fields: {
      id: ["Names the importer. What it brought is kept under it and replaced by its next import.", "导入器的标识。导入的内容按它保存，下次导入时替换。"],
      impl,
      patterns: ["Files of a project it is for, as globs from the project folder: `[\"pom.xml\"]`.", "适用于包含哪些文件的项目，写相对项目文件夹的通配符，如 `[\"pom.xml\"]`。"],
      watch: ["Files that import the project again when saved: `[\"**/pom.xml\"]`.", "保存后重新导入项目的文件，如 `[\"**/pom.xml\"]`。"],
    },
    methods: [{ name: "import", given: "{project}", answers: "{modules, libraries, sdk?}", does: ["The project as the model has it. When more is found out later, ask for `workspace/reimport`.", "以模型的形式返回项目。之后得到更多信息时，调用 `workspace/reimport`。"] }],
  },
  projectLibraries: {
    does: ["Tells what a project uses that is not its own, for **External Libraries** in the project view: the SDK and the dependencies of a language. Dependencies a `projectImporter` answers are there already.", "说明项目用到的、不属于项目自身的内容，显示在项目视图的**外部库**中：语言的 SDK 和依赖。`projectImporter` 已返回的依赖会自动显示，不必重复。"],
    sources: [desktop("libraries", "LibrariesPayload")],
    fields: {
      id,
      impl,
      patterns: ["Only projects with such a file are asked for, as globs from the project folder: `[\"go.mod\", \"**/go.mod\"]`.", "只询问包含这些文件的项目，写相对项目文件夹的通配符，如 `[\"go.mod\", \"**/go.mod\"]`。"],
      schemes: ["Schemes of files only the plugin can lead back to their library, such as those a language server makes up. `locate` is asked for them.", "只有插件才知道属于哪个库的文件的协议，例如语言服务自定义的地址。遇到时会调用 `locate`。"],
    },
    methods: [
      { name: "libraries", given: "{project}", answers: "{libraries: [{name, classes, sources?, sdk?}]}", does: ["`classes` and `sources` are folders or archives: `/x` or `jar:///x/a.jar!/`. The classes are shown, or the sources when the classes cannot be listed. `sdk: true` puts it before the others. When the answer becomes another, call `project/librariesChanged`.", "`classes` 和 `sources` 是文件夹或压缩包，如 `/x` 或 `jar:///x/a.jar!/`。显示 `classes`；无法列出时显示 `sources`。`sdk: true` 会排在最前。结果变化后调用 `project/librariesChanged`。"] },
      { name: "locate", given: "{path, uri}", answers: "{archive, entry}", does: ["For `schemes`: the file name of the archive and the class in it, `{archive: \"a.jar\", entry: \"org/x/A.class\"}`.", "用于 `schemes`：返回压缩包的文件名和其中的类，如 `{archive: \"a.jar\", entry: \"org/x/A.class\"}`。"] },
    ],
  },
  fileIndex: {
    does: ["An index over a project’s files that the platform builds by a rule, without code. The plugin reads it with `index/get` and `index/keys`.", "由平台按规则为项目文件建立的索引，不需要代码。插件用 `index/get` 和 `index/keys` 读取。"],
    sources: [desktop("declared_indexes", "IndexPayload"), desktop("declared_indexes", "ExtractorPayload", { under: "key." })],
    fields: {
      id: ["Names the index; it holds a dot: `maven.gav`.", "索引的标识，必须含有点，如 `maven.gav`。"],
      version: ["Raise it when the meaning of the keys changes: the index is built anew.", "键的含义改变时提高它，索引会重新建立。"],
      files: ["The files it reads, as globs for the end of their paths: `[\"pom.xml\"]`.", "读取的文件，写匹配路径末尾的通配符，如 `[\"pom.xml\"]`。"],
      key: ["What is taken from a file as a key, by one of the fields below.", "从文件中取出什么作为键，写下面字段之一。"],
      keys: ["Several of them instead of `key`.", "代替 `key`，写多个规则。"],
      "key.regex": ["A regular expression; every match is a key.", "正则表达式，每处匹配为一个键。"],
      "key.group": ["For `regex`: the group that is the key, by number or name; the whole match when left out.", "用于 `regex`：作为键的分组，写序号或名称；省略时为整个匹配。"],
      "key.xpath": ["The places of an XML file: `/project/artifactId`.", "XML 文件中的位置，如 `/project/artifactId`。"],
      "key.jsonpath": ["The places of a JSON file.", "JSON 文件中的位置。"],
      "key.keyPaths": ["`true` takes the full path of every key of a JSON, YAML or properties file.", "写 `true` 时取 JSON、YAML 或 properties 文件中每个键的完整路径。"],
    },
  },
  stubIndex: {
    does: ["Indexes that the plugin’s code computes for each file, such as the classes it declares.", "由插件代码为每个文件计算的索引，例如文件中声明的类。"],
    sources: [desktop("stub_indexes", "StubIndexPayload")],
    fields: {
      id,
      impl,
      version: ["Raise it when the code finds something else: the indexes are built anew.", "代码的计算结果改变时提高它，索引会重新建立。"],
      files: ["The files it reads: `[\"*.java\"]`.", "读取的文件，如 `[\"*.java\"]`。"],
      indexes: ["The names of the indexes it fills, each with a dot: `[\"java.classes\"]`.", "它建立的索引名称，每个都含有点，如 `[\"java.classes\"]`。"],
    },
    methods: [{ name: "index", given: "{path, text}", answers: "{\"java.classes\": {\"Main\": [13]}}", does: ["The keys of every index with the offsets where they stand.", "各索引的键，以及它们在文件中的偏移量。"] }],
  },
  gotoSymbol: {
    does: ["Lets **Navigate > Class…** and **Navigate > Symbol…** find the names in one of the plugin’s indexes.", "让**导航 > 类…**和**导航 > 符号…**能找到插件某个索引中的名称。"],
    sources: [desktop("symbols", "SourcePayload")],
    fields: {
      index: ["An index of the plugin whose keys are names and whose values are where they are declared.", "本插件的索引，键为名称，值为声明的位置。"],
      kind: ["`class` for both searches, or `symbol` for **Symbol…** only.", "`class` 用于两种查找，`symbol` 只用于**符号…**。"],
    },
  },
  sharedIndex: {
    does: ["Builds the index of a library ahead of time with `devforge-cli index build`, to be shared between computers.", "用 `devforge-cli index build` 预先建立某个库的索引，供多台电脑共用。"],
    sources: [{ file: "crates/app/devforge-cli/src/index.rs", struct: "SharedPayload" }],
    fields: { kind: ["The word given on the command line, such as `jdk`.", "命令行中使用的类型名，如 `jdk`。"], impl },
    methods: [{ name: "buildShared", given: "{kind, input, dir, versions}", answers: "{key, path, files}", does: ["Writes the index of `input` below `dir`.", "把 `input` 的索引写入 `dir`。"] }],
  },
  inspector: {
    does: ["Finds problems without a window, for `devforge-cli inspect` in continuous integration.", "不打开窗口即可检查问题，供持续集成中的 `devforge-cli inspect` 使用。"],
    sources: [{ file: "crates/app/devforge-cli/src/inspect.rs", struct: "InspectorPayload" }],
    more: [{ name: "id", type: ["text", "文本"], required: false }],
    fields: { id, impl },
    methods: [{ name: "inspect", given: "{project, jdk?, classpath, sourceRoots, paths}", answers: "{problems: [{path, start, end, severity, key, params}]}", does: ["The problems of the files at `paths`, or of the whole project; offsets in bytes, `key` a message of the plugin.", "`paths` 中的文件或整个项目的问题；偏移量按字节计算，`key` 为插件的消息。"] }],
  },
};
