// Blocks of code that plugins draw (`codeBlocks/list`), such as diagrams: shown as a picture in
// place of their text in a Markdown preview and in what the AI answers.

import { loadModule, type DrawBlock, type Drawing } from "@devforge/plugin-ui";
import { create } from "zustand";

import { core, follow } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces } from "../i18n.ts";
import { pluginFileUrl, sdkFor } from "../workbench/PluginModule.tsx";

export interface BlockInfo {
  plugin: string;
  version: string;
  id: string;
  languages: string[];
  extensions: string[];
  module: string;
}

/** What became of a block's text. */
export type Drawn = { drawing: Drawing } | { problem: string };

/** The most drawings kept, so a text that is shown again has its pictures at once. */
const KEPT = 100;

const useBlocks = create<{ blocks: BlockInfo[]; dark: boolean }>()(() => ({ blocks: [], dark: false }));

let started = false;
let asked = 0;

async function load(): Promise<void> {
  const turn = (asked += 1);
  try {
    const client = await core();
    const blocks = (await client?.request<BlockInfo[]>("codeBlocks/list")) ?? [];
    if (client && blocks.length > 0) await loadNamespaces(client, [...new Set(blocks.map(({ plugin }) => plugin))]);
    if (turn === asked) useBlocks.setState({ blocks });
  } catch (reason) {
    console.warn("codeBlocks/list", reason);
  }
}

function start(): void {
  if (started) return;
  started = true;
  const root = document.documentElement;
  const look = () => {
    const dark = root.classList.contains("dark");
    if (dark !== useBlocks.getState().dark) useBlocks.setState({ dark });
  };
  look();
  new MutationObserver(look).observe(root, { attributes: true, attributeFilter: ["class"] });
  follow("codeBlocks/changed", () => void load());
  void load();
}

const modules = new Map<string, Promise<DrawBlock>>();
const known = new Map<string, Drawn | Promise<Drawn>>();

/** Draws `text`; at once when it was drawn before. */
function draw(info: BlockInfo, text: string, dark: boolean): Drawn | Promise<Drawn> {
  const code = `${info.plugin} ${info.version} ${info.module}`;
  const key = `${code} ${dark} ${text}`;
  const before = known.get(key);
  if (before) return before;
  let module = modules.get(code);
  if (!module) {
    // A module's `define` gives a function here: not a component but what draws a text.
    module = loadModule(pluginFileUrl(info.plugin, info.module, info.version), sdkFor(info.plugin)) as unknown as Promise<DrawBlock>;
    modules.set(code, module);
    module.catch(() => modules.delete(code));
  }
  const drawn = module
    .then((drawBlock) => drawBlock(text, { dark }))
    .then(
      (drawing): Drawn => ({ drawing }),
      (reason: unknown): Drawn => ({ problem: reason instanceof Error && !("code" in reason) ? reason.message : errorText(reason) }),
    )
    .then((result) => {
      known.set(key, result);
      return result;
    });
  known.set(key, drawn);
  for (const old of known.keys()) {
    if (known.size <= KEPT) break;
    known.delete(old);
  }
  return drawn;
}

/** The SVG of `drawing` as the address of a picture. */
export const drawingUrl = ({ svg }: Drawing) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;

const fileInfo = (blocks: BlockInfo[], path: string) =>
  blocks.find(({ extensions }) => extensions.some((extension) => path.toLowerCase().endsWith(extension)));

/** The endings of the files plugins draw whole. */
export function useDrawnEndings(): string[] {
  start();
  const blocks = useBlocks((state) => state.blocks);
  return blocks.flatMap((block) => block.extensions);
}

/** Whether a plugin draws the file at `path` whole. */
export function useDrawnFile(path: string): boolean {
  start();
  return useBlocks((state) => fileInfo(state.blocks, path) !== undefined);
}

/** Calls `shown` with what became of `text`, the file at `path`, and again as the theme changes. */
export function followDrawing(path: string, text: string, shown: (drawn: Drawn) => void): () => void {
  start();
  let turn = 0;
  const show = () => {
    const { blocks, dark } = useBlocks.getState();
    const info = fileInfo(blocks, path);
    const now = (turn += 1);
    if (info) void Promise.resolve(draw(info, text, dark)).then((drawn) => now === turn && shown(drawn));
  };
  show();
  const stop = useBlocks.subscribe(show);
  return () => {
    turn = -1;
    stop();
  };
}

export interface BlockOptions {
  /** The pictures shown last, by the place of their block: they stay until there are new ones. */
  last?: Map<number, Drawing>;
  /** How long to wait before drawing what was not drawn before, in milliseconds. */
  rest?: number;
  /** Leaves a block that cannot be drawn as its text, without saying why. */
  quiet?: boolean;
  label: string;
}

/**
 * Shows the blocks of code under `root` that plugins draw as pictures, now and when the theme or
 * the plugins change; returns a stop.
 */
export function drawBlocks(root: HTMLElement, { last, rest = 0, quiet = false, label }: BlockOptions): () => void {
  const codes = [...root.querySelectorAll<HTMLElement>("pre > code[data-language]")];
  if (codes.length === 0) return () => {};
  start();
  let turn = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const figures = new Map<HTMLElement, HTMLElement>();

  /** Puts `picture`, or nothing, in place of the text of `code`, with `problem` below. */
  const place = (code: HTMLElement, picture: Drawing | undefined, problem: string | null) => {
    const text = code.parentElement;
    if (!text) return;
    let figure = figures.get(code);
    if (!picture && !problem) {
      figure?.remove();
      figures.delete(code);
      text.hidden = false;
      return;
    }
    if (!figure) {
      figure = document.createElement("div");
      figure.className = "df-drawing";
      // The preview finds its place by the lines of what is shown.
      if (code.dataset.line) figure.dataset.line = code.dataset.line;
      text.before(figure);
      figures.set(code, figure);
    }
    figure.replaceChildren();
    if (picture) {
      const image = document.createElement("img");
      image.src = drawingUrl(picture);
      image.alt = label;
      image.width = Math.round(picture.width);
      image.height = Math.round(picture.height);
      figure.append(image);
    }
    if (problem) {
      const words = document.createElement("p");
      words.className = "df-drawing-problem";
      words.textContent = problem;
      figure.append(words);
    }
    text.hidden = picture !== undefined;
  };

  const show = () => {
    const { blocks, dark } = useBlocks.getState();
    const now = (turn += 1);
    clearTimeout(timer);
    const waiting: (() => void)[] = [];
    codes.forEach((code, i) => {
      const info = blocks.find(({ languages }) => languages.includes(code.dataset.language ?? ""));
      const text = code.textContent ?? "";
      if (!info || !text.trim()) return place(code, undefined, null);
      const finish = (drawn: Drawn) => {
        if (now !== turn) return;
        if ("drawing" in drawn) {
          last?.set(i, drawn.drawing);
          place(code, drawn.drawing, null);
        } else place(code, quiet ? undefined : last?.get(i), quiet ? null : drawn.problem);
      };
      const begin = () => {
        const drawn = draw(info, text, dark);
        if (drawn instanceof Promise) void drawn.then(finish);
        else finish(drawn);
      };
      const before = known.get(`${info.plugin} ${info.version} ${info.module} ${dark} ${text}`);
      if (before && !(before instanceof Promise)) finish(before);
      else {
        const picture = last?.get(i);
        if (picture) place(code, picture, null);
        waiting.push(begin);
      }
    });
    if (rest > 0) timer = setTimeout(() => waiting.forEach((begin) => begin()), rest);
    else waiting.forEach((begin) => begin());
  };
  show();
  const stop = useBlocks.subscribe(show);
  return () => {
    turn = -1;
    clearTimeout(timer);
    stop();
  };
}
