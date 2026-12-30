// Draws the icons: `node plugins/file-icons/scripts/draw.mjs`. Languages are letters on a tile of
// their color, everything else a line drawing; none is a trademark of what it stands for.
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = join(dirname(fileURLToPath(import.meta.url)), "..");
const app = createRequire(join(here, "../../frontend/app/package.json"));
const shapes = join(dirname(app.resolve("lucide-react")), "..", "esm", "icons");

/** The elements of a Lucide shape. */
function shape(name) {
  const text = readFileSync(join(shapes, `${name}.mjs`), "utf8");
  const alias = /from ['"]\.\/([\w-]+)\.mjs['"]/.exec(text);
  if (alias && !text.includes("__iconData = ")) return shape(alias[1]);
  const start = text.indexOf("__iconData = ") + 13;
  return Function(`return (${text.slice(start, text.indexOf("\n};", start) + 2)})`)().node
    .map(([tag, { key: _, ...attributes }]) => `<${tag} ${Object.entries(attributes).map(([k, v]) => `${k}="${v}"`).join(" ")}/>`)
    .join("");
}

/** Letters as strokes in a box of 5 by 8. */
const LETTERS = {
  A: "M0 8L2.5 0L5 8M1 5.2H4",
  B: "M.3 0V8H3a2 2 0 0 0 0-4.2H.3H2.7a1.9 1.9 0 0 0 0-3.8H.3",
  C: "M5 1.4A2.7 2.7 0 0 0 .3 3V5A2.7 2.7 0 0 0 5 6.6",
  D: "M.3 0V8H2A3 3 0 0 0 5 5V3A3 3 0 0 0 2 0H.3",
  E: "M4.6 0H.4V8H4.6M.4 4H4",
  F: "M4.8 0H.5V8M.5 4H4",
  G: "M4.9 1.3A2.7 2.7 0 0 0 .2 3V5A2.7 2.7 0 0 0 5 5V4.4H3",
  H: "M.3 0V8M4.7 0V8M.3 4H4.7",
  J: "M4 0V5.6A1.9 1.9 0 0 1 .2 6",
  K: "M.4 0V8M4.8 0L.5 4.8M2 3.4L5 8",
  L: "M.6 0V8H4.8",
  M: "M.1 8V0L2.5 4.6L4.9 0V8",
  N: "M.3 8V0L4.7 8V0",
  O: "M.2 3A2.4 2.4 0 0 1 4.8 3V5A2.4 2.4 0 0 1 .2 5Z",
  P: "M.4 8V0H2.8a2.2 2.2 0 0 1 0 4.5H.4",
  Q: "M.2 3A2.4 2.4 0 0 1 4.8 3V5A2.4 2.4 0 0 1 .2 5ZM3.3 6L5 8.2",
  R: "M.4 8V0H2.8a2.1 2.1 0 0 1 0 4.3H.4M2.8 4.3L4.9 8",
  S: "M4.7 1.3C4 0 .5-.4 .5 2C.5 4.4 4.7 3.4 4.7 6C4.7 8.5 1 8.4 .3 6.7",
  T: "M0 0H5M2.5 0V8",
  U: "M.3 0V5.4A2.2 2.2 0 0 0 4.7 5.4V0",
  V: "M0 0L2.5 8L5 0",
  X: "M.2 0L4.8 8M4.8 0L.2 8",
  Y: "M0 0L2.5 4L5 0M2.5 4V8",
  I: "M.8 0H4.2M2.5 0V8M.8 8H4.2",
  c: "M4.5 3.500A2.2 2.4 0 1 0 4.5 6.5",
  e: "M.4 5H4.600A2.2 2.5 0 1 0 4 7",
  f: "M4.3 .4A1.7 1.7 0 0 0 1.9 2V8M.5 3.300H3.9",
  i: "M2.5 3V8M2.5 .4V.5",
  m: "M0 8V2.700M0 4.200A1.3 1.3 0 0 1 2.5 4.200V8M2.5 4.200A1.3 1.3 0 0 1 5 4.200V8",
  p: "M.5 2.700V10M.5 5.200A2.1 2.4 0 1 0 4.7 5.200A2.1 2.4 0 1 0 .5 5.2",
  u: "M.5 2.700V5.800A2 2.1 0 0 0 4.5 5.800V2.700M4.5 2.700V8",
  v: "M.4 2.700L2.5 8L4.6 2.7",
  "=": "M.4 3H4.600M.4 5.600H4.6",
  "+": "M2.5 2V6.4M.3 4.2H4.7",
  "#": "M1.8 .8L1 7.2M4 .8L3.2 7.2M.3 2.8H4.9M0 5.2H4.6",
};

const svg = (body) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
const lines = (color, name) => svg(`<g stroke="${color}" stroke-width="2">${shape(name)}</g>`);

/** `text` in white (or `ink`) on a tile. */
function tile(color, text, ink = "#fff") {
  if (![...text].every((letter) => letter in LETTERS)) throw new Error(`a letter of ${text} is not drawn`);
  const step = 7;
  const scale = text.length > 2 ? 0.8 : text.length > 1 ? 1.08 : 1.35;
  const width = (text.length * step - (step - 5)) * scale;
  const letters = [...text]
    .map((letter, i) => `<path transform="translate(${+(12 - width / 2 + i * step * scale).toFixed(2)} ${+(12 - 4 * scale).toFixed(2)}) scale(${scale})" d="${LETTERS[letter]}"/>`)
    .join("");
  return svg(`<rect x="2" y="2" width="20" height="20" rx="4.5" fill="${color}"/><g stroke="${ink}" stroke-width="${+(2 / scale).toFixed(2)}">${letters}</g>`);
}

/** `letter` in white on a disc (what is a type or can be called) or a square (what holds a value). */
function symbol(form, color, letter) {
  const low = "cemuv".includes(letter) ? 5.35 : letter === "p" ? 6.2 : 4;
  const around = form === "disc" ? `<circle cx="12" cy="12" r="10.5" fill="${color}"/>` : `<rect x="2" y="2" width="20" height="20" rx="4.5" fill="${color}"/>`;
  return svg(`${around}<path stroke="#fff" stroke-width="1.7" transform="translate(${+(12 - 2.5 * 1.4).toFixed(2)} ${+(12 - low * 1.4).toFixed(2)}) scale(1.4)" d="${LETTERS[letter]}"/>`);
}

/** A folder, `mark` on it. */
function folder(color, open, mark) {
  const back = "M4 20a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4a2 2 0 0 1 1.7.9l.8 1.2A2 2 0 0 0 12.2 6H20a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2Z";
  const front = "M5.2 11.4A2 2 0 0 1 7.1 10H22a1.6 1.6 0 0 1 1.5 2.1l-2 6.5A2 2 0 0 1 19.600 20H4a2 2 0 0 1-1.700-1Z";
  const drawn = open ? `<path d="${back}" fill="${color}" fill-opacity=".55"/><path d="${front}" fill="${color}"/>` : `<path d="${back}" fill="${color}"/>`;
  const at = open ? "translate(8.6 10.7) scale(.36)" : "translate(7.500 8.200) scale(.4)";
  return svg(drawn + (mark ? `<g transform="${at}" stroke="#fff" stroke-width="3.2">${shape(mark)}</g>` : ""));
}

const [RED, ORANGE, AMBER, GREEN, TEAL, BLUE, INDIGO, PURPLE, PINK, GRAY] = ["#e5484d", "#e8743b", "#d99a1c", "#3fa35b", "#1f9d94", "#3b82d6", "#5b6ee1", "#9059d8", "#d6509b", "#7d8797"];

// Name: [picture, endings, whole names].
const FILES = {
  file: [lines(GRAY, "file"), "", ""],
  java: [lines(ORANGE, "coffee"), "java jav", ""],
  class: [lines(GRAY, "coffee"), "class jar war ear jmod", ""],
  kotlin: [tile("#8b5cf0", "K"), "kt kts", ""],
  groovy: [tile("#4f8fae", "G"), "groovy gvy", "jenkinsfile"],
  scala: [tile("#d43f3a", "S"), "scala sc sbt", ""],
  clojure: [tile("#5a9e4b", "C"), "clj cljs cljc edn", ""],
  javascript: [tile("#e8c32c", "JS", "#2b2b2b"), "js mjs cjs", ""],
  typescript: [tile("#3178c6", "TS"), "ts mts cts", ""],
  "typescript-types": [tile("#7d8797", "TS"), "d.ts d.mts d.cts", ""],
  react: [lines("#2aa5cf", "atom"), "jsx tsx", ""],
  vue: [tile("#3fae7c", "V"), "vue", ""],
  svelte: [tile("#f0552b", "S"), "svelte", ""],
  html: [lines(ORANGE, "code-xml"), "html htm xhtml ftl jsp hbs ejs", ""],
  css: [tile("#2f7fd1", "#"), "css", ""],
  sass: [tile("#cf649a", "S"), "scss sass", ""],
  less: [tile("#3b5b94", "L"), "less styl", ""],
  python: [tile("#3b7bbf", "PY"), "py pyw pyi", ""],
  rust: [tile("#c0613a", "RS"), "rs", ""],
  go: [tile("#1fa9cf", "GO"), "go", ""],
  c: [tile("#5f7fc4", "C"), "c", ""],
  cpp: [tile("#3e6fc0", "C+"), "cpp cc cxx c++ ino", ""],
  header: [tile("#9a63c9", "H"), "h hpp hh hxx", ""],
  csharp: [tile("#7e4fc1", "C#"), "cs csx", ""],
  fsharp: [tile("#3a95bf", "F#"), "fs fsx fsi", ""],
  php: [tile("#7378b8", "PHP"), "php phtml", ""],
  ruby: [lines(RED, "gem"), "rb erb gemspec rake", "gemfile rakefile"],
  lua: [tile("#3b4fb8", "L"), "lua", ""],
  swift: [tile("#ee6a3a", "S"), "swift", ""],
  dart: [tile("#2b9fd0", "D"), "dart", ""],
  r: [tile("#3a78bd", "R"), "r rmd", ""],
  perl: [tile("#4b6a93", "PL"), "pl pm", ""],
  elixir: [tile("#7a5191", "EX"), "ex exs", ""],
  haskell: [tile("#6b5a93", "HS"), "hs lhs", ""],
  shell: [lines(GREEN, "square-terminal"), "sh bash zsh fish command", ".bashrc .zshrc .profile .bash_profile gradlew mvnw"],
  powershell: [lines(BLUE, "square-terminal"), "ps1 psm1 bat cmd", ""],
  json: [lines(AMBER, "braces"), "json jsonc json5 jsonl ndjson webmanifest", ""],
  yaml: [tile("#c44f58", "Y"), "yml yaml", ""],
  toml: [tile("#9c5a3c", "T"), "toml", ""],
  xml: [lines(TEAL, "code-xml"), "xml xsd xsl xslt wsdl dtd fxml plist csproj", ""],
  settings: [lines(GRAY, "settings"), "properties ini conf cfg config editorconfig", ".editorconfig .npmrc .nvmrc .prettierrc .babelrc"],
  environment: [lines(AMBER, "file-sliders"), "env", ".env .env.local .env.example .env.development .env.production .env.test"],
  markdown: [tile("#5a7690", "MD"), "md markdown mdx", ""],
  text: [lines(GRAY, "file-text"), "txt text rst adoc", ""],
  log: [lines(GRAY, "scroll-text"), "log out", ""],
  readme: [lines(BLUE, "info"), "", "readme readme.md readme.txt readme.zh-cn.md"],
  license: [lines(AMBER, "scale"), "", "license license.md license.txt licence copying notice"],
  history: [lines(PURPLE, "history"), "", "changelog changelog.md changes.md history.md"],
  database: [lines(PINK, "database"), "db sqlite sqlite3 db3 h2.db", ""],
  sql: [tile("#d6509b", "SQL"), "sql ddl dml pks pkb", ""],
  table: [lines(GREEN, "table"), "csv tsv xls xlsx ods parquet", ""],
  graphql: [lines(PINK, "workflow"), "graphql gql graphqls", ""],
  protobuf: [tile("#4f8a8b", "PB"), "proto", ""],
  http: [lines(BLUE, "globe"), "http rest", ""],
  docker: [lines(BLUE, "container"), "dockerfile", "dockerfile containerfile docker-compose.yml docker-compose.yaml compose.yml compose.yaml .dockerignore"],
  kubernetes: [lines(INDIGO, "ship-wheel"), "", "chart.yaml values.yaml kustomization.yaml"],
  terraform: [lines(PURPLE, "layers"), "tf tfvars hcl", ""],
  nginx: [lines(GREEN, "server"), "", "nginx.conf"],
  maven: [tile("#c4493f", "M"), "", "pom.xml settings.xml"],
  gradle: [tile("#2f7a80", "GR"), "gradle gradle.kts", ""],
  cargo: [lines("#c0613a", "package"), "", "cargo.toml"],
  npm: [lines(RED, "package"), "", "package.json"],
  package: [lines(GREEN, "package"), "", "go.mod pyproject.toml requirements.txt composer.json pnpm-workspace.yaml pipfile"],
  lock: [lines(GRAY, "lock"), "lock lockfile", "package-lock.json pnpm-lock.yaml go.sum uv.lock"],
  build: [lines(ORANGE, "hammer"), "mk cmake", "makefile cmakelists.txt build.xml justfile"],
  git: [lines("#e2593b", "git-branch"), "", ".gitignore .gitattributes .gitmodules .gitkeep"],
  ci: [lines(BLUE, "workflow"), "", ".gitlab-ci.yml .travis.yml azure-pipelines.yml"],
  spring: [lines(GREEN, "leaf"), "", "application.yml application.yaml application.properties bootstrap.yml bootstrap.properties"],
  "test-javascript": [lines(AMBER, "flask-conical"), "test.js spec.js test.mjs test.jsx spec.jsx", ""],
  "test-typescript": [lines(BLUE, "flask-conical"), "test.ts spec.ts test.tsx spec.tsx", ""],
  notebook: [lines(ORANGE, "notebook-pen"), "ipynb", ""],
  image: [lines(TEAL, "image"), "png jpg jpeg gif webp bmp ico icns avif tif tiff heic", ""],
  vector: [lines(AMBER, "palette"), "svg ai eps sketch fig", ""],
  audio: [lines(PURPLE, "music"), "mp3 wav ogg flac m4a aac opus", ""],
  video: [lines(PINK, "clapperboard"), "mp4 mov webm mkv avi m4v", ""],
  font: [lines(RED, "type"), "ttf otf woff woff2 eot", ""],
  archive: [lines(AMBER, "file-archive"), "zip tar gz tgz bz2 xz 7z rar zst", ""],
  pdf: [tile("#d93f3f", "PDF"), "pdf", ""],
  document: [lines(BLUE, "book-open"), "doc docx odt rtf epub", ""],
  slides: [lines(ORANGE, "monitor"), "ppt pptx odp key", ""],
  key: [lines(AMBER, "key-round"), "pem crt cer p12 jks keystore pub asc", ""],
  diff: [lines(GREEN, "file-diff"), "diff patch", ""],
  binary: [lines(GRAY, "binary"), "bin exe dll so dylib o a wasm dat", ""],
  diagram: [lines(TEAL, "route"), "mmd mermaid puml plantuml drawio dot", ""],
};

// Name: [color, mark, folders].
const FOLDERS = {
  folder: ["#6f9bd8", null, ""],
  "folder-src": ["#3b82d6", "code-xml", "src source sources java kotlin app"],
  "folder-test": ["#3fa35b", "flask-conical", "test tests __tests__ spec e2e"],
  "folder-resources": ["#d99a1c", "layers", "resources res assets static public"],
  "folder-build": ["#a8845f", "hammer", "target build dist out bin obj"],
  "folder-packages": ["#8a94a3", "package", "node_modules vendor packages lib libs .venv venv"],
  "folder-docs": ["#5b8fb0", "book-open", "docs doc documentation"],
  "folder-config": ["#7d8797", "settings", "config configs conf settings .idea .config"],
  "folder-git": ["#e2593b", "git-branch", ".git .github .gitlab"],
  "folder-images": ["#1f9d94", "image", "images image img icons pictures media"],
  "folder-scripts": ["#5a9e4b", "square-terminal", "scripts script tools"],
  "folder-database": ["#d6509b", "database", "db database migrations migration sql"],
  "folder-components": ["#9059d8", "component", "components widgets views pages"],
  "folder-plugins": ["#9059d8", "puzzle", "plugins plugin extensions modules"],
  "folder-agent": ["#e8743b", "bot", ".claude .codex .agents"],
  "folder-web": ["#1fa9cf", "globe", "web www frontend client webapp"],
  "folder-server": ["#5b6ee1", "server", "server backend api service services"],
  "folder-languages": ["#cf649a", "languages", "locales locale i18n lang translations"],
};

// Kinds of symbols: picture. The colors stand out on light and dark alike.
const SYMBOLS = {
  class: symbol("disc", BLUE, "C"),
  struct: symbol("disc", INDIGO, "S"),
  interface: symbol("disc", GREEN, "I"),
  enum: symbol("disc", ORANGE, "E"),
  record: symbol("disc", TEAL, "R"),
  annotation: svg(`<circle cx="12" cy="12" r="10.5" fill="#a8845f"/><g transform="translate(4.8 4.8) scale(.6)" stroke="#fff" stroke-width="2.6">${shape("at-sign")}</g>`),
  typeParameter: symbol("disc", GRAY, "T"),
  method: symbol("disc", PINK, "m"),
  function: symbol("disc", PURPLE, "f"),
  constructor: symbol("disc", RED, "c"),
  initializer: symbol("disc", RED, "i"),
  field: symbol("square", AMBER, "f"),
  property: symbol("square", BLUE, "p"),
  key: symbol("square", BLUE, "p"),
  variable: symbol("square", TEAL, "v"),
  constant: symbol("square", ORANGE, "c"),
  enumMember: symbol("square", ORANGE, "e"),
  value: symbol("square", GREEN, "="),
  unit: symbol("square", GRAY, "u"),
  operator: symbol("square", GRAY, "+"),
  module: lines(AMBER, "package"),
  namespace: lines(AMBER, "package"),
  package: lines(AMBER, "package"),
  keyword: lines(PURPLE, "code"),
  text: lines(GRAY, "text"),
  snippet: lines(ORANGE, "square-dashed-bottom-code"),
  element: lines(BLUE, "code-xml"),
  event: lines(AMBER, "zap"),
  color: lines(PINK, "palette"),
  reference: lines(GRAY, "link"),
};

const icons = join(here, "icons");
rmSync(icons, { recursive: true, force: true });
mkdirSync(icons);
const set = { icons: "icons", file: "file", folder: "folder", folderOpen: "folder-open", names: {}, extensions: {}, folders: {}, symbols: {} };
const put = (to, key, icon) => {
  if (key in to) throw new Error(`${key} is both ${to[key]} and ${icon}`);
  to[key] = icon;
};
for (const [icon, [picture, endings, names]] of Object.entries(FILES)) {
  writeFileSync(join(icons, `${icon}.svg`), picture);
  for (const ending of endings.split(" ").filter(Boolean)) put(set.extensions, ending, icon);
  for (const name of names.split(" ").filter(Boolean)) put(set.names, name, icon);
}
for (const [icon, [color, mark, names]] of Object.entries(FOLDERS)) {
  writeFileSync(join(icons, `${icon}.svg`), folder(color, false, mark));
  writeFileSync(join(icons, `${icon}-open.svg`), folder(color, true, mark));
  for (const name of names.split(" ").filter(Boolean)) put(set.folders, name, icon);
}
for (const [kind, picture] of Object.entries(SYMBOLS)) {
  const same = Object.keys(SYMBOLS).find((other) => SYMBOLS[other] === picture);
  const icon = `symbol-${same.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)}`;
  writeFileSync(join(icons, `${icon}.svg`), picture);
  set.symbols[kind] = icon;
}
writeFileSync(join(here, "icons.json"), `${JSON.stringify(set, null, 2)}\n`);
console.info(`${readdirSync(icons).length} icons`);
