// Task 10 verification: dashboard KPIs, hero, charts, timeframe, undo refresh.
// Launch the app first with:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9222"
//
// Phases:
//   empty  - empty data dir: zeroed KPIs, dashed hero, screenshot
//   seed   - create real journals through the normal commands
//   verify - compare DOM against analytics/history, undo one run, screenshots
//   final  - close the window so the process exits
//
// Usage: node scripts/cdp-task10-check.mjs <phase>

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const phase = process.argv[2] ?? "verify";
const smoke = path.join(os.homedir(), "Documents", "fo-task10-smoke");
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
    throw new Error(String(details.exception?.value ?? details.exception?.description ?? details.text));
  }
  return reply.result?.result?.value;
};

await send("Runtime.enable");
await sleep(500);

const invoke = (cmd, args) =>
  evaluate(`window.__TAURI__.core.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args ?? {})})`);

const invokeCh = (cmd, args) =>
  evaluate(
    `window.__TAURI__.core.invoke(${JSON.stringify(cmd)}, Object.assign({}, ${JSON.stringify(
      args ?? {},
    )}, { onProgress: (() => { const ch = new window.__TAURI__.core.Channel(); ch.onmessage = () => {}; return ch; })() }))`,
  );

async function waitFor(expression, { timeout = 15000, label = expression } = {}) {
  const started = Date.now();
  while (Date.now() - started < timeout) {
    const value = await evaluate(expression);
    if (value) return value;
    await sleep(200);
  }
  throw new Error(`timed out waiting for ${label}`);
}

function shot(name, wait = 1) {
  execFileSync(
    "powershell",
    ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "ui-shot.ps1"), "-Out", `${OUT}/${name}`, "-Wait", String(wait)],
    { stdio: "ignore" },
  );
}

function resize(width, height) {
  execFileSync(
    "powershell",
    ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "window-resize.ps1"), "-Width", String(width), "-Height", String(height)],
    { stdio: "ignore" },
  );
}

const fmt = (value) => new Intl.NumberFormat().format(Number(value) || 0);
function bytesFmt(bytes) {
  const value = Number(bytes) || 0;
  if (value < 1024) return `${value} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let index = -1;
  let scaled = value;
  while (scaled >= 1024 && index < units.length - 1) {
    scaled /= 1024;
    index += 1;
  }
  return `${scaled.toFixed(scaled >= 100 ? 0 : scaled >= 10 ? 1 : 2)} ${units[index]}`;
}

const readDom = () =>
  evaluate(`(() => {
    const card = (node) => node ? node.textContent.trim() : null;
    const kpis = Array.from(document.querySelectorAll('.kpi')).map((kpi) => ({
      label: card(kpi.querySelector('.kpi__label')),
      value: card(kpi.querySelector('.kpi__value')),
      delta: card(kpi.querySelector('.kpi__delta')),
      meta: card(kpi.querySelector('.kpi__meta')),
    }));
    return {
      kpis,
      emptyTitle: card(document.querySelector('.dash-empty .empty-state__title')),
      emptyBody: card(document.querySelector('.dash-empty .empty-state__body')),
      heroValue: card(document.querySelector('.hero__value')),
      heroUnit: card(document.querySelector('.hero__unit')),
      legend: Array.from(document.querySelectorAll('.legend__row')).map((row) => ({
        label: card(row.querySelector('.legend__label')),
        value: card(row.querySelector('.legend__value')),
      })),
      legendEmpty: card(document.querySelector('.legend__empty')),
      footer: Array.from(document.querySelectorAll('.hero__footer-item')).map((item) => item.textContent.trim()),
      rings: Array.from(document.querySelectorAll('.ring-card')).map((cardNode) => ({
        name: cardNode.querySelector('.ring-card__name')?.textContent.trim() ?? null,
        meta: cardNode.querySelector('.ring-card__meta')?.textContent.trim() ?? null,
      })),
      svgCharts: document.querySelectorAll('.chart-svg').length,
      dashNote: Boolean(document.querySelector('.dash-note')),
      timeframe: document.querySelector('#screen-filter .select')?.value ?? null,
      loading: document.body.dataset.loading ?? document.querySelector('.dash')?.dataset.loading ?? null,
      profileMachine: document.getElementById('profile-machine')?.textContent ?? null,
      fontReady: document.fonts.check('700 14px "Plus Jakarta Sans"'),
      overflowX: document.body.scrollWidth > window.innerWidth,
      screenOverflowX: (() => {
        const screen = document.getElementById('screen');
        return screen ? screen.scrollWidth > screen.clientWidth + 1 : null;
      })(),
      screenHeight: (() => {
        const screen = document.getElementById('screen');
        return screen ? { client: screen.clientHeight, scroll: screen.scrollHeight } : null;
      })(),
      heroColumns: (() => {
        const hero = document.querySelector('.hero');
        return hero ? getComputedStyle(hero).gridTemplateColumns : null;
      })(),
      kpiColumns: (() => {
        const grid = document.querySelector('.kpi-grid');
        return grid ? getComputedStyle(grid).gridTemplateColumns : null;
      })(),
    };
  })()`);

const report = { phase };

if (phase === "empty") {
  await waitFor("Boolean(document.querySelector('.kpi'))", { label: "KPI cards" });
  await evaluate("document.fonts.ready.then(() => true)");
  await sleep(400);
  report.dom = await readDom();
  report.analytics = await invoke("analytics", { days: 7 });
  shot("task10-empty.png", 1);
}

if (phase === "seed") {
  fs.rmSync(smoke, { recursive: true, force: true });

  const makeTree = (name, files) => {
    const root = path.join(smoke, name);
    fs.mkdirSync(root, { recursive: true });
    for (const [file, size] of files) {
      fs.writeFileSync(path.join(root, file), "x".repeat(size));
    }
    return root;
  };

  const runFolder = async (root) => {
    const scan = await invokeCh("scan_plan", { root });
    const plan = {
      ...scan.plan,
      actions: scan.plan.actions.filter((action) => action.action === "move"),
    };
    const executed = await invokeCh("execute", { plan });
    return { root, scanned: scan.files, planned: plan.actions.length, ...executed };
  };

  const folderA = makeTree("alpha", [
    ["holiday.jpg", 4096],
    ["report.pdf", 8192],
    ["podcast.mp3", 2048],
    ["tool.apk", 16384],
  ]);
  const folderB = makeTree("beta", [
    ["captions.srt", 1024],
    ["archive.torrent", 512],
    ["brand.ttf", 6144],
  ]);
  const folderC = makeTree("gamma", [
    ["movie.mkv", 32768],
    ["bundle.zip", 20480],
  ]);
  const folderD = makeTree("cleanup", [
    ["stale.tmp", 3072],
  ]);
  const folderE = makeTree("watched", []);

  report.runs = [];
  report.runs.push(await runFolder(folderA));
  await sleep(1100);
  report.runs.push(await runFolder(folderB));
  await sleep(1100);
  report.runs.push(await runFolder(folderC));

  // One real recycle through the normal execute path.
  await sleep(1100);
  const junk = path.join(folderD, "stale.tmp");
  const deletePlan = {
    root: folderD,
    createdUtc: new Date().toISOString(),
    conflict: "rename",
    actions: [
      { action: "delete", path: junk, reason: "throwaway smoke file", kind: "temp_leftover" },
    ],
  };
  report.recycledRun = await invokeCh("execute", { plan: deletePlan });
  report.junkExistsAfter = fs.existsSync(junk);

  // One watched move with a real journaled origin.
  await evaluate(
    `window.__watchEvents = []; window.__TAURI__.event.listen("watch://event", (e) => window.__watchEvents.push(e.payload)); true`,
  );
  report.watchApplied = await invoke("watch_apply", {
    settings: { enabled: true, folders: [folderE], debounceSecs: 1 },
  });
  fs.writeFileSync(path.join(folderE, "screenshot.png"), "y".repeat(2048));
  for (let i = 0; i < 40; i++) {
    const events = await evaluate("window.__watchEvents");
    if (events.some((event) => event.kind === "organized")) break;
    await sleep(500);
  }
  report.watchEvents = await evaluate("window.__watchEvents");
  report.watchStopped = await invoke("watch_stop");
  report.history = (await invoke("history")).map((run) => ({
    runId: run.runId,
    status: run.status,
    moves: run.moves,
    recycled: run.recycled,
    origin: run.origin,
    bytes: run.bytes,
  }));
}

if (phase === "verify") {
  await waitFor("Boolean(document.querySelector('.kpi'))", { label: "KPI cards" });
  await evaluate("document.fonts.ready.then(() => true)");
  await sleep(600);

  const before = await invoke("analytics", { days: 7 });
  const historyBefore = await invoke("history");
  const domBefore = await readDom();

  const expected = {
    moves: fmt(before.totals.moves),
    bytes: bytesFmt(before.totals.bytes),
    runs: fmt(before.totals.runs),
    recycled: fmt(before.totals.recycled),
  };
  const categorySum = (before.categories ?? []).reduce((sum, category) => sum + category.moves, 0);
  const dailySum = (before.daily ?? []).reduce((sum, day) => sum + day.moves, 0);
  const historyMoves = historyBefore.reduce((sum, run) => sum + run.moves, 0);
  const historyRuns = historyBefore.length;
  const historyRecycled = historyBefore.reduce((sum, run) => sum + run.recycled, 0);

  report.before = {
    analytics: before,
    dom: domBefore,
    expected,
    checks: {
      kpiMoves: domBefore.kpis[0]?.value === expected.moves,
      kpiBytes: domBefore.kpis[1]?.value === expected.bytes,
      kpiRuns: domBefore.kpis[2]?.value === expected.runs,
      kpiRecycled: domBefore.kpis[3]?.value === expected.recycled,
      deltasFlat: domBefore.kpis.every((kpi) => kpi.delta === "--"),
      movesEqualHistory: before.totals.moves === historyMoves,
      runsEqualHistory: before.totals.runs === historyRuns,
      recycledEqualHistory: before.totals.recycled === historyRecycled,
      categoriesSumMoves: categorySum === before.totals.moves,
      dailySumMoves: dailySum === before.totals.moves,
      dailyLength: before.daily.length === 7,
      bytesComplete: before.bytes_complete === true,
      noSizeNote: domBefore.dashNote === false,
    },
  };

  // 7 -> 30 days: the hero must relabel and the buckets must widen.
  await evaluate(`(() => {
    const select = document.querySelector('#screen-filter .select');
    select.value = '30';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);
  await waitFor("document.querySelector('.hero__unit')?.textContent === 'in 30 days'", {
    label: "30-day range",
  });
  const thirty = await invoke("analytics", { days: 30 });
  report.thirty = {
    dailyLength: thirty.daily.length,
    timeframe: await evaluate("document.querySelector('#screen-filter .select').value"),
    meta: await evaluate("document.querySelector('.kpi__meta').textContent"),
  };

  await evaluate(`(() => {
    const select = document.querySelector('#screen-filter .select');
    select.value = '7';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);
  await waitFor("document.querySelector('.hero__unit')?.textContent === 'in 7 days'", {
    label: "7-day range",
  });

  // Undo the newest still-effective run and watch the KPIs follow.
  const target = historyBefore.find((run) => !run.undone && run.moves > 0);
  report.undoTarget = target;
  report.undoReport = await invokeCh("undo_apply", { runId: target.runId });
  await waitFor(
    `document.querySelector('.kpi:nth-child(1) .kpi__value')?.textContent === ${JSON.stringify(
      fmt(before.totals.moves - target.moves),
    )}`,
    { label: "KPIs to drop after undo" },
  );
  await sleep(500);

  const after = await invoke("analytics", { days: 7 });
  const domAfter = await readDom();
  report.after = {
    totals: after.totals,
    dom: domAfter,
    checks: {
      movesDropped: after.totals.moves === before.totals.moves - target.moves,
      undosRose: after.totals.undos === before.totals.undos + 1,
      kpiMoves: domAfter.kpis[0]?.value === fmt(after.totals.moves),
      kpiUndosInHero: domAfter.footer[2]?.startsWith(fmt(after.totals.undos)),
    },
  };

  // Layout at the design size and at the minimum supported size.
  resize(1240, 840);
  await sleep(900);
  report.layout1240 = await readDom();
  shot("task10-dashboard-1240.png", 1);

  resize(980, 640);
  await sleep(900);
  report.layout980 = await readDom();
  shot("task10-dashboard-980.png", 1);

  resize(1240, 840);
  await sleep(700);
}

if (phase === "final") {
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

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
