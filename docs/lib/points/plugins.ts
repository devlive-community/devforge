import { id, impl, type PointText } from "./types";

type Entry = Omit<PointText, "sources" | "more"> & { more: NonNullable<PointText["more"]> };
const text = ["text", "文本"] as const;
const texts = ["list of texts", "文本列表"] as const;
const flag = ["true / false", "true / false"] as const;

/** Points that bundled plugins offer, by their full id. Their fields are kept by hand. */
export const pluginPoints: Readonly<Record<string, Entry>> = {
  "org.devlive.devforge.toolchains.provider": {
    does: ["Makes the SDK of a language known: it is found on this machine, can be chosen for each project, and is shown in the status bar.", "让 DevForge 认识某种语言的 SDK：在本机查找、按项目选择，并显示在状态栏中。"],
    more: [
      { name: "id", type: text, required: true },
      { name: "impl", type: text, required: true },
      { name: "kind", type: text, required: true },
      { name: "product", type: text, required: false },
      { name: "files", type: texts, required: false },
      { name: "downloads", type: flag, required: false },
    ],
    fields: {
      id,
      impl,
      kind: ["The kind of SDK, such as `python`: the heading in `.devforge/toolchains.toml`, and what `sdk` of a run configuration type names.", "SDK 的类型，如 `python`。它是 `.devforge/toolchains.toml` 中的表名，也是运行配置类型中 `sdk` 填写的值。"],
      product: ["The name shown to users, such as `Python`; not translated.", "显示给用户的名称，如 `Python`，不翻译。"],
      files: ["Files of a project that has to do with it: whole names, or a star and an ending. Other projects are never asked about it, and the status bar goes by it for the open file. Without it every project is.", "说明哪些项目与它有关：完整文件名，或星号加后缀。其他项目不会涉及它，状态栏也据此判断当前文件所用的 SDK。省略时适用于所有项目。"],
      downloads: ["`false` when it cannot download SDKs; the page then offers no download. `true` when left out.", "写 `false` 表示不能下载 SDK，页面不会提供下载。省略时为 `true`。"],
    },
    methods: [
      { name: "detect", answers: "{toolchains: [Toolchain]}", does: ["What is on this machine.", "本机已有的 SDK。"] },
      { name: "requirements", given: "{project}", answers: "{requirements: [{kind, version, recommended?, source: {file, detail}}], own?}", does: ["What the project’s version files ask for. `own` is the version the plugin would use without a choice, shown in the status bar.", "项目的版本文件要求什么。`own` 是没有选择时插件会使用的版本，显示在状态栏中。"] },
      { name: "verify", given: "{dir}", answers: "{toolchain}", does: ["Recognizes the SDK in a folder that the user added or that was unpacked.", "识别用户添加的或解压后的文件夹中的 SDK。"] },
      { name: "remoteOptions", answers: "{vendors: [{id, name}], versions: [{major, support?, earlyAccess?}]}", does: ["What the download dialog lets the user choose. `major` is a number, or a text such as `1.24`.", "下载窗口中的可选项。`major` 是数字，或 `1.24` 这样的文本。"] },
      { name: "listRemote", given: "{vendors?, version?}", answers: "{packages: [{id, vendor, vendorName?, version, arch, size?, support?, earlyAccess?, system?}]}", does: ["The packages for that choice. `system` names the package manager when it installs the package; the dialog then says so.", "符合选择的安装包。由包管理器安装时，`system` 填写包管理器的名称，窗口会据此说明。"] },
      { name: "resolve", given: "{id}", answers: "{url, filename, size?, checksumType?, checksum?, checksumUrl?} | {run: {program, args?, env?}}", does: ["Where the package is downloaded from, with a SHA-256 or SHA-512 checksum; it is unpacked and given to `verify`. Or the program that installs it: it runs as a task with its output, and `detect` has to find the SDK afterwards.", "安装包的下载地址，需要 SHA-256 或 SHA-512 校验和；解压后交给 `verify` 识别。也可以返回负责安装的程序：它作为任务运行并显示输出，结束后由 `detect` 找到 SDK。"] },
    ],
    example: `[[extensions."org.devlive.devforge.toolchains.provider"]]
id = "toy"
impl = "sdk"
kind = "toy"
product = "Toy"
files = ["*.toy", "toy.toml"]`,
  },
  "org.devlive.devforge.java.augmentProvider": {
    does: ["Tells the Java support of code that annotations generate, as Lombok’s do.", "告诉 Java 支持由注解生成的代码，例如 Lombok。"],
    more: [
      { name: "id", type: text, required: true },
      { name: "impl", type: text, required: true },
      { name: "annotations", type: texts, required: true },
    ],
    fields: { id, impl, annotations: ["The simple names of the annotations it reads; it is asked only about classes that have one.", "它处理的注解的简单名称，只有带有这些注解的类才会询问它。"] },
    example: `[[extensions."org.devlive.devforge.java.augmentProvider"]]
id = "sample"
impl = "augment"
annotations = ["Getter", "Setter"]`,
  },
  "org.devlive.devforge.java-jdt.bundles": {
    does: ["Adds a bundle to the Java language server, such as its debugger. No code is needed.", "为 Java 语言服务器添加扩展包，例如它的调试器。不需要代码。"],
    more: [
      { name: "id", type: text, required: true },
      { name: "resource", type: text, required: true },
    ],
    fields: { id, resource: ["The `id` of a `[[resources]]` entry of the plugin that holds the bundle.", "本插件 `[[resources]]` 中包含该扩展包的条目的 `id`。"] },
    example: `[[extensions."org.devlive.devforge.java-jdt.bundles"]]
id = "sample"
resource = "sample-bundle"`,
  },
};
