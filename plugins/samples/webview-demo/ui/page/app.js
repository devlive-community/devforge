// The page talks to the host through postMessage only (see the bridge in @devforge/plugin-ui).

const CHANNEL = "devforge";
const data = [
  ["shop-api", 42],
  ["shop-web", 67],
  ["billing", 23],
  ["reports", 51],
];

let next = 1;
const waiting = new Map();

/** Asks the host to run one of this plugin's commands. */
function run(command, args) {
  const id = next++;
  window.parent.postMessage({ channel: CHANNEL, kind: "run", id, command, args }, "*");
  return new Promise((resolve, reject) => waiting.set(id, { resolve, reject }));
}

window.addEventListener("message", (event) => {
  if (event.source !== window.parent) return;
  const message = event.data;
  if (!message || message.channel !== CHANNEL) return;
  if (message.kind === "theme") {
    for (const [name, value] of Object.entries(message.variables)) {
      document.documentElement.style.setProperty(name, value);
    }
  } else if (message.kind === "locale") {
    document.documentElement.lang = message.locale;
  } else if (message.kind === "result") {
    const call = waiting.get(message.id);
    waiting.delete(message.id);
    if (message.ok) call?.resolve(message.value);
    else call?.reject(message.error);
  }
});

function draw() {
  const svg = document.getElementById("chart");
  const width = svg.clientWidth || 400;
  const height = 160;
  const max = Math.max(...data.map(([, value]) => value));
  const slot = width / data.length;
  const ns = "http://www.w3.org/2000/svg";
  svg.replaceChildren();
  data.forEach(([name, value], index) => {
    const bar = document.createElementNS(ns, "rect");
    const barHeight = ((height - 24) * value) / max;
    bar.setAttribute("class", "bar");
    bar.setAttribute("x", String(index * slot + slot * 0.2));
    bar.setAttribute("y", String(height - 20 - barHeight));
    bar.setAttribute("width", String(slot * 0.6));
    bar.setAttribute("height", String(barHeight));
    bar.setAttribute("rx", "3");
    const label = document.createElementNS(ns, "text");
    label.setAttribute("class", "label");
    label.setAttribute("x", String(index * slot + slot / 2));
    label.setAttribute("y", String(height - 4));
    label.setAttribute("text-anchor", "middle");
    label.textContent = `${name} ${value}s`;
    svg.append(bar, label);
  });
}

document.getElementById("run").addEventListener("click", async () => {
  const status = document.getElementById("status");
  try {
    await run("webview-demo.refresh");
    status.textContent = "Done.";
  } catch (error) {
    // No plugin code implements the command in this sample, so the host says why.
    status.textContent = `The host answered: ${error?.code ?? "unknown"}`;
  }
});

window.addEventListener("resize", draw);
draw();
window.parent.postMessage({ channel: CHANNEL, kind: "ready" }, "*");
