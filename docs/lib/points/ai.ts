import { desktop, id, impl, title, type Points } from "./types";

/** What plugins bring to AI and the Agent. */
export const ai: Points = {
  aiProvider: {
    does: ["Offers AI models. Users choose one for each task in the AI settings; every request passes the IDE’s policy and log.", "提供 AI 模型。用户在 AI 设置中为各项任务选择模型；每次请求都经过 IDE 的策略和日志。"],
    sources: [desktop("ai_providers", "Payload"), { file: "crates/ai/devforge-ai/src/provider.rs", struct: "ModelInfo", under: "models[]." }],
    fields: {
      id: ["Names the provider. The code gets it with every call as `provider`.", "提供者的标识。每次调用都会以 `provider` 传给插件代码。"],
      title,
      impl,
      models: ["The models it always has; their fields follow.", "固定提供的模型，字段如下。"],
      dynamicModels: ["`true` when the code lists more of them (`models`), such as those the user entered.", "写 `true` 表示代码还会列出其他模型（`models`），例如用户填写的模型。"],
      hosts: ["Where requests go, shown to the user: `[\"api.example.com\"]`.", "请求发往的地址，会显示给用户，如 `[\"api.example.com\"]`。"],
      "models[].id": ["The model’s name in requests.", "请求中使用的模型名。"],
      "models[].title": ["What it is called: a key of the plugin’s messages. The id is shown when left out.", "显示的名称，写插件消息的键。省略时显示 id。"],
      "models[].context": ["How many tokens it can read at once. The Agent shortens conversations by it.", "一次能读取的 token 数，Agent 据此压缩对话。"],
      "models[].maxOutput": ["How many tokens an answer may have.", "一次回答最多的 token 数。"],
      "models[].capabilities": ["`tools` (needed for the Agent), `images`, `thinking`, `fim` (completion in the editor), `embedding` (search by meaning).", "`tools`（Agent 需要）、`images`、`thinking`、`fim`（编辑器内补全）、`embedding`（按含义搜索）。"],
      "models[].efforts": ["The levels of thinking to choose from, such as `[\"low\", \"high\"]`; none when left out.", "可选的思考强度，如 `[\"low\", \"high\"]`；省略时不提供选择。"],
    },
    methods: [
      { name: "stream", given: "{provider, stream, model, request}", does: ["Answers a request. Each piece goes out as the notification `ai/delta` (`{stream, delta}`); the call ends with the answer.", "回答一次请求。每段内容以通知 `ai/delta`（`{stream, delta}`）发出，回答完毕后调用结束。"] },
      { name: "models", given: "{provider}", answers: "[{id, context, maxOutput, …}]", does: ["The further models, with `dynamicModels`.", "使用 `dynamicModels` 时，返回其他模型。"] },
      { name: "fim", given: "{provider, model, request: {prefix, suffix, maxTokens, stop}}", answers: "{text}", does: ["Fills in between two texts, for models with `fim`.", "补全两段文本之间的内容，用于具备 `fim` 的模型。"] },
      { name: "embed", given: "{provider, model, texts}", answers: "{vectors, tokens?}", does: ["A vector for each text, in their order, for models with `embedding`. `tokens` are those read, for the request log.", "按顺序为每段文本返回一个向量，用于具备 `embedding` 的模型。`tokens` 为读取的 token 数，记入请求日志。"] },
    ],
  },
  aiTool: {
    does: ["A tool the Agent can call, such as one that reads the state of a repository.", "Agent 可以调用的工具，例如读取仓库状态。"],
    sources: [desktop("ai_plugin_tools", "Payload")],
    fields: {
      id,
      tool: ["The name the model calls it by: `git_status`.", "模型调用时使用的名称，如 `git_status`。"],
      instructions: ["What it does and when to use it, in plain English for the model. Users never see it, so it is no message key.", "用英文向模型说明它的作用和使用时机。用户看不到，因此不是消息的键。"],
      risk: ["What it may do, which decides whether the user is asked: `read` changes nothing, `edit` changes files, `execute` runs something, `network` reaches the network.", "它可能执行的操作，决定是否询问用户：`read` 不修改内容，`edit` 修改文件，`execute` 运行程序，`network` 访问网络。"],
      impl,
      schema: ["The JSON Schema of what the model gives it; nothing when left out.", "模型需要给出的参数，写 JSON Schema；省略时没有参数。"],
    },
    methods: [
      { name: "run", given: "{tool, input, workspace}", answers: "{text, files?, changes?}", does: ["`text` for the model, the `files` whose content is in it, and for `edit` the `changes` (`[{path, before, after}]`) for the IDE to write. One that takes long answers `{pending, progress?}` at once.", "`text` 返回给模型，`files` 为内容涉及的文件；`edit` 类工具用 `changes`（`[{path, before, after}]`）交给 IDE 写入。耗时较长时先返回 `{pending, progress?}`。"] },
      { name: "poll", given: "{tool, pending, workspace}", answers: "{text}", does: ["Asked again and again after `pending`, until the answer is there.", "返回 `pending` 之后会反复调用，直到得到结果。"] },
      { name: "cancel", given: "{tool, pending}", does: ["The user stopped it.", "用户已停止。"] },
      { name: "applied", given: "{tool, keep, refused}", does: ["The `changes` were written; `refused` are files that were in the way.", "`changes` 已写入；`refused` 为未能写入的文件。"] },
    ],
  },
  aiContextProvider: {
    does: ["Another `@` mention that adds something to a request, such as an issue or a page.", "新的 `@` 提及，用来把内容加入请求，例如工单或网页。"],
    sources: [desktop("ai_context", "Payload")],
    fields: {
      id,
      mention: ["The word after `@`, such as `issue`.", "`@` 后面的名称，如 `issue`。"],
      title,
      impl,
      argument: ["What stands after the mention, shown as a hint: a key of the plugin’s messages. Without it the mention takes nothing.", "提及后面要填写的内容，作为提示显示，写插件消息的键。省略时不需要填写。"],
      network: ["`true` when it reaches the network: it then works only where the user lets AI open web pages.", "写 `true` 表示会访问网络，只有用户允许 AI 打开网页时才可用。"],
    },
    methods: [{ name: "provide", given: "{mention, argument, workspace}", does: ["The pieces of context to add.", "返回要加入的内容。"] }],
    example: `[[extensions."org.devlive.devforge.platform.aiContextProvider"]]
id = "issue"
mention = "issue"
title = "mention.issue"
argument = "mention.issue.number"
impl = "context"
network = true`,
  },
  aiApprovalPolicy: {
    does: ["Decides which calls of the Agent need the user’s yes, in a mode the platform does not decide itself.", "在平台自身不作决定的模式下，判断 Agent 的哪些调用需要用户同意。"],
    sources: [desktop("ai_agent", "PolicyPayload")],
    fields: { id, mode: ["The mode it decides. Only `auto` is open to plugins: the platform decides the others itself.", "由它决定的模式。插件只能决定 `auto`，其他模式由平台自己决定。"], title, impl },
    methods: [{ name: "decide", given: "{mode, workspace, call: {name, risk, input}, terminal}", answers: "{decision}", does: ["`allow` runs the call, `deny` refuses it, `ask` asks the user, as does a failure.", "`allow` 执行该调用，`deny` 拒绝，`ask` 询问用户；出错时也询问用户。"] }],
    example: `[[extensions."org.devlive.devforge.platform.aiApprovalPolicy"]]
id = "auto"
mode = "auto"
title = "policy.auto"
impl = "policy"`,
  },
  aiBackground: {
    does: ["Carries out the Agent’s tasks in the background, such as in a copy of the project.", "在后台执行 Agent 的任务，例如在项目的副本中。"],
    sources: [desktop("ai_background", "Payload")],
    fields: { id, impl },
    methods: [
      { name: "tasks", given: "{workspace}", answers: "{available, tasks: [{id, text, state, session?, finish?, error?, branch?}]}", does: ["The tasks, newest first. `state` is `preparing`, `running`, `finished`, `applied` or `committed`.", "所有任务，新的在前。`state` 为 `preparing`、`running`、`finished`、`applied` 或 `committed`。"] },
      { name: "start", given: "{workspace, text, options}", answers: "{task}", does: ["Begins one.", "开始一个任务。"] },
      { name: "changes, file", given: "{workspace, id}", answers: "{changes: [{path, status}]}", does: ["What a task changed; `file`, with `path`, answers `{left, right}`.", "任务修改了什么；`file` 带上 `path`，返回 `{left, right}`。"] },
      { name: "stop, apply, commit, discard", given: "{workspace, id}", does: ["Ends it, brings its changes into the project, commits them, or drops them.", "停止任务、把修改带回项目、提交或丢弃。"] },
    ],
  },
};
