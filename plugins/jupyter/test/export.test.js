import assert from "node:assert/strict";
import { test } from "node:test";

import { parse } from "../ui/notebook/document.js";
import { markdown, named, script } from "../ui/notebook/export.js";

const code = (source, outputs = []) => ({ cell_type: "code", source, outputs, execution_count: 1, metadata: {} });
const notebook = (cells, metadata = {}) => parse(JSON.stringify({ cells, metadata, nbformat: 4, nbformat_minor: 4 }));

test("a script keeps the cells apart, and comments what is no Python", () => {
  const book = notebook([{ cell_type: "markdown", source: "# Title\n\ntext", metadata: {} }, code("%matplotlib inline\nx = 1\nif x:\n    !ls\n"), code("%%bash\nls"), code("")]);
  assert.deepEqual(script(book), {
    end: ".py",
    text: "# %% [markdown]\n# # Title\n#\n# text\n\n# %%\n# %matplotlib inline\nx = 1\nif x:\n    # !ls\n\n# %%\n# %%bash\n# ls\n",
  });
  const other = script(notebook([{ cell_type: "markdown", source: "a", metadata: {} }, code("let x = 1")], { kernelspec: { name: "deno", language: "typescript" } }));
  assert.deepEqual(other, { end: ".ts", text: "// %% [markdown]\n// a\n\n// %%\nlet x = 1\n" });
});

test("Markdown holds the code, what it printed and its pictures", () => {
  const book = notebook([
    { cell_type: "markdown", source: "# Title\n", metadata: {} },
    code("print('```')", [
      { output_type: "stream", name: "stdout", text: ["\x1b[31m```\x1b[0m\n"] },
      { output_type: "display_data", data: { "image/png": "AAAA\n" } },
      { output_type: "execute_result", data: { "text/html": "<table>\n\n<tr></tr></table><style>x</style>", "text/plain": "t" } },
      { output_type: "error", ename: "E", evalue: "bad", traceback: [] },
    ]),
  ]);
  assert.equal(
    markdown(book, "Picture").text,
    "# Title\n\n````python\nprint('```')\n````\n\n````text\n```\n````\n\n![Picture](data:image/png;base64,AAAA)\n\n<table>\n<tr></tr></table>\n\n```text\nE: bad\n```\n",
  );
});

test("the file is named after the notebook", () => {
  assert.equal(named("/a/b.c.ipynb", ".py"), "b.c.py");
  assert.equal(named("C:\\a\\b.ipynb", ".md"), "b.md");
});
