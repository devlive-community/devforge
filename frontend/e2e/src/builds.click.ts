// The builds of a project on a GitLab of one's own, played by a local server: a failed one with
// its jobs and log, its failed job run again, the running build stopped, and the same build as a
// merge request's checks.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { test } from "node:test";

import { open, toolWindow } from "./app.ts";

test("a failed build shows its log, runs again and is stopped", async () => {
  const asked: string[] = [];
  let state = "failed";
  const server = createServer((request, response) => {
    const url = request.url ?? "";
    asked.push(`${request.method} ${url}`);
    if (request.method === "POST") state = url.endsWith("/retry") ? "running" : "canceled";
    const pipeline = { id: 47, iid: 12, name: "Nightly checks", ref: "main", sha: "a91957a8", source: "push", status: state, web_url: "http://127.0.0.1/p/47", created_at: "2026-12-28T08:00:00Z", updated_at: "2026-12-28T08:05:00Z" };
    const job = (id: number, name: string, status: string) => ({ id, name, stage: "test", status, started_at: "2026-12-28T08:00:00Z", finished_at: "2026-12-28T08:02:05Z", web_url: "" });
    const json = (value: unknown) => {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify(value));
    };
    const merge = { iid: 5, title: "Count better", state: "opened", source_branch: "topic", target_branch: "main", sha: "a91957a8", author: { username: "bo" }, description: "", web_url: "", updated_at: "2026-12-28T08:05:00Z" };
    if (/merge_requests\/5$/.test(url)) json(merge);
    else if (url.includes("/merge_requests/5/")) json([]);
    else if (url.includes("/merge_requests?")) json([merge]);
    else if (url.includes("/user")) json({ username: "me" });
    else if (url.includes("/jobs/72/trace")) {
      response.writeHead(200, { "Content-Type": "text/plain" });
      response.end("section_start:1:step_script\r\u001b[0K\u001b[36;1mExecuting the script\u001b[0;m\nassertion failed: left == right at /builds/team/app/notes.txt:2:4\n\u001b[31;1mERROR: Job failed: exit code 101\u001b[0;m\n");
    } else if (url.includes("/jobs/71/trace")) response.end("all well\n");
    else if (url.includes("/pipelines/47/jobs")) json([job(72, "unit tests", state), job(71, "lint", "success")]);
    else if (url.includes("/pipelines/47")) json(pipeline);
    else if (url.includes("/pipelines?")) json(url.includes("ref=") && !url.includes("ref=main") ? [] : [pipeline]);
    else {
      response.writeHead(404, { "Content-Type": "application/json" });
      response.end("{}");
    }
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  const address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const app = await open({ "notes.txt": "one\ntwo\n" }, { git: true, settings: { "vcs-hosting.gitlabUrl": address } });
  const { page } = app;
  const patient = { timeout: 30_000 };
  const git = (...args: string[]) => execFileSync("git", args, { cwd: app.project, encoding: "utf8" }).trim();
  try {
    git("checkout", "-q", "-B", "topic");
    git("remote", "add", "origin", `${address}/team/app.git`);
    await toolWindow(page, "CI Builds");
    await page.getByText("Nothing has been built for this branch").waitFor(patient);
    await page.getByRole("checkbox", { name: "Only topic" }).click();

    const list = page.getByRole("listbox", { name: "CI Builds" });
    await list.getByText("Nightly checks").waitFor(patient);
    // The failed job is the one shown, though the other ran first.
    const log = page.getByRole("log", { name: "Log of unit tests" });
    await log.getByText("ERROR: Job failed: exit code 101", { exact: true }).waitFor(patient);
    await log.getByText("Executing the script", { exact: true }).waitFor();
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, "builds.png") });
    // The path is the building machine's; the project's own file opens.
    await log.getByRole("button", { name: "/builds/team/app/notes.txt:2:4" }).click();
    await page.getByRole("tab", { name: /notes\.txt/ }).waitFor();
    await page.getByRole("listbox", { name: "Jobs" }).getByText("lint").click();
    await page.getByRole("log", { name: "Log of lint" }).getByText("all well").waitFor(patient);
    assert.equal(await page.getByRole("button", { name: "Run failed jobs again" }).count(), 0, "only for users who have signed in");

    await page.getByRole("button", { name: "Sign in to 127.0.0.1" }).click();
    await page.getByRole("textbox", { name: "Access token" }).fill("test-token");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await page.getByRole("button", { name: "Run failed jobs again" }).click(patient);
    await page.getByRole("button", { name: "Stop", exact: true }).last().click(patient);
    await list.getByRole("img", { name: "Cancelled" }).waitFor(patient);

    state = "failed";
    await toolWindow(page, "Pull Requests");
    const request = page.getByRole("listbox", { name: "Pull Requests" }).getByRole("option").filter({ hasText: "Count better" });
    await request.getByRole("img", { name: "Failed" }).waitFor(patient);
    await request.click();
    await page.getByRole("tab", { name: "Checks" }).click(patient);
    await page.getByRole("log", { name: "Log of unit tests" }).getByText("ERROR: Job failed: exit code 101", { exact: true }).waitFor(patient);
    if (process.env.CLICK_SHOTS) await page.screenshot({ path: join(process.env.CLICK_SHOTS, "checks.png") });
    assert.ok(asked.some((line) => line.includes("/pipelines?per_page=100&sha=a91957a8")));
    assert.ok(asked.some((line) => line === "POST /api/v4/projects/team%2Fapp/pipelines/47/retry"));
    assert.ok(asked.some((line) => line === "POST /api/v4/projects/team%2Fapp/pipelines/47/cancel"));
  } finally {
    await app.close();
    server.close();
  }
});
