// Stacks short-lived toasts in the bottom-right corner. textContent only.

const KIND_CLASS = {
  info: "toast--info",
  warn: "toast--warn",
  error: "toast--error",
};

let host = null;

function ensureHost() {
  if (!host) {
    host = document.createElement("div");
    host.className = "toasts";
    host.id = "toasts";
    host.setAttribute("aria-live", "polite");
    document.body.appendChild(host);
  }
  return host;
}

export function toast(message, kind = "info", { timeout = 5200 } = {}) {
  const parent = ensureHost();
  while (parent.childElementCount >= 4) {
    parent.firstElementChild?.remove();
  }

  const node = document.createElement("div");
  node.className = `toast ${KIND_CLASS[kind] ?? KIND_CLASS.info}`;
  node.setAttribute("role", kind === "error" ? "alert" : "status");

  const text = document.createElement("span");
  text.className = "toast__text";
  text.textContent = String(message);
  node.appendChild(text);

  const close = document.createElement("button");
  close.type = "button";
  close.className = "toast__close";
  close.setAttribute("aria-label", "Dismiss notification");
  close.textContent = "x";
  close.addEventListener("click", () => node.remove());
  node.appendChild(close);

  parent.appendChild(node);
  if (timeout > 0) {
    window.setTimeout(() => node.remove(), timeout);
  }
  return node;
}
