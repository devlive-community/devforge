import { fieldTable, fieldsOf, type Field, type Source, type Text } from "./fields";
import type { Locale } from "./site";

const model = (struct: string, under?: string): Source => ({
  file: "crates/plugin-host/devforge-plugin-manifest/src/model.rs",
  struct,
  ...(under ? { under } : {}),
});

interface Table {
  sources: readonly Source[];
  more?: readonly Field[];
  fields: Readonly<Record<string, Text>>;
}

const recorded = {
  en: " Kept for later versions: it has no effect yet.",
  zh: "为后续版本预留，目前不起作用。",
};
const later = (en: string, zh: string): Text => [en + recorded.en, zh + recorded.zh];
const text: Text = ["text", "文本"];
const any: Text = ["any", "任意"];
const flag: Text = ["true / false", "true / false"];

/** The tables of fields that pages of the documentation take in with `<!-- fields:<name> -->`. */
const tables: Readonly<Record<string, Table>> = {
  manifest: {
    sources: [model("Manifest")],
    fields: {
      schema: ["The version of the manifest’s format: `1`.", "清单格式的版本，写 `1`。"],
      plugin: ["What the plugin is: its id, name, version and program.", "插件自身的信息：id、名称、版本和程序。"],
      compatibility: ["Which versions of DevForge and which computers it is for.", "适用的 DevForge 版本和电脑。"],
      dependencies: ["Plugins it cannot work without, each with a version range. They are installed with it.", "必须依赖的插件及版本范围，安装时会一并安装。"],
      "optional-dependencies": ["Plugins it works with when they are there; they load before it.", "存在时会配合使用的插件，它们先于本插件加载。"],
      incompatible: ["Plugins, with the versions, that it cannot be used beside.", "不能同时使用的插件及版本。"],
      permissions: ["What its code may reach. Shown to the user before installing.", "插件代码可以访问什么，安装前会显示给用户。"],
      activation: ["When its code starts by itself.", "插件代码在什么时候自动启动。"],
      extensions: ["What it adds to DevForge, by extension point.", "按扩展点为 DevForge 增加的内容。"],
      actions: ["Menu entries and shortcuts.", "菜单条目和快捷键。"],
      settings: ["The settings users can change.", "用户可以修改的设置。"],
      services: ["Code that other plugins can call.", "供其他插件调用的代码。"],
      "extension-points": ["Points that other plugins can add to.", "供其他插件贡献内容的扩展点。"],
      resources: ["Large files downloaded when they are first needed.", "首次需要时才下载的大文件。"],
      pack: ["The members of a pack; only with `kind = \"pack\"`.", "插件包的成员，仅用于 `kind = \"pack\"`。"],
      "language-pack": ["The translations of a language pack; only with `kind = \"language-pack\"`.", "语言包的翻译，仅用于 `kind = \"language-pack\"`。"],
    },
  },
  plugin: {
    sources: [model("PluginInfo")],
    fields: {
      id: ["The plugin’s name all over the world: a domain of yours backwards and a word, in lower case. It can never change: settings and dependencies go by it.", "插件的全局唯一标识：倒写的域名加名称，全部小写。发布后不能更改，设置和依赖都以它为准。"],
      name: ["What users see: a key of `locales/en.json`, such as `plugin.name`.", "用户看到的名称，写 `locales/en.json` 中的键，如 `plugin.name`。"],
      version: ["Raise it with every publication (`1.2.0`): of two copies the newer one is used.", "版本号，如 `1.2.0`，每次发布都要提高；有两份时使用较新的一份。"],
      kind: ["`plugin` (the default), `pack`, which installs others, or `language-pack`, which holds translations. Packs have no code.", "`plugin`（默认）、`pack`（安装其他插件的插件包）或 `language-pack`（语言包）。后两种不含代码。"],
      vendor: ["Who makes it: `[plugin.vendor]`, below.", "提供者信息，写在 `[plugin.vendor]` 中，见下文。"],
      license: ["The licence as an SPDX expression, such as `Apache-2.0`, or `Commercial`.", "许可证，写 SPDX 表达式，如 `Apache-2.0`，或 `Commercial`。"],
      category: ["The group in the marketplace. `language` also offers it at the first start as a language to work with.", "插件市场中的分类。写 `language` 时，首次启动会把它作为可选语言列出。"],
      edition: ["`community` (the default) or `ultimate`, which needs a licence of that edition.", "`community`（默认）或 `ultimate`，后者需要相应版本的授权。"],
      entitlements: ["Further rights the user’s licence must have.", "用户的授权中还必须包含的权利。"],
      runtime: ["How its code runs: `wasm`, a WebAssembly component in a sandbox, or `process`, a program of its own. Leave it out when there is no code. `native` is for DevForge’s own plugins only.", "代码的运行方式：`wasm` 为沙箱中的 WebAssembly 组件，`process` 为独立程序。没有代码时省略。`native` 仅供 DevForge 自带的插件使用。"],
      entry: ["The component or program inside the package. Needed with `runtime`; `{target}` and `{exe}` stand for the platform and `.exe`.", "包内的组件或程序，写了 `runtime` 就必须填写；`{target}` 和 `{exe}` 代表平台和 `.exe`。"],
      dynamic: ["`false` when every change of the plugin needs a restart; `\"auto\"`, the default, lets DevForge decide.", "写 `false` 表示每次变更都要重启；默认的 `\"auto\"` 由 DevForge 判断。"],
    },
  },
  vendor: {
    sources: [model("Vendor")],
    fields: {
      name: ["Shown in the marketplace.", "显示在插件市场中的名称。"],
      url: later("The vendor’s site.", "提供者的网站。"),
      email: later("Where to write to.", "联系邮箱。"),
    },
  },
  compatibility: {
    sources: [model("Compatibility")],
    fields: {
      platform: ["The versions of DevForge: `>=0.1.0, <1.0.0`. Without it a warning is given.", "适用的 DevForge 版本，如 `>=0.1.0, <1.0.0`。省略时会有警告。"],
      api: ["The versions of the interfaces it calls: `{ \"devforge:platform\" = \"^1.0\" }`.", "所调用接口的版本，如 `{ \"devforge:platform\" = \"^1.0\" }`。"],
      os: ["`macos`, `linux`, `windows`; every system when left out.", "`macos`、`linux`、`windows`，省略时为全部系统。"],
      arch: ["`x86_64`, `aarch64`; every one when left out.", "`x86_64`、`aarch64`，省略时为全部架构。"],
    },
  },
  action: {
    sources: [model("ActionDecl")],
    fields: {
      id: ["Names the action, starting with the plugin’s id. Shortcuts the user set are kept under it.", "动作的标识，以插件 id 开头。用户设置的快捷键按它保存。"],
      command: ["What is run. `<plugin id>.<window>.<name>` opens the plugin’s tool window first; its module takes it with `sdk.onCommand`.", "要执行的命令。`<插件 id>.<窗口>.<名称>` 会先打开插件的工具窗口，由其模块用 `sdk.onCommand` 接收。"],
      text: ["The entry in the menu: a key of the plugin’s messages.", "菜单条目的文字，写插件消息的键。"],
      when: ["When it is offered, as a condition; always when left out. See below.", "什么时候提供，写条件表达式；省略时总是提供，见下文。"],
      groups: ["The menus it is in, such as `Editor.Popup.Vcs`. Without one it is found by its shortcut and by searching for actions only.", "所在的菜单，如 `Editor.Popup.Vcs`。省略时只能通过快捷键和查找操作使用。"],
      keybinding: ["The default shortcut, such as `CmdOrCtrl+Alt+H`; the user may change it.", "默认快捷键，如 `CmdOrCtrl+Alt+H`，用户可以更改。"],
      description: later("A sentence about the action.", "动作的说明。"),
      icon: later("The name of a built-in icon.", "内置图标的名称。"),
    },
  },
  service: {
    sources: [model("ServiceDecl")],
    fields: {
      interface: ["The full name others call it by, version included: `example:hello/greeter@1.0.0`. Compared letter by letter.", "其他插件调用时使用的完整名称，包括版本，如 `example:hello/greeter@1.0.0`，必须完全一致。"],
      impl: ["The name the plugin’s code is called by.", "调用插件代码时使用的实现名称。"],
      level: later("`app` or `project`: whether there is one for all or one for each project.", "`app` 或 `project`：全局一份或每个项目一份。"),
    },
  },
  "extension-point": {
    sources: [model("ExtensionPointDecl")],
    fields: {
      name: ["The point’s name; its full id is the plugin id, a dot and this.", "扩展点名称，完整 id 为插件 id 加点再加该名称。"],
      interface: ["The interface that the code of its entries has, when they have some.", "条目包含代码时，代码实现的接口。"],
      declarative: ["`true` when entries are data and have no code.", "写 `true` 表示条目只是数据，没有代码。"],
      dynamic: ["`true` when entries may come and go while DevForge runs. Without it, plugins adding to the point need a restart.", "写 `true` 表示运行期间可以增减条目。省略时，向它贡献内容的插件需要重启才能生效。"],
      area: later("`app` or `project`.", "`app` 或 `project`。"),
    },
  },
  resource: {
    sources: [model("ResourceDecl")],
    fields: {
      id: ["Names the file for the plugin’s code, which asks for it with `resources/ensure`.", "插件代码用 `resources/ensure` 请求该文件时使用的标识。"],
      version: ["The version, shown before downloading.", "版本，下载前会显示。"],
      kind: ["`archive` is unpacked (`.zip`, `.tar.gz`, `.tgz`); `file` and `jar` are kept as they are.", "`archive` 会解压（`.zip`、`.tar.gz`、`.tgz`）；`file` 和 `jar` 原样保存。"],
      platform: ["`any` (the default), or one such as `linux-x86_64`. Declare the same `id` once for each platform.", "`any`（默认），或 `linux-x86_64` 这样的平台。同一个 `id` 可以为每个平台各写一条。"],
      url: ["Where it is loaded from; `https` only.", "下载地址，只能是 `https`。"],
      mirrors: ["Further addresses, tried in order. `@settings:<key>` takes one from a setting.", "备用地址，依次尝试。`@settings:<键>` 表示从设置中读取。"],
      size: ["Its size in bytes, shown before downloading.", "文件大小（字节），下载前会显示。"],
      license: ["The licence, shown before downloading.", "许可证，下载前会显示。"],
      requires: later("Tools needed to run it, such as `@toolchain:jdk>=21`.", "运行它所需的工具，如 `@toolchain:jdk>=21`。"),
      sha256: ["The SHA-256 of the file in lower-case hex. A file that differs is not used.", "文件的 SHA-256，小写十六进制。不一致的文件不会使用。"],
    },
  },
  member: {
    sources: [model("PackMember")],
    fields: {
      id: ["The plugin to install.", "要安装的插件。"],
      version: ["The versions that fit.", "合适的版本范围。"],
      optional: ["`true` lets the user leave it out when installing the pack.", "写 `true` 时，用户安装插件包时可以不选它。"],
      transitional: later("Marks one that a later version of the pack drops.", "标记之后的版本会移除的成员。"),
    },
  },
  "language-pack": {
    sources: [model("LanguagePackDecl"), model("LanguagePackTarget", "targets[].")],
    fields: {
      locale: ["The language’s tag, such as `fr-FR`.", "语言标签，如 `fr-FR`。"],
      "native-name": ["The language’s name in itself, shown where the language is chosen.", "该语言自己的名称，显示在语言选择中。"],
      targets: ["What it translates; the fields of an entry follow.", "翻译的对象，字段如下。"],
      "targets[].plugin": ["The plugin; `org.devlive.devforge.platform` for DevForge itself.", "被翻译的插件；DevForge 自身为 `org.devlive.devforge.platform`。"],
      "targets[].version": ["The versions the texts fit; they are not used with others.", "翻译适用的版本，其他版本不会使用。"],
      "targets[].file": ["The JSON file in the package, with the keys of the plugin’s `locales/en.json`.", "包内的 JSON 文件，键与该插件的 `locales/en.json` 相同。"],
    },
  },
  settings: {
    sources: [model("SettingsDecl")],
    fields: {
      schema: ["A JSON Schema file of the package with the settings as its `properties`. Give this or `properties`.", "包内的 JSON Schema 文件，设置写在其 `properties` 中。与 `properties` 二选一。"],
      properties: ["The settings themselves, in the order the page shows them.", "直接写出的设置，按页面显示的顺序排列。"],
      version: ["Raise it when stored values need changing; `1` when left out.", "已保存的值需要迁移时提高它，省略时为 `1`。"],
      page: ["Where the settings are shown; the fields are below.", "设置显示在哪里，字段见下文。"],
    },
  },
  "settings-page": {
    sources: [{ file: "crates/app/devforge-desktop/src/plugins.rs", struct: "SettingsPagePayload" }],
    fields: {
      id: ["Names the page; the last part of the plugin’s id when left out.", "页面的标识，省略时为插件 id 的最后一段。"],
      title: ["What the page is called: a key of the plugin’s messages; the plugin’s name when left out.", "页面名称，写插件消息的键；省略时为插件名称。"],
      parent: ["The page it is listed below, such as `languages`.", "所属的上级页面，如 `languages`。"],
      group: ["Shows the settings in this part of the `parent` instead of on a page of their own.", "把设置显示在 `parent` 的这个分组中，不再单独占一页。"],
      section: ["What stands before the dot in the settings’ full keys: `hello` for `hello.greeting`. The last part of the plugin’s id when left out.", "设置完整键中点之前的部分，如 `hello.greeting` 中的 `hello`。省略时为插件 id 的最后一段。"],
    },
  },
  setting: {
    sources: [],
    more: [
      { name: "key", type: text, required: true },
      { name: "type", type: text, required: true },
      { name: "default", type: any, required: false },
      { name: "title", type: text, required: false },
      { name: "description", type: text, required: false },
      { name: "enum", type: ["list of texts", "文本列表"], required: false },
      { name: "x-enumTitles", type: ["list of texts", "文本列表"], required: false },
      { name: "minimum", type: ["number", "数字"], required: false },
      { name: "maximum", type: ["number", "数字"], required: false },
      { name: "items", type: ["table", "表"], required: false },
      { name: "x-choices", type: text, required: false },
      { name: "x-detect", type: text, required: false },
      { name: "x-group", type: text, required: false },
      { name: "x-order", type: ["whole number", "整数"], required: false },
      { name: "x-sync", type: flag, required: false },
    ],
    fields: {
      key: ["The setting’s name: letters, digits, `_` and `-`. Its full key has the page’s `section` before it.", "设置的名称，可用字母、数字、`_` 和 `-`。完整的键前面会加上页面的 `section`。"],
      type: ["Chooses the control: `boolean` a switch, `string` a text field, `integer` and `number` a number, `array` with `items = { type = \"string\" }` one value on each line; anything else is edited as JSON.", "决定使用的控件：`boolean` 为开关，`string` 为文本框，`integer` 和 `number` 为数字，`array` 配合 `items = { type = \"string\" }` 为每行一个值；其他类型以 JSON 编辑。"],
      default: ["The value until the user sets one. Always give one.", "用户设置之前的值，建议都写上。"],
      title: ["The setting’s name on the page: a key of the plugin’s messages.", "页面上显示的名称，写插件消息的键。"],
      description: ["A sentence below it: a key of the plugin’s messages.", "下方的说明，写插件消息的键。"],
      enum: ["The values to choose from: the control is then a list to select in.", "可选的值，此时控件为下拉选择。"],
      "x-enumTitles": ["What the values are called, in the order of `enum`: keys of the plugin’s messages.", "各值显示的名称，顺序与 `enum` 相同，写插件消息的键。"],
      minimum: ["The smallest number allowed.", "允许的最小值。"],
      maximum: ["The largest number allowed.", "允许的最大值。"],
      items: ["What an `array` holds, such as `{ type = \"string\" }`.", "`array` 中各项的类型，如 `{ type = \"string\" }`。"],
      "x-choices": ["`file` for a program, `directory` for a folder: the page then has a button to browse.", "`file` 表示程序，`directory` 表示文件夹，页面会显示浏览按钮。"],
      "x-detect": ["The implementation in the plugin’s code that finds such programs by itself (`detect`).", "插件代码中用来自动查找的实现（`detect`）。"],
      "x-group": ["The part of the page it is in, on pages with parts.", "页面有分组时，该设置所在的分组。"],
      "x-order": ["Its place on the page; the order in the manifest when left out.", "在页面中的位置，省略时按清单中的顺序。"],
      "x-sync": ["Whether settings sync takes it along. Switches, numbers and choices go when left out; texts and lists do not.", "设置同步时是否包含。省略时，开关、数字和选项会同步，文本和列表不会。"],
    },
  },
};

/** `markdown` with each `<!-- fields:<name> -->` replaced by that table. */
export async function withTables(markdown: string, locale: Locale): Promise<string> {
  const parts = markdown.split(/<!-- fields:([\w-]+) -->/);
  const out = await Promise.all(
    parts.map(async (part, index) => {
      if (index % 2 === 0) return part;
      const table = tables[part];
      if (!table) throw new Error(`no table of fields ${part}`);
      const read = (await Promise.all(table.sources.map(fieldsOf))).flat();
      return fieldTable(part, [...read, ...(table.more ?? [])], table.fields, locale);
    }),
  );
  return out.join("");
}
