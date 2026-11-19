// Shell verification over the WebView2 DevTools protocol.
// Requires the app to run with:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222"
// Usage: node scripts/cdp-shell-check.mjs

const PORT = 9222;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function pageTarget() {
  for (let i = 0; i < 30; i++) {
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

const target = await pageTarget();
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
  if (msg.method === "Runtime.consoleAPICalled") {
    const type = msg.params.type;
    if (type === "error" || type === "warning" || type === "assert") {
      const text = (msg.params.args ?? [])
        .map((a) => a.value ?? a.description ?? a.type)
        .join(" ");
      problems.push(`console.${type}: ${text}`);
    }
  }
  if (msg.method === "Log.entryAdded" && msg.params.entry.level === "error") {
    problems.push(`log: ${msg.params.entry.text} ${msg.params.entry.url ?? ""}`);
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
    throw new Error(reply.result.exceptionDetails.text ?? "evaluation failed");
  }
  return reply.result?.result?.value;
};

await send("Runtime.enable");
await send("Log.enable");
await sleep(600);

const report = {};

report.url = await evaluate("window.location.href");
report.title = await evaluate("document.title");
report.tauriGlobal = await evaluate("typeof window.__TAURI__");
report.captionButtons = await evaluate(
  "Array.from(document.querySelectorAll('.winbtn')).map(b => b.getAttribute('aria-label'))",
);
report.dragStrip = await evaluate(
  "document.querySelector('.titlebar__drag')?.hasAttribute('data-tauri-drag-region') ?? false",
);
report.tnumRule = await evaluate(
  "Array.from(document.styleSheets).some(s => { try { return Array.from(s.cssRules).some(r => r.selectorText === '.tnum'); } catch { return false; } })",
);
report.radiusBefore = await evaluate(
  "getComputedStyle(document.querySelector('.shell')).borderTopLeftRadius",
);
report.maximizedBefore = await evaluate(
  "document.body.classList.contains('maximized')",
);

// Maximize through the same API the caption button uses, then check state.
await evaluate("window.__TAURI__.window.getCurrentWindow().toggleMaximize()");
await sleep(900);
report.maximizedAfter = await evaluate(
  "window.__TAURI__.window.getCurrentWindow().isMaximized()",
);
report.bodyMaximizedClass = await evaluate(
  "document.body.classList.contains('maximized')",
);
report.radiusMaximized = await evaluate(
  "getComputedStyle(document.querySelector('.shell')).borderTopLeftRadius",
);

// Restore.
await evaluate("window.__TAURI__.window.getCurrentWindow().toggleMaximize()");
await sleep(900);
report.maximizedRestored = await evaluate(
  "window.__TAURI__.window.getCurrentWindow().isMaximized()",
);
report.bodyClassRestored = await evaluate(
  "document.body.classList.contains('maximized')",
);

// The persistence of window controls: click Close would exit the app, so only
// assert that the handlers are attached by checking the elements are enabled.
report.buttonsEnabled = await evaluate(
  "Array.from(document.querySelectorAll('.winbtn')).every(b => !b.disabled)",
);

await sleep(400);
report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
