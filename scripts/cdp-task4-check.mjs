// Task 4 verification: organize screen over CDP.
// Launch the app with WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const root = path.join(os.homedir(), "Documents", "ui-smoke");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(root, { recursive: true });
for (const [name, size] of [
  ["a.jpg", 4096],
  ["b.pdf", 8192],
  ["c.mp3", 2048],
  ["d.apk", 16384],
  ["e.srt", 1024],
  ["odd & 'q' \u00fc.jpg", 3072],
]) {
  fs.writeFileSync(path.join(root, name), "x".repeat(size));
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
  if (msg.method === "Runtime.consoleAPICalled" && ["error", "warning", "assert"].includes(msg.params.type)) {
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
async function waitFor(expression, { timeout = 15000, label = expression } = {}) {
  const started = Date.now();
  while (Date.now() - started < timeout) {
    const value = await evaluate(expression);
    if (value) return value;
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

await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await waitFor("Boolean(document.querySelector('.org-source'))", { label: "organize screen" });
report.conflictDefault = await evaluate("document.getElementById('org-conflict').value");
report.initialEmpty = await evaluate("document.querySelector('.org-plan .empty-state__title')?.textContent ?? null");

await evaluate(`(() => {
  const input = document.getElementById('org-path');
  input.value = ${JSON.stringify(root)};
  input.dispatchEvent(new Event('input', { bubbles: true }));
  document.querySelector('.org-source__scan').click();
  return true;
})()`);
await waitFor("Boolean(document.querySelector('.plan-row'))", { label: "plan rows" });
await sleep(400);

const readRows = () => evaluate(`Array.from(document.querySelectorAll('.plan-table tbody tr')).map((tr) => ({
  action: tr.querySelector('.chip')?.textContent ?? null,
  sources: Array.from(tr.querySelectorAll('.path__name')).map((n) => n.textContent),
  dirs: Array.from(tr.querySelectorAll('.path__dir')).map((n) => n.textContent),
  checked: tr.querySelector('.plan-check')?.checked ?? false,
  disabled: tr.querySelector('.plan-check')?.disabled ?? false,
}))`);

report.rows = await readRows();
report.oddRowLiteral = report.rows.some((row) => row.sources.includes("odd & 'q' \u00fc.jpg"));
report.footerAfterScan = await evaluate("document.querySelector('.org-footer').textContent.replace(/\\s+/g, ' ').trim()");
report.metaAfterScan = await evaluate("document.querySelector('.org-source__status').textContent");
shot("task4-plan.png", 1);

// Untick c.mp3, then exercise Select none / Moves only.
await evaluate(`(() => {
  const row = Array.from(document.querySelectorAll('.plan-row')).find((tr) => tr.querySelectorAll('.path__name')[0]?.textContent === 'c.mp3');
  row.querySelector('.plan-check').click();
  return true;
})()`);
await sleep(200);
report.afterUntick = await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g, ' ').trim()");
report.executeDisabledAfterUntick = await evaluate("document.querySelector('.org-footer__actions .btn--primary').disabled");

await evaluate(`Array.from(document.querySelectorAll('.linkbtn')).find((b) => b.textContent === 'Select none').click()`);
await sleep(200);
report.afterSelectNone = {
  footer: await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g, ' ').trim()"),
  executeDisabled: await evaluate("document.querySelector('.org-footer__actions .btn--primary').disabled"),
};
await evaluate(`Array.from(document.querySelectorAll('.linkbtn')).find((b) => b.textContent === 'Moves only').click()`);
await sleep(200);
report.afterMovesOnly = {
  footer: await evaluate("document.querySelector('.org-footer__counts').textContent.replace(/\\s+/g, ' ').trim()"),
  executeDisabled: await evaluate("document.querySelector('.org-footer__actions .btn--primary').disabled"),
};

// Search narrows the table.
await evaluate(`(() => {
  const search = document.querySelector('.search__input');
  search.value = 'apk';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await sleep(300);
report.searchRows = (await readRows()).map((row) => row.sources[0]);
await evaluate(`(() => {
  const search = document.querySelector('.search__input');
  search.value = '';
  search.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
})()`);
await sleep(200);

// Preview the selection.
await evaluate(`Array.from(document.querySelectorAll('.org-footer__actions .btn')).find((b) => b.textContent === 'Preview').click()`);
await waitFor("!document.querySelector('.preview-drawer').hidden", { label: "preview drawer" });
await sleep(300);
report.preview = await evaluate(`({
  note: document.querySelector('.preview-drawer__note').textContent,
  sections: Array.from(document.querySelectorAll('.preview-section')).map((s) => ({
    title: s.querySelector('.preview-section__title').textContent.replace(/\\s+/g, ' ').trim(),
    rows: s.querySelectorAll('.preview-row, .preview-note').length,
  })),
  firstMove: (() => {
    const row = document.querySelector('.preview-row');
    return row ? Array.from(row.querySelectorAll('.path__name')).map((n) => n.textContent) : null;
  })(),
})`);
shot("task4-preview.png", 1);

// Execute once and cancel inside the dialog.
await evaluate(`Array.from(document.querySelectorAll('.org-footer__actions .btn')).find((b) => b.textContent === 'Execute').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "confirm dialog" });
await sleep(250);
report.dialog = await evaluate(`({
  title: document.querySelector('.modal__title').textContent,
  message: document.querySelector('.modal__message').textContent,
  details: Array.from(document.querySelectorAll('.modal__detail')).map((d) => d.textContent.replace(/\\s+/g, ' ').trim()),
  focused: document.activeElement?.textContent?.trim() ?? null,
  focusedClass: document.activeElement?.className ?? null,
  buttons: Array.from(document.querySelectorAll('.modal__actions .btn')).map((b) => b.textContent),
})`);
shot("task4-confirm.png", 1);
await evaluate(`document.querySelector('.modal .btn--ghost').click()`);
await waitFor("!document.querySelector('dialog.modal[open]')", { label: "dialog closed" });
await sleep(300);
report.cancelled = {
  filesStillThere: fs.readdirSync(root).sort(),
  toast: await evaluate("document.querySelector('.toast--info .toast__text')?.textContent ?? null"),
  historyUnchanged: (await invoke("history")).length === historyBefore.length,
  drawerStillOpen: await evaluate("!document.querySelector('.preview-drawer').hidden"),
};

// Execute for real.
await evaluate(`Array.from(document.querySelectorAll('.org-footer__actions .btn')).find((b) => b.textContent === 'Execute').click()`);
await waitFor("Boolean(document.querySelector('dialog.modal[open]'))", { label: "confirm dialog again" });
await sleep(200);
await evaluate(`document.querySelector('.modal .btn--primary').click()`);
await waitFor("Boolean(document.querySelector('.org-result'))", { label: "result panel" });
await sleep(500);
report.result = await evaluate(`({
  title: document.querySelector('.org-result__title').textContent,
  meta: document.querySelector('.org-result__meta').textContent,
  metaStatus: document.querySelector('.org-source__status').textContent,
  footer: document.querySelector('.org-footer').textContent.replace(/\\s+/g, ' ').trim(),
  toast: Array.from(document.querySelectorAll('.toast__text')).map((t) => t.textContent),
  dialogGone: !document.querySelector('dialog.modal[open]'),
  planRows: document.querySelectorAll('.plan-row').length,
})`);
report.moved = fs.readdirSync(root).sort();
report.destinations = Object.fromEntries(["Images", "Documents", "Audio", "Apps", "Subtitles"].map((dir) => [dir, fs.existsSync(path.join(root, dir)) ? fs.readdirSync(path.join(root, dir)) : []]));
report.trickyMoved = fs.existsSync(path.join(root, "Images", "odd & 'q' \u00fc.jpg"));
const historyAfter = await invoke("history");
report.runJournaled = historyAfter.length === historyBefore.length + 1;
report.historyTop = historyAfter[0];
shot("task4-result.png", 1);

resize(980, 640);
await sleep(900);
report.layout980 = await evaluate(`(() => {
  const screen = document.getElementById('screen');
  return {
    overflowX: screen.scrollWidth > screen.clientWidth + 1,
    client: screen.clientHeight,
    scroll: screen.scrollHeight,
    footerActions: document.querySelectorAll('.org-footer__actions .btn').length,
  };
})()`);
shot("task4-980.png", 1);
resize(1240, 840);
await sleep(600);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();


