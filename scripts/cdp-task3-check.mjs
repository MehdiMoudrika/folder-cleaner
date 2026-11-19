// Task 3 shell verification: navigation, active state, menus, keyboard.
// Requires WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222.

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
      // not up yet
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
    throw new Error(String(details.exception?.value ?? details.text));
  }
  return reply.result?.result?.value;
};

await send("Runtime.enable");
await sleep(600);

const report = {};
report.navLabels = await evaluate(
  "Array.from(document.querySelectorAll('.nav-item')).map(b => b.textContent.trim())",
);
report.profileName = await evaluate("document.getElementById('profile-name').textContent");
report.profileMachine = await evaluate("document.getElementById('profile-machine').textContent");
report.statusValue = await evaluate("document.getElementById('status-watch').textContent");
report.searchPlaceholder = await evaluate(
  "document.querySelector('.search__input').getAttribute('placeholder')",
);

const screens = ["dashboard", "organize", "cleanup", "filetypes", "rules", "history", "watch"];
report.navigation = [];

for (const name of screens) {
  await evaluate(`document.querySelector('.nav-item[data-screen="${name}"]').click()`);
  await sleep(350);
  const state = await evaluate(`({
    hash: window.location.hash,
    active: document.querySelector('.nav-item.active')?.dataset.screen ?? null,
    heading: document.querySelector('.screen-header__title')?.textContent ?? null,
    emptyTitle: document.querySelector('.empty-state__title')?.textContent ?? null,
  })`);
  report.navigation.push({ requested: name, ...state });
  execFileSync(
    "powershell",
    ["-ExecutionPolicy", "Bypass", "-File", path.join("scripts", "ui-shot.ps1"), "-Out", `${OUT}/task3-${name}.png`, "-Wait", "0"],
    { stdio: "ignore" },
  );
}

// Menus: open, confirm items, close with Escape.
await evaluate("document.getElementById('bell').click()");
await sleep(200);
report.bellOpen = await evaluate("!document.getElementById('bell-popover').hidden");
report.bellRows = await evaluate(
  "Array.from(document.querySelectorAll('#bell-popover .popover__row')).map(r => r.textContent.trim())",
);
report.bellHasDot = await evaluate("!document.getElementById('bell').querySelector('.iconbtn__dot').hidden");
await evaluate(
  "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))",
);
await sleep(150);
report.bellClosedByEsc = await evaluate("document.getElementById('bell-popover').hidden");

await evaluate("document.getElementById('avatar-button').click()");
await sleep(200);
report.avatarOpen = await evaluate("!document.getElementById('avatar-popover').hidden");
report.avatarItems = await evaluate(
  "Array.from(document.querySelectorAll('#avatar-popover .menu-item')).map(b => b.textContent.trim())",
);
await evaluate(
  "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))",
);
await sleep(150);
report.avatarClosedByEsc = await evaluate("document.getElementById('avatar-popover').hidden");

// Keyboard: focus the body, then Tab through the page with real key events.
async function pressTab() {
  const base = {
    key: "Tab",
    code: "Tab",
    windowsVirtualKeyCode: 9,
    nativeVirtualKeyCode: 9,
  };
  await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base });
  await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
  await sleep(120);
  return evaluate(`(() => {
    const a = document.activeElement;
    if (!a) return null;
    return {
      tag: a.tagName.toLowerCase(),
      cls: a.className,
      label: a.getAttribute('aria-label') || a.textContent.trim().slice(0, 24),
    };
  })()`);
}

await evaluate("document.querySelector('.nav-item[data-screen=\"dashboard\"]').click()");
await sleep(250);
await evaluate("document.activeElement && document.activeElement.blur()");
const tabOrder = [];
for (let i = 0; i < 9; i++) {
  tabOrder.push(await pressTab());
}
report.tabOrder = tabOrder;

report.overflow = await evaluate(`({
  bodyScrollX: document.body.scrollWidth > window.innerWidth,
  sidebarWidth: Math.round(document.querySelector('.sidebar').getBoundingClientRect().width),
  navCount: document.querySelectorAll('.nav-item').length,
})`);

report.consoleProblems = problems;
console.log(JSON.stringify(report, null, 2));
ws.close();
