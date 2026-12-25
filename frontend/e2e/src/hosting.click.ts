// The issues of a project on a GitLab of one's own, played by a local server: those assigned to
// the user, one read and commented on, a branch made for it, and a commit that names it.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import { open } from "./app.ts";

const issue = (iid: number, title: string, more = {}) => ({
  iid,
  title,
  state: "opened",
  author: { username: "ann" },
  assignees: [],
  labels: ["bug"],
  web_url: `http://127.0.0.1/issues/${iid}`,
  created_at: "2026-12-01T10:00:00Z",
  updated_at: "2026-12-02T10:00:00Z",
  description: `What happens in ${iid}`,
  ...more,
});

test("an issue is read, started on a branch and named by a commit", async () => {
  const asked: string[] = [];
  const server = createServer((request, response) => {
    let sent = "";
    request.on("data", (part) => (sent += part));
    request.on("end", () => {
      const url = request.url ?? "";
      asked.push(`${request.method} ${url}`);
      const mine = issue(12, "Crash on start", { assignees: [{ username: "me" }] });
      const answers: [string, unknown][] = [
        ["/user", { username: "me" }],
        ["/issues/12/notes", request.method === "POST" ? { author: { username: "me" }, body: (JSON.parse(sent || "{}") as { body?: string }).body, created_at: "2026-12-03T10:00:00Z" } : []],
        ["/issues/12", mine],
        ["/issues?", url.includes("assignee_username=me") ? [mine] : [mine, issue(13, "Add colors")]],
      ];
      const found = answers.find(([part]) => url.includes(part));
      response.writeHead(found ? 200 : 404, { "Content-Type": "application/json" });
      response.end(JSON.stringify(found ? found[1] : {}));
    });
  });
  await new Promise<void>((ready) => server.listen(0, "127.0.0.1", ready));
  const address = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const app = await open({ "notes.txt": "one\n" }, { git: true, settings: { "vcs-hosting.gitlabUrl": address } });
  const { page } = app;
  const patient = { timeout: 30_000 };
  const git = (...args: string[]) => execFileSync("git", args, { cwd: app.project, encoding: "utf8" }).trim();
  try {
    git("config", "user.name", "Click Test");
    git("config", "user.email", "click@example.com");
    git("config", "commit.gpgsign", "false");
    git("remote", "add", "origin", `${address}/team/app.git`);
    await page.getByRole("button", { name: "Issues", exact: true }).first().click();
    const list = page.getByRole("listbox", { name: "Issues" });
    await list.getByText("Add colors").waitFor(patient);

    // Signed in, only one's own.
    await page.getByRole("button", { name: "Sign in to 127.0.0.1" }).click();
    await page.getByRole("textbox", { name: "Access token" }).fill("test-token");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await page.getByRole("checkbox", { name: "Assigned to me" }).waitFor(patient);
    await list.getByText("Add colors").waitFor({ state: "detached" });
    await list.getByText("Crash on start").click(patient);
    await page.getByText("What happens in 12").waitFor(patient);

    await page.getByRole("tab", { name: "Conversation (0)" }).click();
    await page.getByRole("textbox", { name: "Leave a comment" }).fill("Looking at it");
    await page.getByRole("button", { name: "Comment", exact: true }).click();
    await page.getByRole("tab", { name: "Conversation (1)" }).waitFor(patient);

    await page.getByRole("button", { name: "Start a branch…" }).click();
    await page.getByRole("button", { name: "Create and switch" }).click();
    await page.getByRole("button", { name: "Switch to issue/12-crash-on-start" }).waitFor(patient);
    assert.equal(git("branch", "--show-current"), "issue/12-crash-on-start");

    writeFileSync(join(app.project, "notes.txt"), "two\n");
    await page.getByRole("button", { name: "Commit", exact: true }).first().click();
    await page.getByRole("checkbox", { name: "Name #12 in the message" }).waitFor(patient);
    await page.getByRole("textbox", { name: "Commit message" }).fill("Do not crash");
    await page.getByRole("button", { name: "Commit", exact: true }).last().click();
    await page.getByText(/Committed/).first().waitFor(patient);
    assert.equal(git("log", "-1", "--format=%B"), "Do not crash\n\nRefs: #12");
    assert.ok(asked.some((line) => line.startsWith("POST") && line.endsWith("/issues/12/notes")));
  } finally {
    await app.close();
    server.close();
  }
});
