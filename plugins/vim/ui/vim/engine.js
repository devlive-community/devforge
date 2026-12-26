// Vim's keys. An engine belongs to one editor, which it knows only by these:
//
//   text()                       all of the text
//   selection()                  {anchor, head}
//   select(anchor, head)         selects, and shows the cursor
//   change(edits, head)          replaces `[{from, to, insert}]` at once and puts the cursor there
//   group(on)                    whether what is changed from now on is undone together
//   undo(times), redo(times), run(command), save(), close()
//   scroll(where), page()        the line of the cursor to "top", "center" or "bottom"; the lines
//                                in sight: {first, last}
//   indent()                     one step of indentation
//   copy(text), paste()          the clipboard; what is in it comes as a promise
//   show({mode, block, line})    what the user sees: the mode, where the block cursor is (or
//                                null), and the line at the bottom
//
// What engines share (registers, the last search) is in `shared`. Visual mode's cursor is on a
// character, which is selected too; the editor's is between two.

import * as at from "./text.js";

export const newShared = () => ({ registers: {}, search: null, found: null, change: null });

const OPERATORS = new Set(["d", "c", "y", "<", ">", "gu", "gU", "g~", "gc"]);
/** Keys that need one more: what they are to be done with. */
const PREFIXES = new Set(["g", "z", "Z"]);
const WITH_SIGN = new Set(["f", "F", "t", "T", "r", "m", "'", "`", '"']);
/** Commands of the IDE. */
const WINDOW = {
  gd: "gotoDeclaration",
  gD: "gotoTypeDeclaration",
  gi: "gotoImplementation",
  gr: "findUsages",
  K: "quickDocumentation",
  "]c": "nextChange",
  "[c": "previousChange",
};

const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");

/** `pattern` as a search: case counts only when it has a capital letter. */
function expression(pattern, flags = "") {
  const sensitive = /[A-Z]/.test(pattern.replace(/\\./g, ""));
  const plain = pattern.replace(/\\</g, "\\b").replace(/\\>/g, "\\b");
  try {
    return new RegExp(plain, `gm${sensitive ? "" : "i"}${flags}`);
  } catch {
    return new RegExp(escaped(pattern), `gm${sensitive ? "" : "i"}${flags}`);
  }
}

export function createVim(editor, shared = newShared()) {
  let mode = "normal";
  /** Visual mode's other end, and its cursor. */
  let anchor = 0;
  let head = 0;
  /** What was selected last: for `gv` and `:'<,'>`. */
  let last = null;
  /** The column up and down keep to; Infinity after `$`. */
  let column = null;
  let marks = {};
  /** What was pressed of a command that is not complete. */
  let pending = [];
  /** The line at the bottom being written: {kind, text}. */
  let prompt = null;
  let message = "";
  /** What is being inserted: where, how long the text was, how often, and the command. */
  let inserting = null;
  let replaying = false;

  const text = () => editor.text();
  const visual = () => mode === "visual" || mode === "lines";
  const here = () => (visual() ? head : at.onCharacter(text(), editor.selection().head));

  function show() {
    const t = text();
    const block = mode === "insert" ? null : visual() ? head : at.onCharacter(t, editor.selection().head);
    const line = prompt ? prompt.kind + prompt.text : message || pending.join("");
    editor.show({ mode, block, line });
  }

  function selectVisual() {
    const t = text();
    let [from, to] = [Math.min(anchor, head), Math.max(anchor, head)];
    if (mode === "lines") [from, to] = [at.lineStart(t, from), Math.min(t.length, at.lineEnd(t, to) + 1)];
    else to = at.after(t, to);
    if (head < anchor) editor.select(to, from);
    else editor.select(from, to);
  }

  function move(to) {
    if (visual()) {
      head = at.onCharacter(text(), to);
      selectVisual();
    } else {
      const place = at.onCharacter(text(), to);
      editor.select(place, place);
    }
  }

  function toNormal(to) {
    if (visual()) last = { anchor, head, mode };
    mode = "normal";
    if (to !== undefined) move(to);
  }

  // Registers.

  function store(name, value, yanked) {
    if (name === "_") return;
    if (name === "+" || name === "*") return editor.copy(value.text);
    shared.registers['"'] = value;
    if (yanked) shared.registers["0"] = value;
    if (!name) return;
    const known = shared.registers[name.toLowerCase()];
    const more = name !== name.toLowerCase() && known;
    shared.registers[name.toLowerCase()] = more
      ? { text: known.text + (value.linewise && !known.text.endsWith("\n") ? "\n" : "") + value.text, linewise: known.linewise || value.linewise }
      : value;
  }

  function withRegister(name, then) {
    if (name === "+" || name === "*") {
      return void editor.paste().then((found) => {
        if (!found) return;
        then({ text: found, linewise: found.endsWith("\n") });
        show();
      });
    }
    const value = shared.registers[(name || '"').toLowerCase()];
    if (value) then(value);
  }

  // Inserting.

  function insert(place, count, command) {
    mode = "insert";
    editor.select(place, place);
    inserting = { from: place, length: text().length, count, command };
    if (!replaying) editor.group(true);
  }

  function endInsert() {
    const t = text();
    const { from, length, count, command } = inserting;
    const added = Math.max(0, t.length - length);
    const typed = t.slice(from, from + added);
    let place = editor.selection().head;
    if (count > 1 && typed) {
      const more = typed.repeat(count - 1);
      place += more.length;
      editor.change([{ from: from + added, to: from + added, insert: more }], place);
    }
    inserting = null;
    mode = "normal";
    if (!replaying) editor.group(false);
    if (command) shared.change = { ...command, typed };
    const now = text();
    move(place > at.lineStart(now, place) ? at.before(now, place) : place);
  }

  // Operators.

  /** Does `operator` to `[from, to)`, whole lines when `linewise` (`to` in the last one then). */
  function operate(operator, from, to, linewise, { register, command, count = 1 } = {}) {
    const t = text();
    if (linewise) [from, to] = [at.lineStart(t, from), at.lineEnd(t, to)];
    const taken = t.slice(from, to);
    const value = { text: linewise ? `${taken}\n` : taken, linewise };
    const wasVisual = visual();
    if (wasVisual) last = { anchor, head, mode };
    mode = "normal";
    switch (operator) {
      case "y":
        store(register, value, true);
        return move(linewise && !wasVisual ? Math.min(here(), at.lineStart(t, from) + (here() - at.lineStart(t, here()))) : from);
      case "d": {
        store(register, value, false);
        if (!linewise) {
          editor.change([{ from, to, insert: "" }], from);
          return move(from);
        }
        // The last line goes with the end of the one before it.
        const [start, end] = to < t.length ? [from, to + 1] : [Math.max(0, from - 1), to];
        editor.change([{ from: start, to: end, insert: "" }], start);
        return move(at.firstWord(text(), Math.min(start, text().length)));
      }
      case "c": {
        store(register, value, false);
        if (!replaying) editor.group(true);
        const start = linewise ? at.firstWord(t, from) : from;
        const place = Math.min(start, to);
        editor.change([{ from: place, to, insert: "" }], place);
        return insert(place, 1, command);
      }
      case ">":
      case "<": {
        const step = editor.indent();
        const edits = [];
        for (let line = at.lineStart(t, from); line <= at.lineEnd(t, Math.max(from, linewise ? to : to - 1)); line = at.lineEnd(t, line) + 1) {
          if (operator === ">") {
            if (at.lineEnd(t, line) > line) edits.push({ from: line, to: line, insert: step.repeat(count) });
          } else {
            let end = line;
            for (let n = 0; n < count; n += 1) {
              if (t[end] === "\t") end += 1;
              else for (let k = 0; k < Math.max(1, step === "\t" ? 4 : step.length) && t[end] === " "; k += 1) end += 1;
            }
            if (end > line) edits.push({ from: line, to: end, insert: "" });
          }
        }
        editor.change(edits, at.lineStart(t, from));
        return move(at.firstWord(text(), at.lineStart(t, from)));
      }
      case "gu":
      case "gU":
      case "g~": {
        const turned = [...taken].map((c) => (operator === "gu" || (operator === "g~" && c !== c.toLowerCase()) ? c.toLowerCase() : c.toUpperCase())).join("");
        editor.change([{ from, to, insert: turned }], from);
        return move(from);
      }
      case "gc":
        editor.select(from, to);
        editor.run("toggleComment");
        return move(at.firstWord(text(), Math.min(from, text().length)));
    }
  }

  function put(value, afterwards, count) {
    const t = text();
    const place = here();
    const all = value.text.repeat(count);
    if (value.linewise) {
      const end = at.lineEnd(t, place);
      const lines = all.replace(/\n$/, "");
      if (afterwards) {
        editor.change([{ from: end, to: end, insert: `\n${lines}` }], end + 1);
        return move(at.firstWord(text(), end + 1));
      }
      const start = at.lineStart(t, place);
      editor.change([{ from: start, to: start, insert: `${lines}\n` }], start);
      return move(at.firstWord(text(), start));
    }
    const from = afterwards && at.lineEnd(t, place) > place ? at.after(t, place) : place;
    editor.change([{ from, to: from, insert: all }], from);
    move(all.includes("\n") ? from : from + Math.max(0, all.length - 1));
  }

  // Searching.

  function search(forward, count) {
    if (!shared.search) return -1;
    const t = text();
    const places = [...t.matchAll(expression(shared.search.pattern))].map((found) => found.index);
    if (places.length === 0) {
      message = `? ${shared.search.pattern}`;
      return -1;
    }
    let place = here();
    for (; count > 0; count -= 1) {
      place = forward ? (places.find((p) => p > place) ?? places[0]) : (places.findLast((p) => p < place) ?? places.at(-1));
    }
    return place;
  }

  // Motions: {to, linewise?, inclusive?, keeps?} or null; undefined for keys that are none.

  function vertical(lines) {
    const t = text();
    const place = here();
    const start = at.lineStart(t, place);
    if (column === null) column = place - start;
    let to = start;
    for (let n = Math.abs(lines); n > 0; n -= 1) {
      if (lines > 0) {
        const end = at.lineEnd(t, to);
        if (end >= t.length) break;
        to = end + 1;
      } else {
        if (to === 0) break;
        to = at.lineStart(t, to - 1);
      }
    }
    if (to === start) return null;
    return { to: at.onCharacter(t, Math.min(at.lineEnd(t, to), to + column)), linewise: true, keeps: true };
  }

  function repeat(count, step) {
    let to = here();
    for (; count > 0; count -= 1) to = step(to);
    return to;
  }

  function motion(key, sign, count, operator) {
    const t = text();
    const place = here();
    const n = count ?? 1;
    switch (key) {
      case "h":
      case "ArrowLeft":
      case "Backspace":
        return { to: Math.max(at.lineStart(t, place), repeat(n, (i) => at.before(t, i))) };
      case "l":
      case "ArrowRight":
      case " ":
        return { to: Math.min(at.lineEnd(t, place), repeat(n, (i) => at.after(t, i))) };
      case "j":
      case "ArrowDown":
      case "C-n":
        return vertical(n);
      case "k":
      case "ArrowUp":
      case "C-p":
        return vertical(-n);
      case "+":
      case "Enter": {
        const line = vertical(n);
        return line && { to: at.firstWord(t, line.to), linewise: true };
      }
      case "-": {
        const line = vertical(-n);
        return line && { to: at.firstWord(t, line.to), linewise: true };
      }
      case "_":
        return { to: at.firstWord(t, at.lineAt(t, at.lineOf(t, place) + n - 1)), linewise: true };
      case "0":
      case "Home":
        return { to: at.lineStart(t, place) };
      case "^":
        return { to: at.firstWord(t, place) };
      case "$":
      case "End": {
        const line = at.lineAt(t, at.lineOf(t, place) + n - 1);
        return { to: at.lineEnd(t, line), end: true };
      }
      case "|":
        return { to: Math.min(at.lineEnd(t, place), at.lineStart(t, place) + n - 1) };
      case "w":
      case "W": {
        const big = key === "W";
        if (operator === "c" && t[place] !== undefined && !/\s/.test(t[place])) {
          // As `ce`, but a word's last letter is its end already.
          const end = repeat(n, (i) => at.wordEnd(t, i === place ? at.before(t, i) + (i === 0 ? -1 : 0) : i, big));
          return { to: Math.max(place, end), inclusive: true };
        }
        let to = repeat(n, (i) => at.wordForward(t, i, big));
        if (operator) {
          const line = at.lineStart(t, to);
          if (line > place && t.slice(line, to).trim() === "" && line - 1 > place) to = line - 1;
        }
        return { to };
      }
      case "e":
      case "E":
        return { to: repeat(n, (i) => at.wordEnd(t, i, key === "E")), inclusive: true };
      case "b":
      case "B":
        return { to: repeat(n, (i) => at.wordBack(t, i, key === "B")) };
      case "ge":
      case "gE":
        return { to: repeat(n, (i) => at.wordEndBack(t, i, key === "gE")), inclusive: true };
      case "gg":
      case "G": {
        const line = count === null ? (key === "gg" ? 0 : Infinity) : count - 1;
        const to = line === Infinity ? at.lineStart(t, t.length) : at.lineAt(t, line);
        return { to: at.firstWord(t, to), linewise: true, jump: true };
      }
      case "{":
        return { to: repeat(n, (i) => at.paragraphBack(t, i)), jump: true };
      case "}":
        return { to: repeat(n, (i) => at.paragraphForward(t, i)), jump: true };
      case "%": {
        if (count !== null) {
          const lines = at.lineOf(t, t.length) + 1;
          return { to: at.firstWord(t, at.lineAt(t, Math.ceil((count * lines) / 100) - 1)), linewise: true, jump: true };
        }
        const near = t.slice(place, at.lineEnd(t, place)).search(/[()[\]{}]/);
        const to = near < 0 ? -1 : at.partner(t, place + near);
        return to < 0 ? null : { to, inclusive: true, jump: true };
      }
      case "f":
      case "F":
      case "t":
      case "T": {
        shared.found = { sign, forward: key === "f" || key === "t", till: key === "t" || key === "T" };
        const { forward, till } = shared.found;
        const to = at.find(t, place, sign, forward, till, n);
        return to < 0 ? null : { to, inclusive: forward };
      }
      case ";":
      case ",": {
        if (!shared.found) return null;
        const forward = shared.found.forward === (key === ";");
        const to = at.find(t, place, shared.found.sign, forward, shared.found.till, n, true);
        return to < 0 ? null : { to, inclusive: forward };
      }
      case "n":
      case "N": {
        const to = search((shared.search?.forward ?? true) === (key === "n"), n);
        return to < 0 ? null : { to, jump: true };
      }
      case "*":
      case "#": {
        const word = at.textObject(t, place, "w", false);
        const name = t.slice(word.from, word.to);
        if (!name.trim()) return null;
        shared.search = { pattern: /^[\p{L}\p{N}_]+$/u.test(name) ? `\\<${name}\\>` : escaped(name), forward: key === "*" };
        const to = search(key === "*", n);
        return to < 0 ? null : { to, jump: true };
      }
      case "'":
      case "`": {
        const to = marks[sign === "'" ? "`" : sign];
        if (to === undefined) return null;
        const place = Math.min(to, t.length);
        return key === "'" ? { to: at.firstWord(t, place), linewise: true, jump: true } : { to: place, jump: true };
      }
      case "H":
      case "M":
      case "L": {
        const { first, last } = editor.page();
        const line = key === "H" ? first + n - 1 : key === "L" ? last - n + 1 : Math.floor((first + last) / 2);
        return { to: at.firstWord(t, at.lineAt(t, Math.max(0, line))), linewise: true, jump: true };
      }
      case "C-d":
      case "C-u":
      case "C-f":
      case "C-b": {
        const { first, last } = editor.page();
        const page = Math.max(1, last - first);
        const lines = key === "C-d" || key === "C-u" ? Math.ceil(page / 2) : page;
        return vertical((key === "C-d" || key === "C-f" ? 1 : -1) * lines * n);
      }
    }
    return undefined;
  }

  // The lines `:` commands are about, and those commands.

  function execute(line) {
    const t = text();
    const now = at.lineOf(t, here());
    const lastLine = at.lineOf(t, t.length);
    const place = (written) => {
      if (written === ".") return now;
      if (written === "$") return lastLine;
      if (written === "'<" || written === "'>") {
        if (!last) return now;
        const ends = [last.anchor, last.head].map((p) => at.lineOf(t, Math.min(p, t.length)));
        return written === "'<" ? Math.min(...ends) : Math.max(...ends);
      }
      return Number(written) - 1;
    };
    const one = "(?:\\d+|\\.|\\$|'<|'>)";
    const parts = new RegExp(`^\\s*(?:(%)|(${one})(?:,(${one}))?)?\\s*(.*)$`).exec(line);
    const [, all, first, second, command] = parts;
    const from = Math.max(0, all ? 0 : first ? place(first) : now);
    const to = Math.min(lastLine, all ? lastLine : second ? place(second) : first ? from : now);
    const lines = () => [at.lineAt(t, Math.min(from, to)), at.lineEnd(t, at.lineAt(t, Math.max(from, to)))];
    if (!command) {
      if (first) move(at.firstWord(t, at.lineAt(t, second ? to : from)));
      return;
    }
    const change = /^s(?:ubstitute)?([^\w\s])(.*)$/.exec(command);
    if (change) return substitute(change[1], change[2], ...lines());
    switch (command.replace(/!$/, "")) {
      case "w":
      case "wa":
        return editor.save();
      case "q":
        return editor.close();
      case "wq":
      case "x":
        editor.save();
        return editor.close();
      case "d":
        return operate("d", ...lines(), true);
      case "y":
        return operate("y", ...lines(), true);
      case "noh":
      case "nohlsearch":
        return;
      default:
        message = `? :${command}`;
    }
  }

  function substitute(sign, rest, from, to) {
    const parts = [""];
    for (let i = 0; i < rest.length; i += 1) {
      if (rest[i] === "\\" && i + 1 < rest.length) {
        parts[parts.length - 1] += rest[i + 1] === sign ? sign : rest[i] + rest[i + 1];
        i += 1;
      } else if (rest[i] === sign && parts.length < 3) parts.push("");
      else parts[parts.length - 1] += rest[i];
    }
    const [written, replacement = "", flags = ""] = parts;
    const pattern = written || shared.search?.pattern;
    if (!pattern) return;
    shared.search = { pattern, forward: true };
    const wanted = expression(pattern, "");
    const search = flags.includes("I") ? new RegExp(wanted.source, "gm") : flags.includes("i") ? new RegExp(wanted.source, "gim") : wanted;
    const t = text();
    const edits = [];
    let line = -1;
    for (const found of t.slice(from, to).matchAll(search)) {
      const start = from + found.index;
      if (!flags.includes("g") && at.lineStart(t, start) === line) continue;
      line = at.lineStart(t, start);
      const insert = replacement.replace(/\\(.)|&/g, (whole, sign) => {
        if (whole === "&") return found[0];
        if (/\d/.test(sign)) return sign === "0" ? found[0] : (found[Number(sign)] ?? "");
        return sign === "n" || sign === "r" ? "\n" : sign === "t" ? "\t" : sign;
      });
      edits.push({ from: start, to: start + found[0].length, insert });
    }
    if (edits.length === 0) {
      message = `? ${pattern}`;
      return;
    }
    editor.change(edits, edits[0].from);
    move(at.firstWord(text(), edits.at(-1).from + edits.slice(0, -1).reduce((sum, e) => sum + e.insert.length - (e.to - e.from), 0)));
  }

  function typePrompt(key) {
    if (key === "Escape" || key === "C-[" || (key === "Backspace" && !prompt.text)) prompt = null;
    else if (key === "Backspace") prompt.text = [...prompt.text].slice(0, -1).join("");
    else if (key === "Enter") {
      const { kind, text: written, then } = prompt;
      prompt = null;
      if (kind === ":") return execute(written);
      if (written) shared.search = { pattern: written, forward: kind === "/" };
      then();
    } else if ([...key].length === 1) prompt.text += key;
  }

  // Commands.

  /**
   * What the keys pressed so far ask for: {count, register, operator, key, sign, object, …}, or
   * null while more are needed.
   */
  function parse(keys) {
    let i = 0;
    const command = { register: "", count: null, operator: null, key: null, sign: null };
    const number = () => {
      let digits = "";
      while (i < keys.length && (/^[1-9]$/.test(keys[i]) || (digits && keys[i] === "0"))) digits += keys[i++];
      return digits ? Math.min(Number(digits), 100_000) : null;
    };
    const key = () => {
      if (i >= keys.length) return null;
      const first = keys[i++];
      if (!PREFIXES.has(first) && first !== "[" && first !== "]") return first;
      return i < keys.length ? first + keys[i++] : null;
    };
    let counts = [number()];
    while (keys[i] === '"') {
      if (i + 1 >= keys.length) return null;
      command.register = keys[i + 1];
      i += 2;
      counts.push(number());
    }
    let found = key();
    if (found === null) return null;
    if (OPERATORS.has(found) && !visual()) {
      command.operator = found;
      counts.push(number());
      found = key();
      if (found === null) return null;
    }
    counts = counts.filter((n) => n !== null);
    command.count = counts.length ? counts.reduce((a, b) => a * b) : null;
    command.key = found;
    const object = (found === "i" || found === "a") && (command.operator || visual());
    if (object || WITH_SIGN.has(found)) {
      if (i >= keys.length) return null;
      command.sign = keys[i];
      command.object = object;
    }
    return command;
  }

  function begin(kind, then) {
    prompt = { kind, text: "", then };
  }

  function run(command, keys) {
    const { key, sign, count, register, operator } = command;
    const n = count ?? 1;
    const t = text();
    const place = here();
    const kept = { keys };
    const changed = () => {
      if (!replaying) shared.change = { ...kept, typed: "" };
    };

    if (command.object) {
      const found = at.textObject(t, place, sign, key === "a", n);
      if (!found) return;
      if (visual()) {
        [anchor, head] = [found.from, Math.max(found.from, at.before(t, found.to))];
        if (found.linewise) mode = "lines";
        return selectVisual();
      }
      if (operator !== "y") changed();
      return operate(operator, found.from, found.to, found.linewise === true, { register, command: kept });
    }

    if (operator) {
      // `dd`, `gcc`, `gUU`: the lines themselves.
      if (key === operator || key === operator.at(-1) || (operator.startsWith("g") && key === operator)) {
        if (operator !== "y") changed();
        const end = at.lineAt(t, at.lineOf(t, place) + n - 1);
        return operate(operator, place, end, true, { register, command: kept });
      }
      if (key === "/" || key === "?") {
        return begin(key, () => {
          const to = search(key === "/", n);
          if (to >= 0) operate(operator, Math.min(place, to), Math.max(place, to), false, { register });
        });
      }
      const found = motion(key, sign, count, operator);
      column = null;
      if (!found) return;
      if (operator !== "y") changed();
      let [from, to] = [Math.min(place, found.to), Math.max(place, found.to)];
      if (found.inclusive && !found.linewise) to = at.after(t, to);
      return operate(operator, from, to, found.linewise === true, { register, command: kept });
    }

    if (key === "/" || key === "?") {
      return begin(key, () => {
        const to = search(key === "/", n);
        if (to < 0) return;
        marks["`"] = place;
        move(to);
      });
    }

    const found = motion(key, sign, count, null);
    if (found !== undefined) {
      if (!found) return;
      if (!found.keeps) column = found.end ? Infinity : null;
      if (found.jump) marks["`"] = place;
      return move(found.to);
    }
    column = null;

    if (visual()) return runVisual(command, kept);

    switch (key) {
      case "i":
        return insert(place, n, kept);
      case "a":
        return insert(at.lineEnd(t, place) > place ? at.after(t, place) : place, n, kept);
      case "I":
        return insert(at.firstWord(t, place), n, kept);
      case "A":
        return insert(at.lineEnd(t, place), n, kept);
      case "o":
      case "O": {
        const margin = t.slice(at.lineStart(t, place), at.firstWord(t, place));
        if (!replaying) editor.group(true);
        const from = key === "o" ? at.lineEnd(t, place) : at.lineStart(t, place);
        const to = from + margin.length + (key === "o" ? 1 : 0);
        editor.change([{ from, to: from, insert: key === "o" ? `\n${margin}` : `${margin}\n` }], to);
        return insert(to, 1, kept);
      }
      case "x":
      case "Delete":
        if (at.lineEnd(t, place) === place) return;
        changed();
        return operate("d", place, Math.min(at.lineEnd(t, place), repeat(n, (i) => at.after(t, i))), false, { register });
      case "X":
        changed();
        return operate("d", Math.max(at.lineStart(t, place), repeat(n, (i) => at.before(t, i))), place, false, { register });
      case "D":
      case "C":
        changed();
        return operate(key.toLowerCase(), place, at.lineEnd(t, place), false, { register, command: kept });
      case "Y":
        return operate("y", place, at.lineAt(t, at.lineOf(t, place) + n - 1), true, { register });
      case "s":
        return operate("c", place, Math.min(at.lineEnd(t, place), repeat(n, (i) => at.after(t, i))), false, { register, command: kept });
      case "S":
        return operate("c", place, at.lineAt(t, at.lineOf(t, place) + n - 1), true, { register, command: kept });
      case "r": {
        const end = repeat(n, (i) => at.after(t, i));
        if (end > at.lineEnd(t, place) || (sign !== "Enter" && [...sign].length !== 1)) return;
        changed();
        const put = sign === "Enter" ? "\n" : sign.repeat(n);
        editor.change([{ from: place, to: end, insert: put }], place);
        return move(place + put.length - sign.length * (sign === "Enter" ? 0 : 1));
      }
      case "~": {
        const end = Math.min(at.lineEnd(t, place), repeat(n, (i) => at.after(t, i)));
        changed();
        operate("g~", place, end, false);
        return move(end);
      }
      case "J":
        changed();
        return join(place, Math.max(2, n));
      case "p":
      case "P":
        changed();
        return withRegister(register, (value) => put(value, key === "p", n));
      case "u":
        return editor.undo(n);
      case "C-r":
        return editor.redo(n);
      case "C-a":
      case "C-x":
        changed();
        return count10(key === "C-a" ? n : -n);
      case ".":
        return again(count);
      case "v":
      case "V":
        [anchor, head] = [place, place];
        mode = key === "v" ? "visual" : "lines";
        return selectVisual();
      case "gv":
        if (!last) return;
        [anchor, head] = [Math.min(last.anchor, t.length), Math.min(last.head, t.length)];
        mode = last.mode;
        return selectVisual();
      case "m":
        marks[sign] = place;
        return;
      case ":":
        return begin(":");
      case "zz":
      case "zt":
      case "zb":
        return editor.scroll({ z: "center", t: "top", b: "bottom" }[key[1]]);
      case "za":
      case "zo":
      case "zc":
      case "zM":
      case "zR":
        return editor.run({ a: "toggleFold", o: "unfold", c: "fold", M: "foldAll", R: "unfoldAll" }[key[1]]);
      case "ZZ":
        editor.save();
        return editor.close();
      case "ZQ":
        return editor.close();
      default:
        if (WINDOW[key]) editor.run(WINDOW[key]);
    }
  }

  function runVisual({ key, sign, count, register }, kept) {
    const t = text();
    const [from, to] = [Math.min(anchor, head), Math.max(anchor, head)];
    const linewise = mode === "lines";
    const end = linewise ? to : at.after(t, to);
    kept.visual = { linewise, lines: at.lineOf(t, to) - at.lineOf(t, from), length: end - from };
    const does = (operator, whole = linewise) => {
      if (operator !== "y" && !replaying) shared.change = { ...kept, typed: "" };
      operate(operator, from, whole && !linewise ? to : end, whole, { register, command: kept, count: count ?? 1 });
    };
    switch (key) {
      case "o":
        [anchor, head] = [head, anchor];
        return selectVisual();
      case "v":
      case "V": {
        const next = key === "v" ? "visual" : "lines";
        if (mode === next) return toNormal(head);
        mode = next;
        return selectVisual();
      }
      case "d":
      case "x":
      case "Delete":
        return does("d");
      case "D":
      case "X":
        return does("d", true);
      case "c":
      case "s":
        return does("c");
      case "C":
      case "S":
        return does("c", true);
      case "y":
        return does("y");
      case "Y":
        return does("y", true);
      case ">":
      case "<":
        return does(key, true);
      case "u":
      case "gu":
        return does("gu");
      case "U":
      case "gU":
        return does("gU");
      case "~":
      case "g~":
        return does("g~");
      case "gc":
        return does("gc", true);
      case "J":
        toNormal();
        if (!replaying) shared.change = { ...kept, typed: "" };
        return join(from, Math.max(2, at.lineOf(t, to) - at.lineOf(t, from) + 1));
      case "r": {
        if ([...sign].length !== 1) return;
        toNormal();
        if (!replaying) shared.change = { ...kept, typed: "" };
        const [a, b] = linewise ? [at.lineStart(t, from), at.lineEnd(t, to)] : [from, end];
        editor.change([{ from: a, to: b, insert: t.slice(a, b).replace(/[^\n]/gu, sign) }], a);
        return move(a);
      }
      case "p":
      case "P":
        return withRegister(register, (value) => {
          const old = shared.registers['"'];
          operate("c", from, end, linewise, {});
          // Not left inserting: what was selected is replaced.
          inserting = null;
          mode = "normal";
          const spot = editor.selection().head;
          const [a, whole] = linewise ? [at.lineStart(text(), spot), true] : [spot, false];
          const insert = whole ? value.text.replace(/\n$/, "") : value.linewise ? `\n${value.text}` : value.text;
          editor.change([{ from: a, to: spot, insert }], a);
          editor.group(false);
          if (key === "P") shared.registers['"'] = old;
          move(whole || insert.includes("\n") ? at.firstWord(text(), a) : a + Math.max(0, insert.length - 1));
        });
      case ":":
        toNormal(head);
        begin(":");
        prompt.text = "'<,'>";
        return;
      case "zz":
      case "zt":
      case "zb":
        return editor.scroll({ z: "center", t: "top", b: "bottom" }[key[1]]);
    }
  }

  function join(place, lines) {
    const t = text();
    const edits = [];
    let end = at.lineEnd(t, place);
    let spot = place;
    for (let n = 1; n < lines && end < t.length; n += 1) {
      let next = end + 1;
      while (t[next] === " " || t[next] === "\t") next += 1;
      let start = end;
      while (start > at.lineStart(t, end) && (t[start - 1] === " " || t[start - 1] === "\t")) start -= 1;
      const bare = next >= t.length || t[next] === "\n" || t[next] === ")" || start === at.lineStart(t, end);
      const gone = edits.reduce((sum, e) => sum + e.to - e.from - e.insert.length, 0);
      spot = start - gone;
      edits.push({ from: start, to: next, insert: bare ? "" : " " });
      end = at.lineEnd(t, next);
    }
    if (edits.length === 0) return;
    editor.change(edits, spot);
    move(spot);
  }

  /** Adds to the number at or after the cursor. */
  function count10(by) {
    const t = text();
    const place = here();
    const start = at.lineStart(t, place);
    for (const found of t.slice(start, at.lineEnd(t, place)).matchAll(/-?\d+/g)) {
      const from = start + found.index;
      const to = from + found[0].length;
      if (to <= place) continue;
      const insert = String(BigInt(found[0]) + BigInt(by));
      editor.change([{ from, to, insert }], from);
      return move(from + insert.length - 1);
    }
  }

  /** `.`: the last change, here. */
  function again(count) {
    const change = shared.change;
    if (!change || replaying) return;
    replaying = true;
    editor.group(true);
    try {
      const t = text();
      if (change.visual) {
        anchor = here();
        const { linewise, lines, length } = change.visual;
        mode = linewise ? "lines" : "visual";
        head = linewise ? at.lineAt(t, at.lineOf(t, anchor) + lines) : Math.max(anchor, at.before(t, Math.min(t.length, anchor + length)));
      }
      const keys = [...change.keys];
      if (count !== null) {
        while (/^[1-9]$/.test(keys[0])) keys.shift();
        keys.unshift(...String(count));
      }
      const command = parse(keys);
      if (command) run(command, change.keys);
      if (mode === "insert") {
        const spot = editor.selection().head;
        editor.change([{ from: spot, to: spot, insert: change.typed }], spot + change.typed.length);
        endInsert();
      }
    } finally {
      replaying = false;
      editor.group(false);
      shared.change = change;
    }
  }

  /** The mouse may have selected something, or put the cursor elsewhere. */
  function follow() {
    const { anchor: a, head: h } = editor.selection();
    if (mode === "normal" && a !== h) {
      mode = "visual";
      const t = text();
      [anchor, head] = h > a ? [a, at.before(t, h)] : [at.before(t, a), h];
    } else if (visual() && a === h) mode = "normal";
  }

  show();
  return {
    /** Whether typing goes into the text. */
    typing: () => mode === "insert",
    /** The selection is another without a key: a click, a jump. */
    moved() {
      if (mode === "insert") return;
      follow();
      show();
    },
    /** A key by its name (`a`, `Escape`, `C-d`); whether it was for Vim. */
    key(key) {
      if (mode === "insert") {
        if (key !== "Escape" && key !== "C-[") return false;
        endInsert();
        show();
        return true;
      }
      message = "";
      if (prompt) {
        typePrompt(key);
        show();
        return true;
      }
      if (key === "Escape" || key === "C-[") {
        const idle = pending.length === 0 && !visual();
        pending = [];
        if (visual()) toNormal(head);
        show();
        return !idle;
      }
      follow();
      if (key.startsWith("C-") && !/^C-[dufbrnpax]$/.test(key)) return false;
      if ([...key].length > 1 && !key.startsWith("C-") && !/^(Arrow|Home|End|Enter|Backspace|Delete)/.test(key)) return false;
      pending.push(key);
      const command = parse(pending);
      if (command) {
        const keys = pending;
        pending = [];
        run(command, keys);
      }
      show();
      return true;
    },
  };
}
