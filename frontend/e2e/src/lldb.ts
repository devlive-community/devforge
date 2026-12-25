// A stand-in for LLDB's adapter, for computers that do not let programs be debugged: it runs the
// program it is asked to launch, and tells what that writes.
import { chmodSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ADAPTER = `#!${process.execPath}
const { spawn } = require("node:child_process");
let held = Buffer.alloc(0);
let seq = 0;
const send = (message) => {
  const body = JSON.stringify({ seq: ++seq, ...message });
  process.stdout.write("Content-Length: " + Buffer.byteLength(body) + "\\r\\n\\r\\n" + body);
};
const event = (name, body = {}) => send({ type: "event", event: name, body });
let launch;
process.stdin.on("end", () => process.exit(0));
process.stdin.on("data", (part) => {
  held = Buffer.concat([held, part]);
  for (;;) {
    const end = held.indexOf("\\r\\n\\r\\n");
    if (end < 0) return;
    const length = Number(/Content-Length: (\\d+)/i.exec(held.subarray(0, end).toString())[1]);
    if (held.length < end + 4 + length) return;
    const request = JSON.parse(held.subarray(end + 4, end + 4 + length).toString());
    held = held.subarray(end + 4 + length);
    const body = request.command === "initialize" ? { supportsConfigurationDoneRequest: true } : request.command === "threads" ? { threads: [] } : {};
    send({ type: "response", request_seq: request.seq, command: request.command, success: true, body });
    if (request.command === "launch") {
      launch = request.arguments;
      event("initialized");
    }
    if (request.command === "configurationDone") {
      const program = spawn(launch.program, launch.args, { cwd: launch.cwd });
      event("output", { category: "console", output: "stand-in launched\\n" });
      for (const category of ["stdout", "stderr"]) program[category].on("data", (output) => event("output", { category, output: output.toString() }));
      program.on("close", (exitCode) => {
        event("exited", { exitCode });
        event("terminated");
      });
    }
    if (request.command === "disconnect") process.exit(0);
  }
});
`;

/** Where the stand-in is; it needs a system that runs scripts by their first line. */
export function standIn(): string {
  const path = join(mkdtempSync(join(tmpdir(), "devforge-lldb-")), "lldb-dap");
  writeFileSync(path, ADAPTER);
  chmodSync(path, 0o755);
  return path;
}
