import assert from "node:assert/strict";
import { test } from "node:test";

import { ChangeSet, Text } from "@codemirror/state";

import {
  DocumentSync,
  fromChanges,
  toChanges,
  type Change,
  type ChangedParams,
  type DocumentInfo,
} from "./sync.ts";

/** The core: authoritative text and version; pushes every change to every window. */
class FakeCore {
  text: Text;
  version = 0;
  windows: { me: string; sync: DocumentSync }[] = [];
  /** Notifications on their way, delivered by `deliver`. */
  queue: ChangedParams[] = [];

  /** Whether requests take a round trip before the core looks at them. */
  slow = false;

  constructor(text: string) {
    this.text = Text.of(text.split("\n"));
  }

  apply(changes: Change[], source: string | null): number {
    const set = fromChanges(changes, this.text.length);
    this.text = set.apply(this.text);
    this.version += 1;
    this.queue.push({
      id: 1,
      version: this.version,
      changes,
      origin: source ? "user" : "undo",
      source,
      dirty: true,
    });
    return this.version;
  }

  channel(me: string) {
    return {
      edit: async (version: number, changes: Change[]) => {
        if (this.slow) await tick();
        if (version !== this.version) {
          throw { error: { code: "document.version-conflict" } };
        }
        return { version: this.apply(changes, me) };
      },
      get: async (): Promise<DocumentInfo> => ({
        id: 1,
        path: "/w/a.txt",
        name: "a.txt",
        version: this.version,
        text: this.text.toString(),
        dirty: false,
        lossy: false,
        readonly: false,
        views: [],
      }),
    };
  }

  deliver(): void {
    const queue = this.queue;
    this.queue = [];
    for (const params of queue)
      for (const window of this.windows) window.sync.remote(params);
  }
}

/** An editor's text, changed by typing or by the sync. */
class FakeEditor {
  text: Text;
  sync: DocumentSync;

  constructor(core: FakeCore, me: string) {
    this.text = core.text;
    this.sync = new DocumentSync({
      me,
      version: core.version,
      channel: core.channel(me),
      view: {
        apply: (changes) => {
          this.text = changes.apply(this.text);
        },
        reset: (text) => {
          this.text = Text.of(text.split("\n"));
        },
        length: () => this.text.length,
      },
    });
    core.windows.push({ me, sync: this.sync });
  }

  type(from: number, to: number, insert: string): void {
    const changes = ChangeSet.of({ from, to, insert }, this.text.length);
    this.text = changes.apply(this.text);
    this.sync.local(changes, "input");
  }
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

async function settle(core: FakeCore): Promise<void> {
  for (let round = 0; round < 20; round += 1) {
    await tick();
    core.deliver();
  }
}

test("serializes change sets for the protocol", () => {
  const set = ChangeSet.of(
    [
      { from: 1, to: 2, insert: "X" },
      { from: 4, insert: "Y" },
    ],
    5,
  );
  assert.deepEqual(toChanges(set), [
    { from: 1, to: 2, insert: "X" },
    { from: 4, to: 4, insert: "Y" },
  ]);
  assert.equal(
    fromChanges(toChanges(set), 5)
      .apply(Text.of(["hello"]))
      .toString(),
    "hXllYo",
  );
});

test("typing reaches the core and is confirmed by its echo", async () => {
  const core = new FakeCore("hello");
  const editor = new FakeEditor(core, "w1");
  editor.type(5, 5, " world");
  editor.type(11, 11, "!");
  await settle(core);
  assert.equal(core.text.toString(), "hello world!");
  assert.equal(editor.text.toString(), "hello world!");
  assert.equal(editor.sync.version, core.version);
  assert.ok(editor.sync.settled);
});

test("changes from elsewhere are rebased over unsent typing", async () => {
  const core = new FakeCore("abc");
  const left = new FakeEditor(core, "w1");
  const right = new FakeEditor(core, "w2");
  // Both type at once; the core takes the left window's change first.
  left.type(0, 0, "L");
  right.type(3, 3, "R");
  await settle(core);
  assert.equal(core.text.toString(), "LabcR");
  assert.equal(left.text.toString(), "LabcR");
  assert.equal(right.text.toString(), "LabcR");
  assert.ok(left.sync.settled && right.sync.settled);

  // The core changes the text itself (undo, a plugin) while a window types.
  right.type(5, 5, "!");
  core.apply([{ from: 0, to: 1, insert: "" }], null);
  await settle(core);
  assert.equal(core.text.toString(), "abcR!");
  assert.equal(left.text.toString(), "abcR!");
  assert.equal(right.text.toString(), "abcR!");
});

test("a missed version ends in a resync", async () => {
  const core = new FakeCore("one");
  const editor = new FakeEditor(core, "w1");
  core.apply([{ from: 3, to: 3, insert: " two" }], null);
  core.queue = []; // lost
  core.apply([{ from: 7, to: 7, insert: " three" }], null);
  await settle(core);
  assert.equal(editor.text.toString(), "one two three");
  assert.equal(editor.sync.version, 2);
});

test("slow requests and fast notifications end in the same text", async () => {
  const core = new FakeCore("0123456789");
  core.slow = true;
  const left = new FakeEditor(core, "w1");
  const right = new FakeEditor(core, "w2");
  for (let i = 0; i < 5; i += 1) {
    left.type(0, 0, "L");
    right.type(right.text.length, right.text.length, "R");
    core.apply([{ from: 5, to: 6, insert: "" }], null);
    core.deliver();
    await tick();
  }
  await settle(core);
  assert.equal(left.text.toString(), core.text.toString());
  assert.equal(right.text.toString(), core.text.toString());
  assert.equal(core.text.toString().replace(/[0-9]/g, ""), "LLLLLRRRRR");
  assert.ok(left.sync.settled && right.sync.settled);
});

test("what is typed at a place goes before what comes there from elsewhere", async () => {
  const core = new FakeCore("");
  const editor = new FakeEditor(core, "w1");
  editor.type(0, 0, "1");
  await tick();
  core.deliver();
  // The text is saved before the rest is here, and its style puts a line end after it.
  core.slow = true;
  editor.type(1, 1, "\n");
  editor.type(2, 2, "  2");
  core.apply([{ from: 1, to: 1, insert: "\n" }], null);
  await settle(core);
  assert.equal(core.text.toString(), "1\n  2\n");
  assert.equal(editor.text.toString(), core.text.toString());
});
