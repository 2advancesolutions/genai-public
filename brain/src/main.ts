// GENIQ brain: reads one JSON request per line on stdin, answers one JSON line on stdout.
//   in:  {"id": 7, "op": "chat", "payload": {...}}
//   out: {"id": 7, "ok": true, "result": {...}}   or   {"id": 7, "ok": false, "error": "..."}
// Requests run at the same time; answers carry the request's id.
// When stdin closes (GENIQ quit), the helper finishes what's in flight, then exits.
import { createInterface } from "node:readline";
import { handle } from "./graphs.js";

let inFlight = 0;
let closed = false;

function send(message: unknown) {
  process.stdout.write(JSON.stringify(message) + "\n");
}

function maybeExit() {
  if (closed && inFlight === 0) process.exit(0);
}

const lines = createInterface({ input: process.stdin });
lines.on("line", async (line) => {
  let request: { id?: number; op?: string; payload?: Record<string, unknown> };
  try {
    request = JSON.parse(line);
  } catch {
    return;
  }
  const { id, op = "", payload = {} } = request;
  inFlight += 1;
  try {
    send({ id, ok: true, result: await handle(op, payload) });
  } catch (e) {
    send({ id, ok: false, error: e instanceof Error ? e.message : String(e) });
  } finally {
    inFlight -= 1;
    maybeExit();
  }
});
lines.on("close", () => {
  closed = true;
  maybeExit();
});
