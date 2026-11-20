// Hash router over registered screen renderers. The only writer of `#/name`.

const screens = new Map();
let root = null;
let context = null;
let active = "dashboard";
let onChange = () => {};
let dispose = null;

export const SCREENS = [
  "dashboard",
  "organize",
  "cleanup",
  "filetypes",
  "rules",
  "history",
  "watch",
];

export function register(name, render) {
  screens.set(name, render);
}

export function bind(el, ctx) {
  root = el;
  context = ctx;
}

export function onNavigate(fn) {
  onChange = fn;
}

/// A screen may register one teardown callback. It runs before that screen is
/// replaced, so listeners, observers and open dialogs never outlive it.
export function onLeave(fn) {
  dispose = typeof fn === "function" ? fn : null;
}

export function currentScreen() {
  return active;
}

function closeModals() {
  for (const dialog of document.querySelectorAll("dialog.modal")) {
    try {
      dialog.close();
    } catch {
      // A dialog that is already closed needs no further handling.
    }
    dialog.remove();
  }
}

function render(name) {
  const screen = screens.get(name);
  if (!root || !screen) return;
  active = name;
  if (dispose) {
    const fn = dispose;
    dispose = null;
    try {
      fn();
    } catch (error) {
      console.error("screen teardown failed", error);
    }
  }
  closeModals();
  root.replaceChildren();
  // Reset shell-owned state (nav highlight, search text, filter slot) BEFORE
  // the screen renders, so a screen can install its own filter and search
  // handler without the shell wiping them straight away.
  onChange(name);
  screen(root, context);
  const heading = root.querySelector("h1");
  if (heading) {
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
  }
}

export function go(name) {
  const next = screens.has(name) ? name : "dashboard";
  const hash = `#/${next}`;
  if (window.location.hash === hash) {
    render(next);
    return;
  }
  window.location.hash = hash;
}

export function start(defaultName = "dashboard") {
  const sync = () => {
    const requested = window.location.hash.replace(/^#\//, "");
    const name = screens.has(requested) ? requested : defaultName;
    if (requested && requested !== name) {
      // Unknown or empty hash: rewrite it so the URL always names a screen.
      window.history.replaceState(null, "", `#/${name}`);
    } else if (!requested) {
      window.history.replaceState(null, "", `#/${name}`);
    }
    render(name);
  };
  window.addEventListener("hashchange", sync);
  sync();
  return sync;
}
