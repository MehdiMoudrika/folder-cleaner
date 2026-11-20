// Stress check: generate 10,000 small files, scan them over CDP, report timing.
// Usage: node scripts/cdp-task11-big.mjs [folder]
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const folder = process.argv[2] ?? path.join(os.homedir(), "Documents", "ui-big");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const existing = fs.existsSync(folder)
  ? fs.readdirSync(folder).filter((name) => name.endsWith(".txt")).length
  : 0;
if (existing < 10000) {
  fs.rmSync(folder, { recursive: true, force: true });
  fs.mkdirSync(folder, { recursive: true });
  const payload = "x".repeat(64);
  for (let i = 1; i <= 10000; i += 1) {
    fs.writeFileSync(path.join(folder, `file-${String(i).padStart(5, "0")}.txt`), payload);
  }
}

async function connect() {
  for (let i = 0; i < 40; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
      if (page) return page;
    } catch {}
    await sleep(500);
  }
  throw new Error("no debuggable page found");
}

const target = await connect();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
let nextId = 0;
const pending = new Map();
const problems = [];
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); return; }
  if (msg.method === "Runtime.exceptionThrown") problems.push("exception: " + (msg.params.exceptionDetails?.text ?? "?"));
  if (msg.method === "Runtime.consoleAPICalled" && ["error", "warning", "assert"].includes(msg.params.type)) problems.push("console." + msg.params.type);
};
const send = (method, params = {}) => new Promise((resolve) => { const id = ++nextId; pending.set(id, resolve); ws.send(JSON.stringify({ id, method, params })); });
const evaluate = async (expression) => {
  const reply = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (reply.result?.exceptionDetails) {
    const d = reply.result.exceptionDetails;
    throw new Error(String(d.exception?.value ?? d.exception?.description ?? d.text));
  }
  return reply.result?.result?.value;
};

await send("Runtime.enable");
await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await sleep(500);
const started = Date.now();
await evaluate(`(() => {
  const input = document.getElementById('org-path');
  input.value = ${JSON.stringify(folder)};
  input.dispatchEvent(new Event('input', { bubbles: true }));
  document.querySelector('.org-source__scan').click();
  return true;
})()`);

let rows = 0;
for (let i = 0; i < 300; i += 1) {
  rows = await evaluate("document.querySelectorAll('.plan-row').length");
  if (rows >= 10000) break;
  await sleep(500);
}
const elapsed = Date.now() - started;
await sleep(300);
const meta = await evaluate(`({
  rows: document.querySelectorAll('.plan-row').length,
  scan: document.querySelector('.org-source__status')?.textContent ?? null,
  plan: document.querySelector('.org-plan__sub')?.textContent ?? null,
  footer: document.querySelector('.org-footer__counts')?.textContent.replace(/\\s+/g, ' ').trim() ?? null,
})`);
execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", "scripts/ui-shot.ps1", "-Out", "target/ui-shots/task11-big.png", "-Wait", "1"], { stdio: "ignore" });
await evaluate(`document.querySelector('.nav-item[data-screen="dashboard"]').click()`);
console.log(JSON.stringify({ folder, files: 10000, elapsedMs: elapsed, ...meta, consoleProblems: problems }, null, 2));
ws.close();
