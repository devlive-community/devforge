// Sound and video files: played in a tab, with a message for those that cannot be.
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";

import type { Page } from "playwright-core";

import { open } from "./app.ts";

const patient = { timeout: 20_000 };

/** Two seconds of a tone, as a .wav file. */
function tone(): Buffer {
  const rate = 8000;
  const data = Buffer.from(Array.from({ length: rate * 2 }, (_, i) => 128 + Math.round(60 * Math.sin(i / 3))));
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + data.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate, 28);
  head.writeUInt16LE(1, 32);
  head.writeUInt16LE(8, 34);
  head.write("data", 36);
  head.writeUInt32LE(data.length, 40);
  return Buffer.concat([head, data]);
}

/** A second of a green picture, recorded by the browser. */
async function film(page: Page): Promise<Buffer> {
  const bytes = await page.evaluate(async () => {
    const canvas = Object.assign(document.createElement("canvas"), { width: 320, height: 180 });
    const line = canvas.getContext("2d");
    const recorder = new MediaRecorder(canvas.captureStream(20), { mimeType: "video/webm" });
    const parts: Blob[] = [];
    recorder.ondataavailable = ({ data }) => parts.push(data);
    const done = new Promise((resolve) => (recorder.onstop = resolve));
    recorder.start();
    for (let i = 0; i < 20 && line; i += 1) {
      line.fillStyle = i % 2 ? "#0a0" : "#0b0";
      line.fillRect(0, 0, 320, 180);
      await new Promise((next) => setTimeout(next, 50));
    }
    recorder.stop();
    await done;
    return [...new Uint8Array(await new Blob(parts).arrayBuffer())];
  });
  return Buffer.from(bytes);
}

test("sound and video are played, and what cannot be is told", async () => {
  const app = await open({ "a.txt": "one\n" });
  const { page, project } = app;
  try {
    writeFileSync(join(project, "tone.wav"), tone());
    writeFileSync(join(project, "film.webm"), await film(page));
    writeFileSync(join(project, "broken.mp3"), "nothing to hear");
    await page.getByRole("treeitem", { name: "tone.wav" }).dblclick(patient);
    await page.getByText("0:02 · 16 KB").waitFor(patient);
    const sound = page.locator("audio");
    await sound.evaluate((one: HTMLAudioElement) => { one.muted = true; return one.play(); });
    await page.waitForFunction(() => (document.querySelector("audio")?.currentTime ?? 0) > 0.2);

    await page.getByRole("treeitem", { name: "film.webm" }).dblclick();
    await page.getByText("320 × 180").waitFor(patient);
    await page.getByRole("combobox", { name: "Speed" }).click();
    await page.getByRole("option", { name: "2×" }).click();
    assert.equal(await page.locator("video").evaluate((one: HTMLVideoElement) => one.playbackRate), 2);
    await page.getByRole("button", { name: "Give this picture to the Agent" }).click();
    await page.getByRole("region", { name: "AI Agent" }).locator("img[src^='data:image']").first().waitFor(patient);

    await page.getByRole("treeitem", { name: "broken.mp3" }).dblclick();
    await page.getByText("This file cannot be played").waitFor(patient);
  } finally {
    await app.close();
  }
});
