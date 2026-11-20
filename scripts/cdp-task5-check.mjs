// Task 5 verification: cleanup analysis, confidence chips, confirmed recycle.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const root = path.join(os.homedir(), "Documents", "ui-cleanup-smoke");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(path.join(root, "duplicates"), { recursive: true });
fs.mkdirSync(path.join(root, "junk"), { recursive: true });
fs.mkdirSync(path.join(root, "empty-dir"), { recursive: true });
fs.mkdirSync(path.join(root, "Downloads"), { recursive: true });
fs.mkdirSync(path.join(root, "archive"), { recursive: true });

const duplicateBytes = Buffer.alloc(6000, "d");
fs.writeFileSync(path.join(root, "duplicates", "a-copy.jpg"), duplicateBytes);
fs.writeFileSync(path.join(root, "duplicates", "z-copy.jpg"), duplicateBytes);
fs.writeFileSync(path.join(root, "junk", "only-recycle-me.tmp"), "t".repeat(200));
fs.writeFileSync(path.join(root, "junk", "odd & 'q' \u00fc.tmp"), "u".repeat(100));
fs.writeFileSync(path.join(root, "junk", "empty.txt"), "");
fs.writeFileSync(path.join(root, "Downloads", "setup.exe"), "s".repeat(5000));
const big = path.join(root, "archive", "big-video.mkv");
const fd = fs.openSync(big, "w");
fs.ftruncateSync(fd, 100 * 1024 * 1024);
fs.closeSync(fd);
fs.writeFileSync(path.join(root, "readme.txt"), "keep me");

const old = new Date(Date.now() - 200 * 86400 * 1000);
fs.utimesSync(path.join(root, "Downloads", "setup.exe"), old, old);
fs.utimesSync(big, old, old);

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
const historyBefore = await invoke("history");
const analyticsBefore = await invoke("analytics", { days: 7 });

await evaluate(`document.querySelector('.nav-item[data-screen="cleanup"]').click()`);
await waitFor("Boolean(document.querySelector('#cleanup-path'))", { label: "cleanup screen" });
report.initialEmpty = await evaluate("document.querySelector('.cleanup-card .empty-state__title')?.textContent ?? null");

await evaluate(`(() => {
  const input = document.getElementById('cleanup-path');
  input.value = ${JSON.stringify(root)};
  input.dispatchEvent(new Event('input', { bubbles: true }));
  document.querySelector('.org-source__scan').click();
  return true;
})()`);
await waitFor("document.querySelectorAll('.cleanup-table tbody tr.plan-row').length > 0", { timeout: 40000, label: "suggestions" });
await sleep(500);

report.kpis = await evaluate(`Array.from(document.querySelectorAll('.cleanup-kpi')).map((k) => ({
  label: k.querySelector('.cleanup-kpi__label').textContent,
  value: k.querySelector('.cleanup-kpi__value').textContent,
  meta: k.querySelector('.cleanup-kpi__meta').textContent,
}))`);
report.notes = await evaluate(`Array.from(document.querySelectorAll('.cleanup-notes__list li')).map((n) => n.textContent)`);
report.meta = await evaluate("document.querySelector('.org-source__status').textContent");
report.rows = await evaluate(`Array.from(document.querySelectorAll('.cleanup-table tbody tr.plan-row')).map((tr) => ({
  kind: tr.querySelector('.suggestion-kind')?.textContent ?? null,
  confidence: tr.querySelector('.chip__text')?.textContent ?? null,
  confidenceClass: tr.querySelector('.chip')?.className ?? null,
  fileName: tr.querySelectorAll('.path__name')[0]?.textContent ?? null,
  reason: tr.querySelector('.suggestion-reason')?.textContent ?? null,
  size: tr.querySelector('.suggestion-size')?.textContent ?? null,
  checked: tr.querySelector('.plan-check')?.checked ?? false,
}))`);
report.oddLiteral = report.rows.some((row) => row.fileName === "odd & 'q' \u00fc.tmp");
report.footerDefault = await evaluate("document.querySelector('.org-footer').textContent.replace(/\\s+/g,' ').trim()");
shot("task5-cleanup.png", 1);

// Selection tools.
await evaluate(`Array.from(document.querySelectorAll('.cleanup-tools .linkbtn')).find((b) => b.textContent === 'Select all').click()`);
await sleep(250);
report.selectAll = await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g,' ').trim()");
await evaluate(`Array.from(document.querySelectorAll('.cleanup-tools .linkbtn')).find((b) => b.textContent === 'Select none').click()`);
await sleep(250);
report.selectNone = await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g,' ').trim()");
await evaluate(`Array.from(document.querySelectorAll('.cleanup-tools .linkbtn')).find((b) => b.textContent === 'Select high').click()`);
await sleep(250);
report.selectHigh = await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g,' ').trim()");

// Search, then select exactly one temp file.
await evaluate(`Array.from(document.querySelectorAll('.cleanup-tools .linkbtn')).find((b) => b.textContent === 'Select none').click()`);
await evaluate(`(() => {
  const search = document.querySelector('.search__input');
  search.value = 'duplicate';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await sleep(300);
report.searchRows = await evaluate(`Array.from(document.querySelectorAll('.cleanup-table tbody tr.plan-row .suggestion-kind')).map((n) => n.textContent)`);
await evaluate(`(() => {
  const search = document.querySelector('.search__input');
  search.value = '';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await sleep(300);
await evaluate(`(() => {
  const row = Array.from(document.querySelectorAll('.cleanup-table tbody tr.plan-row')).find((tr) => tr.querySelectorAll('.path__name')[0]?.textContent === 'only-recycle-me.tmp');
  row.querySelector('.plan-check').click();
  return true;
})()`);
await sleep(250);
report.footerOne = await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g,' ').trim()");

// Confirm once and cancel.
await evaluate(`document.querySelector('.org-footer__actions .btn--danger').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "confirm dialog" });
await sleep(250);
report.dialog = await evaluate(`({
  title: document.querySelector('.modal__title').textContent,
  message: document.querySelector('.modal__message').textContent,
  details: Array.from(document.querySelectorAll('.modal__detail')).map((d) => d.textContent.replace(/\\s+/g,' ').trim()),
  focused: document.activeElement?.textContent?.trim() ?? null,
  confirmTone: document.querySelector('.modal .btn--danger')?.textContent ?? null,
})`);
shot("task5-confirm.png", 1);
await evaluate(`document.querySelector('.modal .btn--ghost').click()`);
await waitFor("!document.querySelector('dialog.modal[open]')", { label: "dialog closed" });
await sleep(300);
report.cancelled = {
  fileStillExists: fs.existsSync(path.join(root, "junk", "only-recycle-me.tmp")),
  historyUnchanged: (await invoke("history")).length === historyBefore.length,
  toast: await evaluate("document.querySelector('.toast--info .toast__text')?.textContent ?? null"),
  reportStillVisible: await evaluate("document.querySelectorAll('.cleanup-table tbody tr.plan-row').length"),
};

// Confirm for real.
await evaluate(`document.querySelector('.org-footer__actions .btn--danger').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "confirm dialog again" });
await sleep(200);
await evaluate(`document.querySelector('.modal .btn--danger').click()`);
await waitFor("Boolean(document.querySelector('.org-result'))", { label: "result panel" });
await sleep(500);
report.result = await evaluate(`({
  title: document.querySelector('.org-result__title').textContent,
  meta: document.querySelector('.org-result__meta').textContent,
  sourceMeta: document.querySelector('.org-source__status').textContent,
  toast: Array.from(document.querySelectorAll('.toast__text')).map((t) => t.textContent),
  footerHidden: document.querySelector('.org-footer').hidden,
})`);
report.fileGone = !fs.existsSync(path.join(root, "junk", "only-recycle-me.tmp"));
report.otherSuggestionsIntact = fs.existsSync(path.join(root, "duplicates", "z-copy.jpg")) &&
  fs.existsSync(path.join(root, "archive", "big-video.mkv")) &&
  fs.existsSync(path.join(root, "empty-dir"));
const historyAfter = await invoke("history");
report.historyTop = historyAfter[0];
report.historyGrew = historyAfter.length === historyBefore.length + 1;
report.undoPreview = await invoke("undo_preview", { runId: report.historyTop.runId });
report.manualRestoreHasFile = (report.undoPreview.manualRestore ?? []).some((p) => p.endsWith("only-recycle-me.tmp"));
const analyticsAfter = await invoke("analytics", { days: 7 });
report.analytics = {
  recycledBefore: analyticsBefore.totals.recycled,
  recycledAfter: analyticsAfter.totals.recycled,
  bytesBefore: analyticsBefore.totals.recycled_bytes,
  bytesAfter: analyticsAfter.totals.recycled_bytes,
};
shot("task5-result.png", 1);

const binJson = execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", `
$shell = New-Object -ComObject Shell.Application
$items = $shell.Namespace(10).Items() | Where-Object { $_.Name -eq 'only-recycle-me.tmp' }
$items | ForEach-Object { [pscustomobject]@{ Name = $_.Name; From = $_.ExtendedProperty('System.Recycle.DeletedFrom') } } | ConvertTo-Json -Compress
`], { encoding: "utf8", timeout: 60000 }).trim();
report.recycleBin = binJson || "(not listed)";

resize(980, 640);
await sleep(900);
report.layout980 = await evaluate(`(() => {
  const screen = document.getElementById('screen');
  return { overflowX: screen.scrollWidth > screen.clientWidth + 1, client: screen.clientHeight, scroll: screen.scrollHeight };
})()`);
shot("task5-980.png", 1);
resize(1240, 840);
await sleep(600);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();

