// Task 7 verification: ordered rules, validating save, settings save.
// Phases: base -> persisted (restart between phases).
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const PORT = 9222;
const OUT = "target/ui-shots";
const phase = process.argv[2] ?? "base";
const configPath = path.join("target", "debug", "data", "organizer.toml");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const hashFile = () => (fs.existsSync(configPath) ? createHash("sha256").update(fs.readFileSync(configPath)).digest("hex") : null);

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
async function waitFor(expression, { timeout = 15000, label = expression } = {}) {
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

const readRules = () => evaluate(`Array.from(document.querySelectorAll('.rule-card')).map((card) => ({
  index: card.querySelector('.rule-index')?.textContent ?? null,
  name: card.querySelector('[data-field="name"]')?.value ?? null,
  extensions: card.querySelector('[data-field="extensions"]')?.value ?? null,
  destination: card.querySelector('[data-field="destination"]')?.value ?? null,
  conditionsOpen: !card.querySelector('.rule-conditions')?.hidden,
  error: card.querySelector('.rule-error')?.textContent ?? null,
}))`);
const ruleNames = async () => (await readRules()).map((r) => r.name);
const rulesDirty = () => evaluate("!document.querySelectorAll('.rules-status')[0].hidden");
const settingsDirty = () => evaluate("!document.querySelectorAll('.rules-status')[1].hidden");
const saveRules = async () => {
  await evaluate("document.querySelector('.rules-card .btn--primary').click()");
};
const waitRulesSaved = () => waitFor("document.querySelectorAll('.rules-status')[0].hidden", { label: "rules saved" });
const configRules = async () => (await invoke("config_load")).rules.map((r) => r.name);

const report = { phase };

await evaluate(`document.querySelector('.nav-item[data-screen="rules"]').click()`);
await waitFor("document.querySelectorAll('.rule-card').length > 0", { label: "rule cards" });
await sleep(400);

report.initial = {
  names: await ruleNames(),
  count: await evaluate("document.querySelector('.rules-count').textContent"),
  settings: await evaluate(`({
    includeHidden: document.querySelector('[data-setting="includeHidden"]').checked,
    includeSystem: document.querySelector('[data-setting="includeSystem"]').checked,
    protectSystem: document.querySelector('[data-setting="protectSystem"]').checked,
    conflict: document.querySelector('.settings-grid select').value,
    extra: document.querySelector('.textarea').value,
  })`),
  saveDisabled: {
    rules: await evaluate("document.querySelector('.rules-card .btn--primary').disabled"),
    settings: await evaluate("document.querySelector('.rules-settings .btn--primary').disabled"),
  },
};

if (phase === "base") {
  report.configBefore = fs.existsSync(configPath);
  shot("task7-rules.png", 1);

  // Move the first rule down one slot.
  await evaluate(`document.querySelectorAll('.rule-card')[0].querySelector('[data-action="down"]').click()`);
  await sleep(300);
  report.reordered = {
    names: await ruleNames(),
    dirty: await rulesDirty(),
    saveDisabled: await evaluate("document.querySelector('.rules-card .btn--primary').disabled"),
  };

  await saveRules();
  await waitRulesSaved();
  await sleep(400);
  report.saved = {
    names: await configRules(),
    fileExists: fs.existsSync(configPath),
    hash: hashFile(),
    toast: await evaluate("Array.from(document.querySelectorAll('.toast__text')).map((t) => t.textContent)"),
    dirty: await rulesDirty(),
  };
}

if (phase === "persisted") {
  report.configOrderAfterRestart = await configRules();
  report.orderFromDiskMatches = (await ruleNames()).join("|") === (await configRules()).join("|");

  // Invalid regex in the Images rule.
  const hashBefore = hashFile();
  const openImages = await evaluate(`(() => {
    const card = Array.from(document.querySelectorAll('.rule-card')).find((c) => c.querySelector('[data-field="name"]').value === 'Images');
    if (!card) return false;
    const toggle = card.querySelector('.rule-conditions-toggle');
    if (card.querySelector('.rule-conditions').hidden) toggle.click();
    const input = card.querySelector('[data-field="nameRegex"]');
    input.value = '[';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  report.openedImages = openImages;
  await sleep(300);
  report.beforeInvalidSave = { dirty: await rulesDirty(), hash: hashBefore };

  await saveRules();
  await waitFor("Boolean(document.querySelector('.rule-error'))", { label: "rule error" });
  await sleep(500);
  report.invalidSave = {
    error: await evaluate("document.querySelector('.rule-error')?.textContent ?? null"),
    cardHasError: await evaluate("Boolean(document.querySelector('.rule-card--error'))"),
    focusedField: await evaluate("document.activeElement?.dataset?.field ?? null"),
    focusedCard: await evaluate("document.activeElement?.closest('.rule-card')?.querySelector('[data-field=\"name\"]')?.value ?? null"),
    toast: await evaluate("Array.from(document.querySelectorAll('.toast__text')).map((t) => t.textContent)"),
    hashBefore,
    hashAfter: hashFile(),
    unchanged: hashFile() === hashBefore,
    configRules: await configRules(),
    dirty: await rulesDirty(),
    screenshot: true,
  };
  shot("task7-error.png", 1);

  // Clear the regex, move the reordered rule back, save.
  await evaluate(`(() => {
    const card = Array.from(document.querySelectorAll('.rule-card')).find((c) => c.querySelector('[data-field="name"]').value === 'Images');
    const input = card.querySelector('[data-field="nameRegex"]');
    input.value = '';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  await sleep(200);
  await evaluate(`(() => {
    const card = Array.from(document.querySelectorAll('.rule-card')).find((c) => c.querySelector('[data-field="name"]').value === 'Executables');
    card.querySelector('[data-action="up"]').click();
    return true;
  })()`);
  await sleep(300);
  report.restoredOrderBeforeSave = await ruleNames();
  await saveRules();
  await waitRulesSaved();
  await sleep(400);
  report.restoredOrder = {
    names: await ruleNames(),
    config: await configRules(),
    dirty: await rulesDirty(),
  };

  // Settings: change, save, verify, revert, save.
  await evaluate(`(() => {
    document.querySelector('[data-setting="includeHidden"]').click();
    const select = document.querySelector('.settings-grid select');
    select.value = 'skip';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    const area = document.querySelector('.textarea');
    area.value = 'C:\\\\Do not touch';
    area.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  await sleep(300);
  report.settingsDirty = await settingsDirty();
  await evaluate("document.querySelector('.rules-settings .btn--primary').click()");
  await waitFor("document.querySelectorAll('.rules-status')[1].hidden", { label: "settings saved" });
  await sleep(400);
  report.settingsSaved = {
    fromDisk: (await invoke("config_load")).settings,
    dom: await evaluate(`({
      includeHidden: document.querySelector('[data-setting="includeHidden"]').checked,
      conflict: document.querySelector('.settings-grid select').value,
      extra: document.querySelector('.textarea').value,
    })`),
    dirty: await settingsDirty(),
  };

  // Revert settings.
  await evaluate(`(() => {
    document.querySelector('[data-setting="includeHidden"]').click();
    const select = document.querySelector('.settings-grid select');
    select.value = 'rename';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    const area = document.querySelector('.textarea');
    area.value = '';
    area.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  })()`);
  await sleep(300);
  await evaluate("document.querySelector('.rules-settings .btn--primary').click()");
  await waitFor("document.querySelectorAll('.rules-status')[1].hidden", { label: "settings reverted" });
  await sleep(400);
  report.settingsReverted = {
    fromDisk: (await invoke("config_load")).settings,
    dom: await evaluate(`({
      includeHidden: document.querySelector('[data-setting="includeHidden"]').checked,
      conflict: document.querySelector('.settings-grid select').value,
      extra: document.querySelector('.textarea').value,
    })`),
  };

  await evaluate("document.querySelector('.rules-settings').scrollIntoView({ block: 'nearest' })");
  await sleep(400);
  shot("task7-settings.png", 1);

  resize(980, 640);
  await sleep(900);
  await evaluate("document.getElementById('screen').scrollTop = 0");
  await sleep(300);
  report.layout980 = await evaluate(`(() => {
    const screen = document.getElementById('screen');
    return { overflowX: screen.scrollWidth > screen.clientWidth + 1, client: screen.clientHeight, scroll: screen.scrollHeight };
  })()`);
  shot("task7-980.png", 1);
  resize(1240, 840);
  await sleep(400);
}

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
