// A project is put on a GitLab of one's own, played by a local server, and a long list of merge
// requests is read page by page.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { dirname, join } from "node:path";
import { test } from "node:test";

import { choose, open, toolWindow } from "./app.ts";

const request = (iid: number) => ({
  iid,
  title: `Change ${iid}`,
  state: "opened",
  author: { username: "ann" },
  source_branch: `change-${iid}`,
  target_branch: "main",
  sha: `c${iid}`,
  web_url: `http://127.0.0.1/${iid}`,
  created_at: "2026-12-03T10:00:00Z",
  updated_at: "2026-12-03T10:00:00Z",
  description: "",
});

test("a project is published for a group, and its long list is read on", async () => {
  const made: Record<string, unknown>[] = [];
  let taken = true;
  let address = "";
  const answer = (method: string, url: string, body: Record<string, unknown>): [number, unknown] => {
    if (url.includes("/groups?")) return [200, [{ id: 7, full_path: "team" }]];
    if (url.includes("/user")) return [200, { username: "me" }];
    if (method === "POST" && url.endsWith("/projects")) {
      if (taken) return [400, { message: { name: ["has already been taken"] } }];
      made.push(body);
      return [201, { web_url: `${address}/team/${String(body.path)}`, http_url_to_repo: `${address}/team/${String(body.path)}.git` }];
    }
    if (url.includes("/merge_requests?")) {
      if (url.includes("page=2")) return [200, [request(50), request(51)]];
      return [200, Array.from({ length: 50 }, (_, i) => request(i + 1))];
    }
    return [404, {}];
  };
  const server = createServer((asked, response) => {
    let text = "";
    asked.on("data", (part) => (text += part));
    asked.on("end", () => {
      const [status, body] = answer(asked.method ?? "GET", asked.url ?? "", JSON.parse(text || "{}") as Record<string, unknown>);
      response.writeHead(status, { "Content-Type": "application/json" });
      response.end(JSON.stringify(body));
    });
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const app = await open({ "a.txt": "one\n" }, { git: true, settings: { "vcs-hosting.gitlabUrl": address } });
  const { page } = app;
  const patient = { timeout: 30_000 };
  const git = (...args: string[]) => execFileSync("git", args, { cwd: app.project, encoding: "utf8" }).trim();
  try {
    // Signed in where a remote names the server.
    git("remote", "add", "origin", `${address}/me/other.git`);
    await toolWindow(page, "Pull Requests");
    await page.getByRole("button", { name: "Sign in to 127.0.0.1" }).click(patient);
    await page.getByRole("textbox", { name: "Access token" }).fill("test-token");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await page.getByRole("button", { name: "Sign out of 127.0.0.1" }).waitFor(patient);
    await choose(page, "VCS", "Publish Project…");
    await page.getByText("Every repository of the project is on GitHub, GitLab or Gitee already").waitFor(patient);

    git("remote", "remove", "origin");
    // What is pushed to the server goes to a folder here.
    const served = join(dirname(app.project), "served.git");
    execFileSync("git", ["init", "-q", "--bare", served]);
    git("config", `url.${served}.pushInsteadOf`, `${address}/team/nice-app.git`);
    await choose(page, "VCS", "Publish Project…");
    const dialog = page.getByRole("dialog", { name: "Publish project" });
    await dialog.waitFor(patient);
    assert.equal(await dialog.getByRole("textbox", { name: "Name" }).inputValue(), "demo");
    assert.ok(await dialog.getByRole("checkbox").isChecked());
    await dialog.getByRole("textbox", { name: "Name" }).fill("nice app");
    await dialog.getByRole("button", { name: "Publish", exact: true }).click();
    await dialog.getByText("“nice app” cannot be a name").waitFor(patient);
    await dialog.getByRole("textbox", { name: "Name" }).fill("nice-app");
    await dialog.getByRole("combobox", { name: "Owner" }).click();
    await page.getByRole("option", { name: "team" }).click();
    await dialog.getByRole("button", { name: "Publish", exact: true }).click();
    await dialog.getByText("has already been taken").waitFor(patient);
    assert.equal(git("remote"), "");
    taken = false;
    await dialog.getByRole("button", { name: "Publish", exact: true }).click();
    const done = page.getByRole("dialog", { name: "Project published" });
    await done.getByText(/was pushed to the remote origin/).waitFor(patient);
    assert.deepEqual([made[0]?.namespace_id, made[0]?.visibility], [7, "private"]);
    const branch = git("branch", "--show-current");
    assert.equal(execFileSync("git", ["rev-parse", branch], { cwd: served, encoding: "utf8" }).trim(), git("rev-parse", "HEAD"));
    await done.getByRole("button", { name: "Close" }).last().click();

    // The window shows it at once.
    const list = page.getByRole("listbox", { name: "Pull Requests" });
    await list.getByText("Change 50", { exact: true }).waitFor(patient);
    assert.equal(await list.getByRole("option").count(), 50);
    await list.getByRole("button", { name: "Show more" }).click();
    await list.getByText("Change 51", { exact: true }).waitFor(patient);
    assert.equal(await list.getByRole("option").count(), 51);
    await list.getByRole("button", { name: "Show more" }).waitFor({ state: "detached" });
  } finally {
    await app.close();
    server.close();
  }
});
