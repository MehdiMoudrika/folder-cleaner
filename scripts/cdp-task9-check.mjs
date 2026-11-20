// Task 9 verification, phase 1: watch a folder, feed updates, close to tray.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const smoke = path.join(os.homedir(), "Documents", "ui-watch-smoke");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

fs.rmSync(smoke, { recursive: true, force: true });
fs.mkdirSync(smoke, { recursive: true });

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
  if (msg.method === "Runtime.consoleAPICalled" && ["error","warning","assert"].includes(msg.params.type)) {
    problems.push(`console.${msg.params.type}: ` + (msg.params.args ?? []).map((a) => a.value ?? a.description ?? a.type).join(" "));
  }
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
const invoke = (cmd, args) => evaluate(`window.__TAURI__.core.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args ?? {})})`);
async function waitFor(expression, { timeout = 20000, label = expression } = {}) {
  const started = Date.now();
  while (Date.now() - started < timeout) {
    if (await evaluate(expression)) return true;
    await sleep(200);
  }
  throw new Error("timed out waiting for " + label);
}
const shot = (name, wait = 1) => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "ui-shot.ps1"), "-Out", `${OUT}/${name}`, "-Wait", String(wait)], { stdio: "ignore" });

await send("Runtime.enable");
await sleep(400);

const report = {};

// Deterministic starting settings for this screen.
report.seedSettings = await invoke("watch_apply", {
  settings: { enabled: false, folders: [smoke], debounceSecs: 1 },
});

await evaluate(`document.querySelector('.nav-item[data-screen="watch"]').click()`);
await waitFor("Boolean(document.querySelector('.watch-folder'))", { label: "watch screen" });
await sleep(400);

const readState = () => evaluate(`({
  state: document.querySelector('.watch-state')?.textContent ?? null,
  on: document.querySelector('.watch-state')?.dataset.on ?? null,
  warn: document.querySelector('.watch-state')?.dataset.warn ?? null,
  applied: document.querySelector('.watch-sub')?.textContent ?? null,
  toggle: document.querySelector('.switch__input')?.checked ?? null,
  debounce: document.querySelector('.watch-slider')?.value ?? null,
  debounceLabel: document.querySelector('.watch-debounce__value')?.textContent ?? null,
  folders: Array.from(document.querySelectorAll('.watch-folder .path__name')).map((n) => n.textContent),
  applyDisabled: document.querySelector('.watch-actions .btn--primary')?.disabled ?? null,
  stopDisabled: document.querySelector('.watch-actions .btn--ghost')?.disabled ?? null,
  unsaved: !document.querySelector('.rules-status')?.hidden,
  feedCount: document.querySelector('.watch-feed-count')?.textContent ?? null,
  feed: Array.from(document.querySelectorAll('.watch-event')).map((row) => ({
    time: row.querySelector('.watch-event__time')?.textContent ?? null,
    title: row.querySelector('.watch-event__title')?.textContent ?? null,
    root: row.querySelector('.watch-event__root')?.textContent ?? null,
    run: row.querySelector('.watch-event__run')?.textContent ?? null,
  })),
})`);

report.initial = await readState();

await evaluate("document.querySelector('.switch__input').click()");
await sleep(200);
report.afterToggle = await readState();
await evaluate("document.querySelector('.watch-actions .btn--primary').click()");
await waitFor("document.querySelector('.watch-state')?.textContent.includes('Watching 1 folder')", { label: "watching active" });
await sleep(600);
report.watching = await readState();
shot("task9-watch.png", 1);

// A real file dropped into the watched folder; wait for the watcher.
fs.writeFileSync(path.join(smoke, "live1.jpg"), "x".repeat(2048));
await waitFor(
  "Array.from(document.querySelectorAll('.watch-event__title')).some((n) => n.textContent.includes('Organized 1 file'))",
  { timeout: 25000, label: "organized feed event" },
);
await sleep(500);
report.afterLive1 = {
  state: await readState(),
  movedToImages: fs.existsSync(path.join(smoke, "Images", "live1.jpg")),
};
shot("task9-feed.png", 1);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));

// Close while watching: fire and forget; the window should hide, process stay.
ws.send(JSON.stringify({
  id: ++nextId,
  method: "Runtime.evaluate",
  params: { expression: "window.__TAURI__.window.getCurrentWindow().close()" },
}));
await sleep(400);
process.exit(0);
