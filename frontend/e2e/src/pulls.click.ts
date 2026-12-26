// Reviewing a merge request on a GitLab of one's own, played by a local server: a line commented
// on, a comment answered, the request approved and merged, and a refusal told as it is.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { test } from "node:test";

import { open, toolWindow } from "./app.ts";

const at = "2026-12-03T10:00:00Z";
const note = (username: string, body: string, more = {}) => ({ author: { username }, body, created_at: at, ...more });

test("a change is commented on, approved and merged", async () => {
  const sent: { what: string; body: Record<string, unknown> }[] = [];
  let merged = false;
  let refuse = true;
  const threads = [{ id: "d1", notes: [note("ann", "Is this right?", { position: { new_path: "a.txt", old_path: "a.txt", new_line: 2, old_line: null } })] }];
  const answer = (method: string, url: string, body: Record<string, unknown>): [number, unknown] => {
    if (url.includes("/user")) return [200, { username: "me" }];
    if (method !== "GET") {
      sent.push({ what: `${method} ${url.split("/merge_requests/5")[1]}`, body });
      if (url.endsWith("/discussions/d1/notes")) return [201, note("me", String(body.body))];
      if (url.endsWith("/discussions")) return [201, { id: "d2", notes: [note("me", String(body.body), { position: body.position })] }];
      if (url.endsWith("/approve")) return [201, {}];
      if (url.endsWith("/merge")) {
        if (refuse) return [405, { message: "The pipeline still runs" }];
        merged = true;
        return [200, {}];
      }
    }
    if (url.includes("/discussions")) return [200, threads];
    if (url.includes("/approvals")) return [200, { approved_by: sent.some(({ what }) => what === "POST /approve") ? [{ user: { username: "me" } }] : [] }];
    if (url.includes("/notes")) return [200, []];
    if (url.includes("/diffs")) return [200, [{ new_path: "a.txt", old_path: "a.txt", diff: "@@ -1,2 +1,2 @@\n one\n-two\n+zwei\n" }]];
    const request = {
      iid: 5,
      title: "Speak German",
      state: merged ? "merged" : "opened",
      author: { username: "ann" },
      source_branch: "german",
      target_branch: "main",
      web_url: "http://127.0.0.1/5",
      created_at: at,
      updated_at: at,
      description: "Words",
      diff_refs: { base_sha: "b0", start_sha: "s0", head_sha: "h0" },
    };
    if (url.includes("/merge_requests/5")) return [200, request];
    if (url.includes("/merge_requests?")) return [200, merged ? [] : [request]];
    return [404, {}];
  };
  const server = createServer((request, response) => {
    let text = "";
    request.on("data", (part) => (text += part));
    request.on("end", () => {
      const [status, body] = answer(request.method ?? "GET", request.url ?? "", JSON.parse(text || "{}") as Record<string, unknown>);
      response.writeHead(status, { "Content-Type": "application/json" });
      response.end(JSON.stringify(body));
    });
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  const address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const app = await open({ "a.txt": "one\n" }, { git: true, settings: { "vcs-hosting.gitlabUrl": address } });
  const { page } = app;
  const patient = { timeout: 30_000 };
  try {
    execFileSync("git", ["remote", "add", "origin", `${address}/team/app.git`], { cwd: app.project });
    await toolWindow(page, "Pull Requests");
    await page.getByRole("listbox", { name: "Pull Requests" }).getByText("Speak German").click(patient);
    assert.ok(await page.getByRole("button", { name: "Merge…" }).isDisabled());
    await page.getByRole("button", { name: "Sign in to 127.0.0.1" }).click();
    await page.getByRole("textbox", { name: "Access token" }).fill("test-token");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await page.getByRole("button", { name: "Sign out of 127.0.0.1" }).waitFor(patient);
    await page.getByRole("listbox", { name: "Pull Requests" }).getByText("Speak German").click(patient);

    await page.getByRole("tab", { name: "1 file" }).waitFor();
    await page.getByRole("button", { name: "View changes…" }).click();
    await page.getByRole("button", { name: /a\.txt.*1 thread/ }).click(patient);
    const threadsShown = page.getByRole("group", { name: "Comments on a line" });
    await threadsShown.getByText("Is this right?").waitFor();
    await threadsShown.getByRole("button", { name: "Reply" }).click();
    await page.getByRole("textbox", { name: /^Reply/ }).fill("It is");
    await threadsShown.getByRole("button", { name: "Reply" }).click();
    await threadsShown.getByText("It is", { exact: true }).waitFor(patient);

    await page.getByRole("button", { name: "Comment on line 1" }).click();
    await page.getByRole("textbox", { name: /^Comment on line 1/ }).fill("Keep this");
    await page.getByRole("button", { name: "Comment", exact: true }).click();
    await threadsShown.getByText("Keep this").waitFor(patient);
    const position = sent.find(({ what }) => what === "POST /discussions")?.body.position as Record<string, unknown>;
    assert.deepEqual([position.old_line, position.new_line, position.head_sha], [1, 1, "h0"]);

    await page.getByRole("dialog").getByRole("button", { name: "Close" }).click();
    await page.getByRole("button", { name: "Review…" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Send" }).click();
    await page.getByText("me approved").waitFor(patient);
    assert.deepEqual(sent.find(({ what }) => what === "POST /approve")?.body, { sha: "h0" });

    await page.getByRole("button", { name: "Merge…" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("button", { name: "Merge", exact: true }).click();
    await dialog.getByText("The pipeline still runs").waitFor(patient);
    refuse = false;
    await dialog.getByRole("button", { name: "Merge", exact: true }).click();
    await page.getByText("Merged into main").waitFor(patient);
    await page.getByText("Merged", { exact: true }).first().waitFor(patient);
    assert.deepEqual(sent.at(-1)?.body, { squash: false, sha: "h0" });
  } finally {
    await app.close();
    server.close();
  }
});
