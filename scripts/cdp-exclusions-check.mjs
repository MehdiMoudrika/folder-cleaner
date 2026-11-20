// Subfolder exclusion feature verification.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const root = path.join(os.homedir(), "Documents", "ui-exclusions");
const project = path.join(root, "projects", "alpha");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Deterministic fixture: an inbox plus a project that must stay intact.
fs.rmSync(root, { recursive: true, force: true });
fs.mkdirSync(path.join(root, "inbox"), { recursive: true });
fs.mkdirSync(path.join(root, "projects", "alpha", "src"), { recursive: true });
fs.mkdirSync(path.join(root, "projects", "alpha", "assets"), { recursive: true });
fs.mkdirSync(path.join(root, "projects", "alpha", "empty-dir"), { recursive: true });
fs.writeFileSync(path.join(root, "inbox", "keep.jpg"), "j".repeat(2048));
fs.writeFileSync(path.join(root, "inbox", "keep.pdf"), "p".repeat(4096));
fs.writeFileSync(path.join(root, "projects", "alpha", "src", "main.rs"), "fn main() {}");
fs.writeFileSync(path.join(root, "projects", "alpha", "assets", "logo.png"), "png");
fs.writeFileSync(path.join(root, "projects", "alpha", "README.md"), "# alpha");
fs.writeFileSync(path.join(root, "projects", "alpha", "notes.tmp"), "tmp");
const duplicate = Buffer.alloc(6000, "d");
fs.writeFileSync(path.join(root, "projects", "alpha", "dup-a.bin"), duplicate);
fs.writeFileSync(path.join(root, "projects", "alpha", "dup-b.bin"), duplicate);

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
const shot = (name) => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "ui-shot.ps1"), "-Out", `${OUT}/${name}`, "-Wait", "1"], { stdio: "ignore" });
const resize = (w, h) => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "window-resize.ps1"), "-Width", String(w), "-Height", String(h)], { stdio: "ignore" });
const foreground = () => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "foreground-window.ps1"), "-Title"], { encoding: "utf8" }).trim();
const sendEsc = () => execFileSync("powershell", ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "foreground-window.ps1"), "-SendEsc"], { stdio: "ignore" });

await send("Runtime.enable");
await sleep(400);
const report = {};

// Seed the shared exclusion.
const config = await invoke("config_load");
config.settings.extraProtected = [project];
await invoke("config_save", { config });
report.seeded = (await invoke("config_load")).settings.extraProtected;

// Rules editor.
await evaluate(`document.querySelector('.nav-item[data-screen="rules"]').click()`);
await waitFor("document.querySelectorAll('.exclusions__row').length > 0", { label: "exclusion row" });
await sleep(500);
report.rules = await evaluate(`({
  rowName: document.querySelector('.exclusions__row .path__name')?.textContent ?? null,
  rowDir: document.querySelector('.exclusions__row .path__dir')?.textContent ?? null,
  empty: Boolean(document.querySelector('.exclusions__empty')),
  addLabel: document.querySelector('.exclusions__add')?.textContent.trim() ?? null,
})`);
shot("exclusions-rules.png");

// Add uses the native folder picker; open and cancel it.
await evaluate("document.querySelector('.exclusions__add').click()");
await sleep(1400);
report.picker = { foreground: foreground() };
sendEsc();
await sleep(1000);
report.picker.after = await evaluate("document.querySelector('.exclusions__add')?.textContent.trim() ?? null");

// Summary on Organize, then the Manage hand-off to Rules.
await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await waitFor("Boolean(document.querySelector('.exclusions-summary'))", { label: "organize summary" });
await waitFor("!document.querySelector('.exclusions-summary__text').textContent.includes('Loading')", { label: "summary count" });
report.organizeSummary = await evaluate(`({
  text: document.querySelector('.exclusions-summary__text')?.textContent ?? null,
  note: document.querySelector('.exclusions-summary__note')?.textContent ?? null,
  title: document.querySelector('.exclusions-summary')?.title ?? null,
})`);
shot("exclusions-summary.png");
await evaluate("document.querySelector('.exclusions-summary .linkbtn').click()");
await waitFor("document.activeElement?.textContent?.includes('Add folder')", { label: "manage focus" });
await sleep(300);
report.manage = await evaluate(`({
  heading: document.querySelector('.rules-title')?.textContent ?? null,
  focused: document.activeElement?.textContent?.trim() ?? null,
  blockTop: Math.round(document.querySelector('.exclusions').getBoundingClientRect().top),
  viewport: window.innerHeight,
})`);

// Organize scan with the project excluded.
await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await sleep(500);
await evaluate(`(() => { const i = document.getElementById('org-path'); i.value = ${JSON.stringify(root)}; i.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.org-source__scan').click(); return true; })()`);
await waitFor("Boolean(document.querySelector('.plan-row'))", { label: "organize rows" });
await sleep(400);
report.organize = await evaluate(`Array.from(document.querySelectorAll('.plan-row')).map((tr) => ({
  action: tr.querySelector('.chip__text')?.textContent ?? null,
  sources: Array.from(tr.querySelectorAll('.path__name')).map((n) => n.textContent),
  reason: tr.querySelector('.plan-row__reason')?.textContent ?? null,
}))`);
report.organizeHasProjectMove = report.organize.some((row) => row.action === "Move" && row.sources.some((s) => s.includes("main.rs") || s.includes("README.md")));
report.organizeProtectedSkip = report.organize.some((row) => row.action === "Skip" && row.reason === "protected path");
shot("exclusions-organize.png");

// Cleanup should see no suggestions inside the project.
await evaluate(`document.querySelector('.nav-item[data-screen="cleanup"]').click()`);
await sleep(500);
await evaluate(`(() => { const i = document.getElementById('cleanup-path'); i.value = ${JSON.stringify(root)}; i.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.org-source__scan').click(); return true; })()`);
await waitFor("Boolean(document.querySelector('.cleanup-kpi'))", { label: "cleanup report" });
await sleep(500);
report.cleanup = await evaluate(`({
  rows: Array.from(document.querySelectorAll('.cleanup-table tbody tr.plan-row')).map((tr) => tr.querySelectorAll('.path__name')[0]?.textContent ?? null),
  empty: document.querySelector('.cleanup-card .empty-state__title')?.textContent ?? null,
  found: document.querySelectorAll('.cleanup-kpi')[0]?.querySelector('.cleanup-kpi__value')?.textContent ?? null,
})`);
shot("exclusions-cleanup.png");

// Watch the parent; the excluded project must not move, the inbox must.
await invoke("watch_apply", { settings: { enabled: false, folders: [root], debounceSecs: 1 } });
await evaluate(`document.querySelector('.nav-item[data-screen="watch"]').click()`);
await waitFor("Boolean(document.querySelector('.watch-folder'))", { label: "watch folder" });
await sleep(500);
await evaluate("document.querySelector('.switch__input').click()");
await sleep(200);
await evaluate("document.querySelector('.watch-actions .btn--primary').click()");
await waitFor("document.querySelector('.watch-state')?.textContent.includes('Watching 1 folder')", { label: "watch active" });
await sleep(500);
report.watchApplyEnabled = await evaluate("!document.querySelector('.watch-actions .btn--primary').disabled");
report.watchSummary = await evaluate("document.querySelector('.exclusions-summary__text')?.textContent ?? null");
fs.writeFileSync(path.join(project, "live-project.jpg"), "x".repeat(1024));
fs.writeFileSync(path.join(root, "inbox", "live-inbox.jpg"), "x".repeat(1024));
for (let i = 0; i < 100; i++) {
  if (fs.existsSync(path.join(root, "Images", "live-inbox.jpg"))) break;
  await sleep(200);
}
await sleep(800);
report.watch = {
  inboxMoved: fs.existsSync(path.join(root, "Images", "live-inbox.jpg")),
  projectUntouched: fs.existsSync(path.join(project, "live-project.jpg")),
  feed: await evaluate("Array.from(document.querySelectorAll('.watch-event')).slice(0, 4).map((r) => r.textContent.replace(/\\s+/g, ' ').trim())"),
};
shot("exclusions-watch.png");
await evaluate("document.querySelector('.watch-actions .btn--ghost').click()");
await waitFor("document.querySelector('.watch-state')?.textContent === 'Off'", { label: "watch stopped" });
await sleep(400);

// Remove the exclusion and save settings.
await evaluate(`document.querySelector('.nav-item[data-screen="rules"]').click()`);
await waitFor("document.querySelectorAll('.exclusions__row').length > 0", { label: "rules exclusion" });
await sleep(400);
await evaluate("document.querySelector('.exclusions__remove').click()");
await waitFor("!document.querySelectorAll('.rules-status')[1].hidden", { label: "settings dirty" });
await evaluate("document.querySelector('.rules-settings .btn--primary').click()");
await waitFor("document.querySelectorAll('.rules-status')[1].hidden", { label: "settings saved" });
await sleep(500);
report.removed = (await invoke("config_load")).settings.extraProtected;
report.emptyState = await evaluate("document.querySelector('.exclusions__empty')?.textContent ?? null");

// A parent scan now sees the project files again.
await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await waitFor("!document.querySelector('.exclusions-summary__text').textContent.includes('Loading')", { label: "summary after removal" });
report.summaryAfterRemoval = await evaluate("document.querySelector('.exclusions-summary__text')?.textContent ?? null");
await evaluate(`(() => { const i = document.getElementById('org-path'); i.value = ${JSON.stringify(root)}; i.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.org-source__scan').click(); return true; })()`);
await waitFor("Boolean(document.querySelector('.plan-row'))", { label: "rows after removal" });
await sleep(400);
report.rowsAfterRemoval = await evaluate("Array.from(document.querySelectorAll('.plan-row')) .map((tr) => Array.from(tr.querySelectorAll('.path__name')).map((n) => n.textContent))");
report.projectReappeared = report.rowsAfterRemoval.some((names) => names.some((n) => n.includes("main.rs") || n.includes("README.md")));
shot("exclusions-after-removal.png");

// Clean state for the dev app.
await invoke("watch_apply", { settings: { enabled: false, folders: [], debounceSecs: 1 } });
resize(980, 640);
await sleep(900);
await evaluate(`document.querySelector('.nav-item[data-screen="rules"]').click()`);
await sleep(900);
report.layout980 = await evaluate(`(() => {
  const screen = document.getElementById('screen');
  const block = document.querySelector('.exclusions');
  return { overflowX: screen.scrollWidth > screen.clientWidth + 1, blockWidth: block ? Math.round(block.getBoundingClientRect().width) : null, client: screen.clientWidth };
})()`);
shot("exclusions-980.png");
resize(1240, 840);
await sleep(400);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
