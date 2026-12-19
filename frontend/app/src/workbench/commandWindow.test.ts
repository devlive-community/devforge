import assert from "node:assert/strict";
import { test } from "node:test";

import { toolWindowOf } from "./commandWindow.ts";

const windows = [
  { id: "org.devlive.devforge.git.commit", plugin: "org.devlive.devforge.git" },
  { id: "org.devlive.devforge.git.log", plugin: "org.devlive.devforge.git" },
  { id: "org.devlive.devforge.maven.goals", plugin: "org.devlive.devforge.maven" },
];

test("a command names the tool window of its plugin it starts with", () => {
  assert.equal(toolWindowOf("org.devlive.devforge.git", "org.devlive.devforge.git.log.showHistory", windows), "org.devlive.devforge.git.log");
  assert.equal(toolWindowOf("org.devlive.devforge.git", "org.devlive.devforge.git.refresh", windows), null);
  // Another plugin's window is never opened.
  assert.equal(toolWindowOf("org.devlive.devforge.git", "org.devlive.devforge.maven.goals.run", windows), null);
});
