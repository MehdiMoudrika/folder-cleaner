// Task 6 verification: catalog screen, search, category filter, override badges.
// Phases: base (no config) -> override (with a temp [filetypes]) -> restored.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const phase = process.argv[2] ?? "base";
const configPath = path.join("target", "debug", "data", "organizer.toml");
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
const invoke = (cmd) => evaluate(`window.__TAURI__.core.invoke(${JSON.stringify(cmd)})`);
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

const report = { phase };
const readRows = () => evaluate(`Array.from(document.querySelectorAll('.catalog-table tbody tr')).map((tr) => {
  const cells = tr.querySelectorAll('td');
  return {
    ext: cells[0]?.textContent ?? null,
    category: cells[1]?.textContent ?? null,
    destination: cells[2]?.textContent ?? null,
    status: tr.querySelector('.chip__text')?.textContent ?? null,
  };
})`);
const setSearch = async (term) => {
  await evaluate(`(() => {
    const input = document.querySelector('.search__input');
    input.value = ${JSON.stringify(term)};
    input.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  await sleep(300);
};
const search = async (term) => {
  await setSearch(term);
  return {
    rows: await readRows(),
    cards: await evaluate(`Array.from(document.querySelectorAll('.category-card')).map((c) => c.querySelector('.category-card__label').textContent)`),
    meta: await evaluate("document.querySelectorAll('.catalog-sub')[1]?.textContent ?? null"),
  };
};

if (phase === "base") {
  // No config: everything resolves from the built-in catalog plus default rules.
  fs.rmSync(configPath, { force: true });
  await invoke("catalog"); // ensure the command works before the screen
  await evaluate(`document.querySelector('.nav-item[data-screen="filetypes"]').click()`);
  await waitFor("document.querySelectorAll('.catalog-table tbody tr').length > 0", { timeout: 20000, label: "catalog rows" });
  await sleep(400);

  report.layout = await evaluate(`(() => {
    const screen = document.getElementById('screen');
    const wrap = document.querySelector('.catalog-table-wrap');
    return {
      screenClient: screen.clientHeight,
      screenScroll: screen.scrollHeight,
      overflowX: screen.scrollWidth > screen.clientWidth + 1,
      tableWrapClient: wrap.clientHeight,
      tableWrapScroll: wrap.scrollHeight,
      categories: document.querySelectorAll('.category-card').length,
      rows: document.querySelectorAll('.catalog-table tbody tr').length,
      categoryMeta: document.querySelectorAll('.catalog-meta')[0]?.textContent ?? null,
      tableMeta: document.querySelectorAll('.catalog-meta')[1]?.textContent ?? null,
      footnote: document.querySelector('.catalog-note')?.textContent.replace(/\\s+/g, ' ').trim() ?? null,
      cardClasses: Array.from(document.querySelectorAll('.category-card')).slice(0, 5).map((c) => c.className),
      firstCards: Array.from(document.querySelectorAll('.category-card')).slice(0, 4).map((c) => ({
        label: c.querySelector('.category-card__label').textContent,
        count: c.querySelector('.category-card__count').textContent,
        dest: c.querySelector('.category-card__dest span').textContent,
      })),
      filterChip: document.querySelectorAll('.filter-chip').length,
    };
  })()`);

  const allRows = await readRows();
  const counts = {};
  for (const row of allRows) counts[row.status] = (counts[row.status] ?? 0) + 1;
  report.statusCounts = counts;

  report.apk = await search("apk");
  report.srt = await search("srt");
  report.torrent = await search("torrent");
  report.jpg = await search("jpg");
  report.labelSearch = await search("Applications");

  // Clear search, then filter by clicking the Images category card.
  await setSearch("");
  await evaluate(`(() => {
    const card = Array.from(document.querySelectorAll('.category-card')).find((c) => c.querySelector('.category-card__label').textContent === 'Images');
    card.click();
    return true;
  })()`);
  await sleep(400);
  report.categoryFilter = {
    pressed: await evaluate("document.querySelector('.category-card[aria-pressed=\"true\"] .category-card__label')?.textContent ?? null"),
    chip: await evaluate("document.querySelector('.filter-chip')?.textContent.trim() ?? null"),
    rows: (await readRows()).slice(0, 3),
    rowCount: await evaluate("document.querySelectorAll('.catalog-table tbody tr').length"),
    imagesCount: await evaluate(`window.__TAURI__.core.invoke('catalog').then((c) => c.entries.filter((e) => e.categoryId === 'images').length)`),
  };
  // Toggle it off again.
  await evaluate("document.querySelector('.category-card[aria-pressed=\"true\"]').click()");
  await sleep(300);
  report.filterCleared = await evaluate("document.querySelectorAll('.catalog-table tbody tr').length");
  report.filterChipAfterClear = await evaluate("document.querySelectorAll('.filter-chip').length");

  shot("task6-filetypes.png", 1);

  // Temporary override config; the runner restarts before the next phase.
  fs.mkdirSync(path.dirname(configPath), { recursive: true });
  fs.writeFileSync(configPath, '[filetypes]\nsrt = "Subtitles"\ntorrent = ""\n');
  report.wroteConfig = fs.readFileSync(configPath, "utf8");
}

if (phase === "override") {
  report.configOnDisk = fs.existsSync(configPath) ? fs.readFileSync(configPath, "utf8") : null;
  await evaluate(`document.querySelector('.nav-item[data-screen="filetypes"]').click()`);
  await waitFor("document.querySelectorAll('.catalog-table tbody tr').length > 0", { timeout: 20000, label: "catalog rows" });
  await sleep(400);

  report.srt = await search("srt");
  report.torrent = await search("torrent");
  report.jpg = await search("jpg");
  report.apk = await search("apk");
  shot("task6-overrides.png", 1);

  fs.rmSync(configPath, { force: true });
  report.removedConfig = !fs.existsSync(configPath);
}

if (phase === "restored") {
  report.configGone = !fs.existsSync(configPath);
  await evaluate(`document.querySelector('.nav-item[data-screen="filetypes"]').click()`);
  await waitFor("document.querySelectorAll('.catalog-table tbody tr').length > 0", { timeout: 20000, label: "catalog rows" });
  await sleep(400);

  report.srt = await search("srt");
  report.torrent = await search("torrent");
  await setSearch("");
  await sleep(300);

  resize(980, 640);
  await sleep(900);
  report.layout980 = await evaluate(`(() => {
    const screen = document.getElementById('screen');
    const wrap = document.querySelector('.catalog-table-wrap');
    return {
      overflowX: screen.scrollWidth > screen.clientWidth + 1,
      client: screen.clientHeight,
      scroll: screen.scrollHeight,
      tableWrapClient: wrap.clientHeight,
      tableWrapScroll: wrap.scrollHeight,
    };
  })()`);
  shot("task6-980.png", 1);
  resize(1240, 840);
  await sleep(500);
}

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
