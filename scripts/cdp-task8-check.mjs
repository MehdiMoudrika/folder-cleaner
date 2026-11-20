// Task 8 verification: history table, undo preview with warning and manual
// list, confirmed undo. Only the run created by this script is undone.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const smoke = path.join(os.homedir(), "Documents", "ui-history-smoke");
const watchDir = path.join(os.homedir(), "Documents", "ui-history-watch");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

fs.rmSync(smoke, { recursive: true, force: true });
fs.mkdirSync(smoke, { recursive: true });
fs.mkdirSync(watchDir, { recursive: true });
for (const [name, size] of [
  ["h1.jpg", 2048],
  ["h2.pdf", 4096],
  ["h3.mp3", 1024],
  ["h4.apk", 8192],
  ["h5.srt", 512],
]) {
  fs.writeFileSync(path.join(smoke, name), "x".repeat(size));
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
    await sleep(150);
  }
  throw new Error("timed out waiting for " + label);
}
const shot = (name, wait = 1) => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "ui-shot.ps1"), "-Out", `${OUT}/${name}`, "-Wait", String(wait)], { stdio: "ignore" });
const resize = (w, h) => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "window-resize.ps1"), "-Width", String(w), "-Height", String(h)], { stdio: "ignore" });

await send("Runtime.enable");
await sleep(400);

const report = {};

// 1. Create a real run through the Organize screen.
await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await sleep(500);
await evaluate(`(() => {
  const input = document.getElementById('org-path');
  input.value = ${JSON.stringify(smoke)};
  input.dispatchEvent(new Event('input', { bubbles: true }));
  document.querySelector('.org-source__scan').click();
  return true;
})()`);
await waitFor("Boolean(document.querySelector('.plan-row'))", { label: "organize plan" });
await sleep(400);
await evaluate(`Array.from(document.querySelectorAll('.org-footer__actions .btn')).find((b) => b.textContent === 'Execute').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "execute confirm" });
await sleep(200);
await evaluate(`document.querySelector('.modal .btn--primary').click()`);
await waitFor("Boolean(document.querySelector('.org-result'))", { label: "organize result" });
await sleep(400);

const history = await invoke("history");
const run = history.find((r) => r.root.toLowerCase() === smoke.toLowerCase());
report.createdRun = run;

// 2. History table.
await evaluate(`document.querySelector('.nav-item[data-screen="history"]').click()`);
await waitFor("Boolean(document.querySelector('.history-table tbody tr'))", { label: "history rows" });
await sleep(500);
const readRow = (runId) => evaluate(`(() => {
  const row = document.querySelector('tr[data-run-id="${runId}"]');
  if (!row) return null;
  const chips = Array.from(row.querySelectorAll('.chip__text')).map((n) => n.textContent);
  const button = row.querySelector('.history-undo');
  return {
    runId: row.dataset.runId,
    started: row.querySelector('.history-started')?.textContent ?? null,
    status: chips[0] ?? null,
    moves: row.querySelector('.history-moves strong')?.textContent ?? null,
    meta: Array.from(row.querySelectorAll('.history-moves__meta')).map((n) => n.textContent),
    root: row.querySelector('.path__name')?.textContent ?? null,
    action: button?.textContent.trim() ?? null,
    disabled: button?.disabled ?? null,
  };
})()`);
report.before = {
  row: await readRow(run.runId),
  rowCount: await evaluate("document.querySelectorAll('.history-table tbody tr.history-row').length"),
  countText: await evaluate("document.querySelector('.history-count')?.textContent ?? null"),
};
shot("task8-history.png", 1);

// 3. Watching warning on the undo preview.
fs.mkdirSync(watchDir, { recursive: true });
report.watchApplied = await invoke("watch_apply", {
  settings: { enabled: true, folders: [watchDir], debounceSecs: 5 },
});
await evaluate(`document.querySelector('tr[data-run-id="${run.runId}"] .history-undo').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "undo preview" });
await sleep(400);
report.previewWithWatch = await evaluate(`({
  title: document.querySelector('.modal__title')?.textContent ?? null,
  focused: document.activeElement?.textContent?.trim() ?? null,
  warning: document.querySelector('.undo-warning')?.textContent.replace(/\\s+/g, ' ').trim() ?? null,
  stats: Array.from(document.querySelectorAll('.undo-summary__item')).map((i) => i.textContent.replace(/\\s+/g, ' ').trim()),
  sections: Array.from(document.querySelectorAll('.undo-section__title')).map((s) => s.textContent.replace(/\\s+/g, ' ').trim()),
  moveRows: document.querySelectorAll('.undo-row:not(.undo-row--manual):not(.undo-row--note)').length,
  confirm: document.querySelector('.modal .btn--primary')?.textContent ?? null,
  cancelFocused: document.activeElement?.className?.includes('btn--ghost') ?? false,
})`);
shot("task8-preview.png", 1);
await evaluate("document.querySelector('.modal .btn--ghost').click()");
await waitFor("!document.querySelector('dialog.modal[open]')", { label: "preview closed" });
await sleep(300);
report.watchStopped = await invoke("watch_stop");

// 4. Manual Recycle-Bin preview on a cleanup run (cancel; no writes).
const manualRun = history.find((r) => r.recycled > 0 && !r.undone);
report.manualRun = manualRun;
if (manualRun) {
  await evaluate(`document.querySelector('tr[data-run-id="${manualRun.runId}"] .history-undo').click()`);
  await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "manual preview" });
  await sleep(400);
  report.manualPreview = await evaluate(`({
    title: document.querySelector('.modal__title')?.textContent ?? null,
    warning: document.querySelector('.undo-warning')?.textContent.replace(/\\s+/g, ' ').trim() ?? null,
    sections: Array.from(document.querySelectorAll('.undo-section__title')).map((s) => s.textContent.replace(/\\s+/g, ' ').trim()),
    manualRows: document.querySelectorAll('.undo-row--manual').length,
    confirm: document.querySelector('.modal .btn--primary')?.textContent ?? null,
  })`);
  shot("task8-manual.png", 1);
  await evaluate("document.querySelector('.modal .btn--ghost').click()");
  await waitFor("!document.querySelector('dialog.modal[open]')", { label: "manual preview closed" });
  await sleep(300);
}

// 5. Confirm the undo for our own run.
await evaluate(`document.querySelector('tr[data-run-id="${run.runId}"] .history-undo').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "undo preview again" });
await sleep(300);
report.previewWithoutWatch = await evaluate(`({
  warning: document.querySelector('.undo-warning')?.textContent ?? null,
  confirm: document.querySelector('.modal .btn--primary')?.textContent ?? null,
})`);
await evaluate("document.querySelector('.modal .btn--primary').click()");
await waitFor(`document.querySelector('tr[data-run-id="${run.runId}"] .chip__text')?.textContent === 'Undone'`, {
  timeout: 30000,
  label: "run to become undone",
});
await sleep(700);
report.after = {
  row: await readRow(run.runId),
  historyRun: (await invoke("history")).find((r) => r.runId === run.runId),
  rootFiles: fs.readdirSync(smoke).filter((name) => fs.statSync(path.join(smoke, name)).isFile()).sort(),
  toast: await evaluate("Array.from(document.querySelectorAll('.toast__text')).map((t) => t.textContent)"),
};
shot("task8-undone.png", 1);

// 6. Search narrows the table.
await evaluate(`(() => {
  const input = document.querySelector('.search__input');
  input.value = ${JSON.stringify(run.runId)};
  input.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await sleep(300);
report.search = {
  rows: await evaluate("document.querySelectorAll('.history-table tbody tr.history-row').length"),
  count: await evaluate("document.querySelector('.history-count')?.textContent ?? null"),
};
await evaluate(`(() => {
  const input = document.querySelector('.search__input');
  input.value = '';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await sleep(200);

resize(980, 640);
await sleep(900);
await evaluate("document.getElementById('screen').scrollTop = 0");
await sleep(300);
report.layout980 = await evaluate(`(() => {
  const screen = document.getElementById('screen');
  return { overflowX: screen.scrollWidth > screen.clientWidth + 1, client: screen.clientHeight, scroll: screen.scrollHeight };
})()`);
shot("task8-980.png", 1);
resize(1240, 840);
await sleep(400);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
