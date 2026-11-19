// Task 2 verification over the WebView2 DevTools protocol.
// Launch the app first with:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222"
//
// Phases:
//   main    - commands, organize round-trip, undo, watch, close-to-tray
//   restore - after a second instance was launched; check focus and stop watching
//   final   - confirm the window closes once nothing is watching
//
// Usage: node scripts/cdp-task2-check.mjs <phase> <smoke-dir>

import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const phase = process.argv[2] ?? "main";
const smoke = process.argv[3] ?? path.join(os.homedir(), "Documents", "fo-task2-smoke");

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
  if (msg.method === "Runtime.consoleAPICalled") {
    if (["error", "warning", "assert"].includes(msg.params.type)) {
      problems.push(
        `console.${msg.params.type}: ` +
          (msg.params.args ?? []).map((a) => a.value ?? a.description ?? a.type).join(" "),
      );
    }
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
    const reason =
      details.exception?.description ?? details.exception?.value ?? details.text;
    throw new Error(String(reason ?? "evaluation failed"));
  }
  return reply.result?.result?.value;
};

await send("Runtime.enable");
await sleep(400);

const report = { phase };
const invoke = (cmd, args) =>
  evaluate(
    `window.__TAURI__.core.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args ?? {})})`,
  );

if (phase === "main") {
  // 1. Honest zeros before any run. The data dir starts empty on a fresh exe.
  report.emptyAnalytics = (await invoke("analytics", { days: 7 })).totals;
  report.emptyHistory = (await invoke("history")).length;
  report.watchInitial = await invoke("watch_status");

  // 2. Catalog covers far more than the built-in rules.
  const catalog = await invoke("catalog");
  report.catalog = {
    categories: catalog.categories.length,
    extensions: catalog.totalExtensions,
    apk: catalog.entries.find((e) => e.extension === "apk")?.destination,
    srt: catalog.entries.find((e) => e.extension === "srt")?.destination,
    torrent: catalog.entries.find((e) => e.extension === "torrent")?.destination,
  };

  // 3. Scan -> preview -> execute a throwaway tree.
  fs.rmSync(smoke, { recursive: true, force: true });
  fs.mkdirSync(path.join(smoke, "organize"), { recursive: true });
  const root = path.join(smoke, "organize");
  for (const name of ["a.jpg", "b.pdf", "c.mp3", "d.apk", "e.srt"]) {
    fs.writeFileSync(path.join(root, name), "x".repeat(2048));
  }

  const progress = [];
  const scanChannel = await evaluate(`(() => {
    const ch = new window.__TAURI__.core.Channel();
    window.__scanProgress = [];
    ch.onmessage = (p) => window.__scanProgress.push(p);
    return true;
  })()`);
  const scan = await evaluate(
    `window.__TAURI__.core.invoke("scan_plan", { root: ${JSON.stringify(root)}, onProgress: (() => { const ch = new window.__TAURI__.core.Channel(); ch.onmessage = (p) => window.__scanProgress.push(p); return ch; })() })`,
  );
  progress.push(...(await evaluate("window.__scanProgress")));
  report.scan = {
    files: scan.files,
    moves: scan.plan.actions.filter((a) => a.action === "move").length,
    conflict: scan.plan.conflict,
    progress,
    scanChannel,
  };

  // Untick the first move to prove the DTO round-trip is editable.
  const selected = [];
  let dropped = false;
  for (const action of scan.plan.actions) {
    if (action.action !== "move") continue;
    if (!dropped) {
      dropped = true;
      continue;
    }
    selected.push(action);
  }
  const plan = { ...scan.plan, actions: selected };
  report.preview = await evaluate(
    `window.__TAURI__.core.invoke("preview", { plan: ${JSON.stringify(plan)} })`,
  );

  report.executed = await evaluate(
    `window.__TAURI__.core.invoke("execute", { plan: ${JSON.stringify(plan)}, onProgress: (() => { const ch = new window.__TAURI__.core.Channel(); window.__execProgress = []; ch.onmessage = (p) => window.__execProgress.push(p); return ch; })() })`,
  );
  report.execProgress = await evaluate("window.__execProgress");
  report.afterExecute = fs.readdirSync(root).sort();
  report.movedDirs = ["Images", "Documents", "Audio", "Apps", "Subtitles"]
    .map((dir) => [dir, fs.existsSync(path.join(root, dir)) && fs.readdirSync(path.join(root, dir))]);

  const history = await invoke("history");
  report.history = history.map((h) => ({
    runId: h.runId,
    status: h.status,
    moves: h.moves,
    origin: h.origin,
  }));

  // 4. Undo that run and confirm files come back.
  const runId = report.executed.runId;
  report.undoPreview = await invoke("undo_preview", { runId });
  report.undone = await evaluate(
    `window.__TAURI__.core.invoke("undo_apply", { runId: ${JSON.stringify(runId)}, onProgress: (() => { const ch = new window.__TAURI__.core.Channel(); ch.onmessage = () => {}; return ch; })() })`,
  );
  report.afterUndo = fs.readdirSync(root).sort();
  report.historyAfterUndo = (await invoke("history")).map((h) => ({
    runId: h.runId,
    status: h.status,
    moves: h.moves,
  }));

  // 5. Watch: start, drop a file, wait for the live event.
  const watchDir = path.join(smoke, "watch");
  fs.mkdirSync(watchDir, { recursive: true });
  await evaluate(
    `window.__watchEvents = []; window.__TAURI__.event.listen("watch://event", (e) => window.__watchEvents.push(e.payload)); true`,
  );
  report.watchApplied = await invoke("watch_apply", {
    settings: { enabled: true, folders: [watchDir], debounceSecs: 1 },
  });
  fs.writeFileSync(path.join(watchDir, "live.jpg"), "y".repeat(512));
  for (let i = 0; i < 40; i++) {
    const events = await evaluate("window.__watchEvents");
    if (events.some((e) => e.kind === "organized")) break;
    await sleep(500);
  }
  report.watchEvents = await evaluate("window.__watchEvents");
  report.watchMoved = fs.existsSync(path.join(watchDir, "Images", "live.jpg"));
}

if (phase === "close") {
  await evaluate("window.__TAURI__.window.getCurrentWindow().close()");
}

if (phase === "restore") {
  report.watchStatus = await invoke("watch_status");
  report.watchStopped = await invoke("watch_stop");
}

if (phase === "final") {
  // Closing destroys the webview, so this evaluation never settles. Send it
  // and leave; the shell waits for the process to exit.
  ws.send(
    JSON.stringify({
      id: ++nextId,
      method: "Runtime.evaluate",
      params: { expression: "window.__TAURI__.window.getCurrentWindow().close()" },
    }),
  );
  await sleep(300);
  process.exit(0);
}

if (phase === "picker-open") {
  // Fire and forget: the native dialog blocks the command, not the page.
  await evaluate(`(() => {
    window.__pickResult = "pending";
    window.__TAURI__.core.invoke("pick_folder").then(
      (v) => { window.__pickResult = ["ok", v]; },
      (e) => { window.__pickResult = ["err", String(e)]; },
    );
    return true;
  })()`);
}

if (phase === "picker-read") {
  report.pickResult = await evaluate("window.__pickResult");
}

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();

