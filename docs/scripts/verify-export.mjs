import { readFile, readdir } from "node:fs/promises";
import { join, relative, sep } from "node:path";
import { parse } from "smol-toml";

const output = join(process.cwd(), "out");
const basePath = process.env.PAGES_BASE_PATH ?? "";
const origin = "https://export.devforge.invalid";

async function filesUnder(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  return (await Promise.all(entries.map((entry) => {
    const path = join(directory, entry.name);
    return entry.isDirectory() ? filesUnder(path) : [relative(output, path).split(sep).join("/")];
  }))).flat();
}

const files = new Set(await filesUnder(output));
const bundle = parse(await readFile("../crates/app/devforge-desktop/bundled-plugins.toml", "utf8"));
const required = ["index.html", "robots.txt", "sitemap.xml"];
for (const locale of ["zh-CN", "en"]) {
  required.push(`${locale}/index.html`, `${locale}/plugins/index.html`, `${locale}/search/index.html`);
  for (const document of (await readdir(join("content", locale))).filter((file) => file.endsWith(".md"))) {
    required.push(`${locale}/docs/${document.slice(0, -3)}/index.html`);
  }
  for (const plugin of bundle.plugins) {
    required.push(`${locale}/plugins/${plugin}/index.html`);
  }
}

const errors = required.filter((path) => !files.has(path)).map((path) => `Missing required route: ${path}`);
const htmlPaths = [...files].filter((path) => path.endsWith(".html"));

for (const page of htmlPaths) {
  const html = await readFile(join(output, page), "utf8");
  const relativePage = page.endsWith("index.html") ? page.slice(0, -"index.html".length) : page;
  const pageUrl = new URL(`${basePath}/${relativePage}`, origin);
  for (const match of html.matchAll(/<(?:a|img|script|link)\b[^>]*?\s(?:href|src)="([^"]+)"/gi)) {
    const address = match[1].replaceAll("&amp;", "&");
    const url = new URL(address, pageUrl);
    if (url.origin !== origin) continue;
    if (basePath && url.pathname !== basePath && !url.pathname.startsWith(`${basePath}/`)) {
      errors.push(`${page}: reference escapes the Pages base path: ${address}`);
      continue;
    }
    const path = decodeURIComponent(url.pathname.slice(basePath.length)).replace(/^\/+/, "");
    const directoryIndex = `${path && !path.endsWith("/") ? `${path}/` : path}index.html`;
    if (!files.has(path) && !files.has(directoryIndex)) {
      errors.push(`${page}: missing exported reference: ${address}`);
    }
  }
}
if (errors.length) throw new Error(errors.join("\n"));
console.log(`Verified ${htmlPaths.length} static pages, ${bundle.plugins.length} bundled plugins and their export links.`);
