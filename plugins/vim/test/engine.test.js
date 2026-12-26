// Vim's keys, pressed in a text of the test's own.
import assert from "node:assert/strict";
import { test } from "node:test";

import { createVim, newShared } from "../ui/vim/engine.js";
import { nameOf } from "../ui/vim/index.js";

/** An editor holding `text`, the cursor at `|`. */
function open(text, shared = newShared()) {
  const start = Math.max(0, text.indexOf("|"));
  const state = { text: text.replace("|", ""), anchor: start, head: start, ran: [], clip: "", shown: null, groups: 0 };
  const editor = {
    text: () => state.text,
    selection: () => ({ anchor: state.anchor, head: state.head }),
    select: (anchor, head) => Object.assign(state, { anchor, head }),
    change(edits, head) {
      for (const { from, to, insert } of [...edits].sort((a, b) => b.from - a.from)) {
        assert.ok(from <= to && to <= state.text.length, `an edit of ${from} to ${to}`);
        state.text = state.text.slice(0, from) + insert + state.text.slice(to);
      }
      state.anchor = state.head = head;
    },
    group: (on) => (state.groups = on ? 1 : 0),
    undo: (n) => state.ran.push(`undo ${n}`),
    redo: (n) => state.ran.push(`redo ${n}`),
    run: (command) => state.ran.push(command),
    save: () => state.ran.push("save"),
    close: () => state.ran.push("close"),
    scroll: (where) => state.ran.push(where),
    page: () => ({ first: 0, last: 4 }),
    indent: () => "  ",
    copy: (clip) => (state.clip = clip),
    paste: async () => state.clip,
    show: (shown) => (state.shown = shown),
  };
  const vim = createVim(editor, shared);
  const press = (keys) => {
    for (const key of keys.match(/<[\w-]+>|[^]/gu) ?? []) {
      const name = { "<Esc>": "Escape", "<CR>": "Enter", "<BS>": "Backspace", "<lt>": "<" }[key] ?? (/^<.+>$/.test(key) ? key.slice(1, -1) : key);
      if (vim.key(name) || vim.typing() === false) continue;
      state.text = state.text.slice(0, state.head) + (name === "Enter" ? "\n" : name) + state.text.slice(state.head);
      state.anchor = state.head += 1;
    }
  };
  return { state, vim, press, shared };
}

/** The text after `keys`, with the cursor. */
function after(text, keys, shared) {
  const { state, press } = open(text, shared);
  press(keys);
  return `${state.text.slice(0, state.head)}|${state.text.slice(state.head)}`;
}

function all(cases) {
  for (const [text, keys, expected] of cases) assert.equal(after(text, keys), expected, `${JSON.stringify(text)} ${keys}`);
}

test("the cursor moves by characters, words and lines", () => {
  all([
    ["|one two.three", "w", "one |two.three"],
    ["|one two.three", "ww", "one two|.three"],
    ["|one two.three four", "2W", "one two.three |four"],
    ["|one two", "e", "on|e two"],
    ["one tw|o", "b", "one |two"],
    ["one t|wo", "ge", "on|e two"],
    ["|one\ntwo", "5l", "on|e\ntwo"],
    ["one\n|two", "h", "one\n|two"],
    ["on|e\n\nthree", "jj", "one\n\nth|ree"],
    ["|one\nthree", "$j", "one\nthre|e"],
    ["  o|ne", "0", "|  one"],
    ["  on|e", "^", "  |one"],
    ["|a\nb\n  c", "G", "a\nb\n  |c"],
    ["a\nb\n|c", "2G", "a\n|b\nc"],
    ["a\nb\n|c", "gg", "|a\nb\nc"],
    ["|a(b, c)d", "f)", "a(b, c|)d"],
    ["|a.b.c", "t.;", "a.|b.c"],
    ["|a.b.c", "2f.", "a.b|.c"],
    ["|if (a(b))", "%", "if (a(b)|)"],
    ["a\n|b\n\nc", "}", "a\nb\n|\nc"],
    ["a\n\nb|c", "{", "a\n|\nbc"],
    ["|one\n\ntwo", "w", "one\n|\ntwo"],
    ["|😀b", "l", "😀|b"],
  ]);
});

test("operators take motions, lines and text objects", () => {
  all([
    ["|one two", "dw", "|two"],
    ["one |two\nthree", "dw", "one| \nthree"],
    ["|one two three", "d2w", "|three"],
    ["|one two", "de", "| two"],
    ["one |two", "D", "one| "],
    ["one t|wo x", "db", "one |wo x"],
    ["a\n|b\nc", "dd", "a\n|c"],
    ["a\n|b", "dd", "|a"],
    ["|a\nb\nc", "2dd", "|c"],
    ["|a\nb\nc", "dj", "|c"],
    ["|a", "dj", "|a"],
    ["one t|wo three", "diw", "one | three"],
    ["one t|wo three", "daw", "one |three"],
    ['a("b|c")', 'di"', 'a("|")'],
    ["f(a, |b)", "di(", "f(|)"],
    ["f(a, |b)x", "da)", "f|x"],
    ["{\n  a|\n  b\n}", "di{", "{\n|}"],
    ["<a><b>x|y</b></a>", "dit", "<a><b>|</b></a>"],
    ["a\nb|\n\nc", "dip", "|\nc"],
    ["|one two", "ye$p", "one twoon|e"],
    ["|ab cd", "gUw", "|AB cd"],
    ["|aB", "~~", "A|b"],
    ["|a\n\nb", ">G", "  |a\n\n  b"],
    ["    |a", "<<", "  |a"],
    ["|a,b", "dt,", "|,b"],
    ["|one x two", "d/two<CR>", "|two"],
  ]);
});

test("text is inserted, more than once, and again", () => {
  all([
    ["|ab", "ix<Esc>", "|xab"],
    ["|ab", "ax<Esc>", "a|xb"],
    ["  |ab", "Ax<Esc>Iy<Esc>", "  |yabx"],
    ["  |a", "ob<Esc>", "  a\n  |b"],
    ["  |a", "Ob<Esc>", "  |b\n  a"],
    ["|", "3ix<Esc>", "xx|x"],
    ["|one two", "cwx<Esc>w.", "x |x"],
    ["|a b", "cwx<Esc>", "|x b"],
    ["  |one\nb", "ccx<Esc>", "  |x\nb"],
    ["|one\ntwo", "xj.", "ne\n|wo"],
    ["|a\nb\nc\nd", "ddj.", "b\n|d"],
    ["|abc", "rx", "|xbc"],
    ["|abc", "2sx<Esc>", "|xc"],
    ["|a\n  b\nc", "J", "a| b\nc"],
    ["|a\nb\nc", "3J", "a b| c"],
    ["a |9 b", "<C-a>", "a 1|0 b"],
    ["|a -1", "3<C-x>", "a -|4"],
  ]);
});

test("registers keep what was taken", async () => {
  all([
    ["|a\nb", "yyjp", "a\nb\n|a"],
    ["a\n|b", "yyP", "a\n|b\nb"],
    ["|ab", "xp", "b|a"],
    ["|a b", 'yw"_dwP', "a| b"],
    ["|a\nb\nc", '"xyyj"Xyy"xp', "a\nb\n|a\nb\nc"],
    ["|one\ntwo", 'yyjdd"0p', "one\n|one"],
  ]);
  const { state, press } = open("|one two");
  press('"+yw');
  assert.equal(state.clip, "one ");
  state.clip = "x";
  press('"+P');
  await Promise.resolve();
  assert.equal(state.text, "xone two");
});

test("what is selected includes the character under the cursor", () => {
  const { state, press } = open("one |two three");
  press("ve");
  assert.deepEqual([state.anchor, state.head, state.shown.mode], [4, 7, "visual"]);
  press("<Esc>");
  assert.deepEqual([state.anchor, state.head, state.shown.mode], [6, 6, "normal"]);
  all([
    ["one |two three", "vey$p", "one two threetw|o"],
    ["|a\nb\nc", "Vjd", "|c"],
    ["|abcd", "vld.", "|"],
    ["a|bc", "vhd", "|c"],
    ["|a\nb", "Vj>", "  |a\n  b"],
    ["f(a|b)", "vi(d", "f(|)"],
    ["|ab ab", "ywwviwp", "ab ab| "],
    ["|ab", "vlU", "|AB"],
    ["|ab\nc", "vjrx", "|xx\nx"],
    ["|a\nb", "VjJ", "a| b"],
  ]);
});

test("a selection of the mouse is one of Vim's", () => {
  const { state, vim, press } = open("|one two");
  state.anchor = 0;
  state.head = 3;
  vim.moved();
  assert.equal(state.shown.mode, "visual");
  press("d");
  assert.equal(state.text, " two");
  state.anchor = state.head = 2;
  vim.moved();
  assert.equal(state.shown.block, 2);
});

test("text is searched, replaced, and lines are named", () => {
  all([
    ["|a b\na B", "/b<CR>", "a |b\na B"],
    ["|a b\na B", "/b<CR>n", "a b\na |B"],
    ["|a b\na B", "/B<CR>", "a b\na |B"],
    ["|ab b ab", "*", "ab b |ab"],
    ["|x a", "/zz<CR>", "|x a"],
    ["|aa\naa", ":s/a/b/<CR>", "|ba\naa"],
    ["|aa\naa", ":%s/a/b/g<CR>", "bb\n|bb"],
    ["|ab", ":s/\\(/x/<CR>", "|ab"],
    ["|a-b", ":s/(\\w)-(\\w)/\\2 & \\1/<CR>", "|b a-b a"],
    ["|a/b", ":s/\\//x/<CR>", "|axb"],
    ["|a\nb\nc", ":3<CR>", "a\nb\n|c"],
    ["|a\nb\nc", ":2,3d<CR>", "|a"],
    ["|a\na\na", "Vj:s/a/b/<CR>", "b\n|b\na"],
    ["|a b c", "maww`a", "|a b c"],
  ]);
});

test("the IDE does what is its own", () => {
  const { state, press } = open("|a");
  press("gdK3u<C-r>zzza:w<CR>ZZ");
  assert.deepEqual(state.ran, ["gotoDeclaration", "quickDocumentation", "undo 3", "redo 1", "center", "toggleFold", "save", "save", "close"]);
  press(":nothing<CR>");
  assert.equal(state.shown.line, "? :nothing");
});

test("keys that are not Vim's are left, and a stopped command does nothing", () => {
  const { vim, press, state } = open("|one two");
  assert.equal(vim.key("C-s"), false);
  assert.equal(vim.key("F5"), false);
  assert.equal(vim.key("Tab"), false);
  press("2d");
  assert.equal(state.shown.line, "2d");
  press("<Esc>w");
  assert.equal(state.text, "one two");
  assert.equal(state.head, 4);
});

test("no keys break it, and what is undone together ends", () => {
  let seed = 7;
  const next = (n) => (seed = (seed * 48271) % 2147483647) % n;
  const keys = [..."hjklwbeWBE0^$GdcyxXsSDCJpPuoOaAiIvV{}%~r.fFtT;,*#nN><123g'\"_/:'(", "Escape", "Escape", "Enter", "C-d", "C-u", "C-a", "Backspace"];
  for (let round = 0; round < 400; round += 1) {
    const { vim, state } = open("fn |a(b) {\n  x = \"1 y\";\n\n\tif (z) { é😀 }\n}\n");
    const pressed = [];
    for (let n = 0; n < 60; n += 1) {
      const key = keys[next(keys.length)];
      pressed.push(key);
      try {
        if (!vim.key(key) && vim.typing() && [...key].length === 1) {
          state.text = state.text.slice(0, state.head) + key + state.text.slice(state.head);
          state.anchor = state.head += key.length;
        }
      } catch (error) {
        assert.fail(`${pressed.join(" ")}: ${error.stack}`);
      }
      assert.ok(state.head >= 0 && state.head <= state.text.length, pressed.join(" "));
      if (state.text.length > 20_000) break;
    }
    for (let n = 0; n < 3; n += 1) vim.key("Escape");
    assert.equal(state.groups, 0, pressed.join(" "));
  }
});

test("a pressed key has the engine's name, and the IDE's shortcuts none", () => {
  const press = (key, more = {}) => ({ key, ...more });
  assert.equal(nameOf(press("a"), true), "a");
  assert.equal(nameOf(press("D", { ctrlKey: true }), true), "C-d");
  assert.equal(nameOf(press("d", { ctrlKey: true }), false), null);
  assert.equal(nameOf(press("[", { ctrlKey: true }), false), "C-[");
  assert.equal(nameOf(press("s", { metaKey: true }), true), null);
  assert.equal(nameOf(press("x", { altKey: true }), true), null);
  assert.equal(nameOf(press("{", { altKey: true, ctrlKey: true, getModifierState: () => true }), true), "{");
});
