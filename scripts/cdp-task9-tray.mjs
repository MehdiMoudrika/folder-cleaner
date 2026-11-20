// Task 9 verification, phase 2: hidden-window watcher, stop, remove, layout.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const smoke = path.join(os.homedir(), "Documents", "ui-watch-smoke");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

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
const resize = (w, h) => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "window-resize.ps1"), "-Width", String(w), "-Height", String(h)], { stdio: "ignore" });

await send("Runtime.enable");
await sleep(400);

const report = {};
if (!(await evaluate("Boolean(document.querySelector('.watch-card'))"))) {
  await evaluate(`document.querySelector('.nav-item[data-screen="watch"]').click()`);
  await waitFor("Boolean(document.querySelector('.watch-folder'))", { label: "watch screen" });
  await sleep(500);
}

const readState = () => evaluate(`({
  state: document.querySelector('.watch-state')?.textContent ?? null,
  on: document.querySelector('.watch-state')?.dataset.on ?? null,
  warn: document.querySelector('.watch-state')?.dataset.warn ?? null,
  applied: document.querySelector('.watch-sub')?.textContent ?? null,
  toggle: document.querySelector('.switch__input')?.checked ?? null,
  debounce: document.querySelector('.watch-slider')?.value ?? null,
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

// The second file was created while the window was hidden.
for (let i = 0; i < 50; i++) {
  const titles = await evaluate("Array.from(document.querySelectorAll('.watch-event__title')).map((n) => n.textContent)");
  if (titles.filter((t) => t.includes("Organized 1 file")).length >= 2) break;
  await sleep(300);
}
await sleep(400);
report.afterHidden = {
  state: await readState(),
  live1: fs.existsSync(path.join(smoke, "Images", "live1.jpg")),
  live2: fs.existsSync(path.join(smoke, "Images", "live2.jpg")),
};

// Stop watching.
await evaluate("document.querySelector('.watch-actions .btn--ghost').click()");
await waitFor("document.querySelector('.watch-state')?.textContent === 'Off'", { label: "watch stopped" });
await sleep(600);
report.stopped = {
  state: await readState(),
  status: await invoke("watch_status"),
};

// Remove the folder and apply the empty list.
await evaluate("document.querySelector('.watch-folder__remove').click()");
await waitFor("Boolean(document.querySelector('.watch-empty'))", { label: "folder removed" });
await sleep(200);
report.afterRemove = await readState();
await evaluate("document.querySelector('.watch-actions .btn--primary').click()");
await waitFor("document.querySelector('.watch-sub')?.textContent.includes('Applied: 0 folders')", { label: "empty settings applied" });
await sleep(400);
report.final = {
  state: await readState(),
  status: await invoke("watch_status"),
};
shot("task9-stopped.png", 1);

resize(980, 640);
await sleep(900);
await evaluate("document.getElementById('screen').scrollTop = 0");
await sleep(300);
report.layout980 = await evaluate(`(() => {
  const screen = document.getElementById('screen');
  return { overflowX: screen.scrollWidth > screen.clientWidth + 1, client: screen.clientHeight, scroll: screen.scrollHeight };
})()`);
shot("task9-980.png", 1);
resize(1240, 840);
await sleep(400);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
