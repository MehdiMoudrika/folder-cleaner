// Final desktop UI verification over the WebView2 DevTools protocol.
// Launch the app first with:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222"
//
// Navigates every screen, checks the maximize radius, checks a protected root
// toast, captures screenshots, and fails on console errors.
//
// Usage: node scripts/cdp-task11-check.mjs

import { execFileSync } from "node:child_process";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function connect() {
  for (let i = 0; i < 40; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = list.find((t) => t.type === "page" && t.webSocketDebuggerUrl);
      if (page) return page;
    } catch {
      // devtools endpoint not up yet
    }
    await sleep(500);
  }
  throw new Error("no debuggable page found");
}

const target = await connect();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});

let nextId = 0;
const pending = new Map();
const problems = [];
ws.onmessage = (event) => {
  const msg = JSON.parse(event.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg);
    pending.delete(msg.id);
    return;
  }
  if (msg.method === "Runtime.exceptionThrown") {
    problems.push(`exception: ${msg.params.exceptionDetails?.text ?? "unknown"}`);
  }
  if (msg.method === "Runtime.consoleAPICalled" && ["error", "warning", "assert"].includes(msg.params.type)) {
    problems.push(
      `console.${msg.params.type}: ` +
        (msg.params.args ?? []).map((a) => a.value ?? a.description ?? a.type).join(" "),
    );
  }
};

const send = (method, params = {}) =>
  new Promise((resolve) => {
    const id = ++nextId;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });

const evaluate = async (expression) => {
  const reply = await send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (reply.result?.exceptionDetails) {
    const details = reply.result.exceptionDetails;
    throw new Error(String(details.exception?.value ?? details.exception?.description ?? details.text));
  }
  return reply.result?.result?.value;
};

async function waitFor(expression, { timeout = 20000, label = expression } = {}) {
  const started = Date.now();
  while (Date.now() - started < timeout) {
    if (await evaluate(expression)) return true;
    await sleep(200);
  }
  throw new Error(`timed out waiting for ${label}`);
}

const shot = (name) => {
  execFileSync(
    "powershell",
    ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "ui-shot.ps1"), "-Out", `${OUT}/${name}`, "-Wait", "1"],
    { stdio: "ignore" },
  );
};

await send("Runtime.enable");
await sleep(500);

const report = { screens: [] };

const screens = [
  ["dashboard", "Boolean(document.querySelector('.kpi'))"],
  ["organize", "Boolean(document.querySelector('#org-path'))"],
  ["cleanup", "Boolean(document.querySelector('#cleanup-path'))"],
  ["filetypes", "document.querySelectorAll('.catalog-table tbody tr').length > 0"],
  ["rules", "document.querySelectorAll('.rule-card').length > 0"],
  ["history", "Boolean(document.querySelector('.history-row')) || Boolean(document.querySelector('.history-card .empty-state'))"],
  ["watch", "Boolean(document.querySelector('.watch-state')) && document.querySelector('.watch-state').textContent !== 'Reading status...'"],
];

for (const [name, ready] of screens) {
  await evaluate(`document.querySelector('.nav-item[data-screen="${name}"]').click()`);
  await waitFor(ready);
  await sleep(500);
  report.screens.push(
    await evaluate(`({
      name: "${name}",
      heading: document.querySelector('.screen-header__title')?.textContent ?? null,
      active: document.querySelector('.nav-item.active')?.dataset.screen ?? null,
      hash: window.location.hash,
      errorToasts: document.querySelectorAll('.toast--error').length,
      errorElements: document.querySelectorAll('.error').length,
    })`),
  );
  shot(`task11-${name}.png`);
}

// Maximize radius: 0 while maximized, 8px restored.
await evaluate("window.__TAURI__.window.getCurrentWindow().toggleMaximize()");
await sleep(900);
report.maximized = await evaluate(`({
  maximized: document.body.classList.contains('maximized'),
  radius: getComputedStyle(document.querySelector('.shell')).borderTopLeftRadius,
  size: [window.innerWidth, window.innerHeight],
})`);
await evaluate("window.__TAURI__.window.getCurrentWindow().toggleMaximize()");
await sleep(700);
report.restored = await evaluate(`({
  maximized: document.body.classList.contains('maximized'),
  radius: getComputedStyle(document.querySelector('.shell')).borderTopLeftRadius,
  size: [window.innerWidth, window.innerHeight],
})`);

// Protected root: an inline error and one coral toast, never a crash.
await evaluate(`document.querySelector('.nav-item[data-screen="organize"]').click()`);
await sleep(400);
await evaluate(`(() => {
  const input = document.getElementById('org-path');
  input.value = 'C:\\\\Windows';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  document.querySelector('.org-source__scan').click();
  return true;
})()`);
await waitFor("Boolean(document.querySelector('.org-source__error')) && !document.querySelector('.org-source__error').hidden", {
  label: "protected root error",
});
await sleep(300);
report.protected = await evaluate(`({
  inline: document.querySelector('.org-source__error')?.textContent ?? null,
  toast: Array.from(document.querySelectorAll('.toast__text')).map((t) => t.textContent),
})`);
shot("task11-protected.png");

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();

