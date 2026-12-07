import assert from "node:assert/strict";
import { test } from "node:test";

import { ModuleError, loadModule, type PluginUiSdk } from "./module.ts";

const sdk = { apiVersion: 1, plugin: "p", React: {}, ui: {}, t: (k: string) => k, run: async () => null } as unknown as PluginUiSdk;
const url = (code: string) => `data:text/javascript,${encodeURIComponent(code)}`;

test("loads a module and asks it for its component", async () => {
  const component = await loadModule(
    url("export default (sdk) => function Panel() { return sdk.plugin; };"),
    sdk,
  );
  assert.equal((component as () => string)(), "p");
});

test("says why a module cannot be used", async () => {
  const code = async (source: string) => {
    try {
      await loadModule(url(source), sdk);
      return "loaded";
    } catch (error) {
      assert.ok(error instanceof ModuleError);
      return error.code;
    }
  };
  assert.equal(await code("export const x = 1;"), "plugin.ui-module.no-default-export");
  assert.equal(await code("export default () => { throw new Error('boom'); };"), "plugin.ui-module.define-failed");
  assert.equal(await code("export default () => 42;"), "plugin.ui-module.no-component");
  assert.equal(await code("this is not javascript"), "plugin.ui-module.load-failed");
});
