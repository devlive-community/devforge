// The agent drags, uploads, and stays signed in on a page this computer serves.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { test } from "node:test";

import { open } from "./app.ts";
import { model, settings } from "./model.ts";

const PAGE = `<body style="margin:20px">
  <button id="in">Sign in</button>
  <div id="card" style="width:90px;height:40px;background:#acf" tabindex="0" role="button">Card</div>
  <div id="note" draggable="true" role="button" style="width:90px;height:40px;background:#fca">Note</div>
  <div id="done" role="button" style="margin:60px 0 0 300px;width:200px;height:120px;background:#dfd">Finished</div>
  <label>Picture <input type="file" id="file" style="display:none"></label>
  <script>
    const say = (text) => fetch("/said", { method: "POST", body: text });
    const inside = (at) => document.elementFromPoint(at.clientX, at.clientY) === done;
    say("opened " + (localStorage.getItem("user") ?? "nobody"));
    document.getElementById("in").onclick = async () => { localStorage.setItem("user", "Ada"); await fetch("/login"); say("signed in"); };
    let held = false;
    card.onmousedown = () => (held = true);
    addEventListener("mouseup", (at) => { if (held && inside(at)) say("card moved"); held = false; });
    note.ondragstart = (event) => event.dataTransfer.setData("text/plain", "the note");
    done.ondragover = (event) => event.preventDefault();
    done.ondrop = (event) => { event.preventDefault(); say("dropped " + event.dataTransfer.getData("text/plain")); };
    file.onchange = async () => say("got " + file.files[0].name + " " + (await file.files[0].text()).trim());
  </script>`;

test("the agent drags, uploads and stays signed in", async () => {
  const said: string[] = [];
  const site = createServer((request, response) => {
    if (request.url === "/said") {
      request.on("data", (part: Buffer) => said.push(part.toString()));
      request.on("end", () => response.end("ok"));
      return;
    }
    if (request.url === "/login") response.setHeader("set-cookie", "sid=7; HttpOnly; Path=/");
    if (request.url === "/") {
      said.push(`cookie ${request.headers.cookie ?? "none"}`);
      response.setHeader("content-type", "text/html");
    }
    response.end(request.url === "/" ? PAGE : "ok");
  });
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
  const address = `http://127.0.0.1:${(site.address() as AddressInfo).port}/`;
  const rounds = [
    {
      keepSignedIn: true,
      steps: [
        { action: "click", target: "Sign in" },
        { action: "drag", target: "Card", text: "Finished" },
        { action: "drag", target: "Note", text: "Finished" },
        { action: "upload", target: "Picture", text: "a.txt" },
      ],
    },
    { keepSignedIn: true },
    {},
  ];
  const told: string[] = [];
  const { server, url } = await model((request) => {
    const results = request.messages.filter((message) => message.role === "tool");
    if (results.length > told.length) told.push(JSON.stringify(results.at(-1)));
    const round = rounds[results.length];
    if (!round) return { delta: { role: "assistant", content: "It works." }, finish: "stop" };
    const call = { name: "view_page", arguments: JSON.stringify({ url: address, waitSeconds: 2, ...round }) };
    return { delta: { role: "assistant", tool_calls: [{ index: 0, id: `v${results.length}`, type: "function", function: call }] }, finish: "tool_calls" };
  });
  const app = await open({ "a.txt": "hello\n" }, { settings: settings(url) });
  const { page } = app;
  try {
    await page.getByRole("button", { name: "AI Agent", exact: true }).click();
    const window = page.getByRole("region", { name: "AI Agent", exact: true });
    const box = window.getByRole("textbox", { name: "Task" });
    await box.fill("Does the board work?");
    await box.press("Enter");
    for (let i = 0; i < rounds.length; i++) {
      await window.getByRole("button", { name: "Approve", exact: true }).click({ timeout: 60_000 });
      await window.getByRole("img", { name: "What the agent saw" }).nth(i).waitFor({ timeout: 60_000 });
    }
    await window.getByText("It works.").waitFor({ timeout: 60_000 });
    const expected = [
      ...["cookie none", "opened nobody", "signed in", "card moved", "dropped the note", "got a.txt hello"],
      ...["cookie sid=7", "opened Ada", "cookie none", "opened nobody"],
    ];
    assert.deepEqual(said, expected, told[0]);
  } finally {
    await app.close();
    server.close();
    site.closeAllConnections();
    site.close();
  }
});
