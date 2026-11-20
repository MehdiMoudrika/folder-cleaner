// Small shared UI helpers used by every screen. DOM only: callers pass text,
// never markup, so filenames cannot inject anything.

export function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

export function screenHeader(title, subtitle) {
  const header = el("header", "screen-header");
  header.appendChild(el("h1", "screen-header__title", title));
  if (subtitle) header.appendChild(el("p", "screen-header__subtitle", subtitle));
  return header;
}

export function card(className = "") {
  return el("section", `card ${className}`.trim());
}

export function emptyState({ title, body, actionLabel, onAction }) {
  const box = el("div", "empty-state");
  box.appendChild(el("p", "empty-state__title", title));
  if (body) box.appendChild(el("p", "empty-state__body", body));
  if (actionLabel && onAction) {
    const action = el("button", "btn btn--primary", actionLabel);
    action.type = "button";
    action.addEventListener("click", onAction);
    box.appendChild(action);
  }
  return box;
}

export function chip(label, kind = "neutral") {
  const node = el("span", `chip chip--${kind}`);
  node.appendChild(el("span", "chip__text", label));
  return node;
}

export function formatNumber(value) {
  return new Intl.NumberFormat().format(Number(value) || 0);
}

export function formatBytes(bytes) {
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

/// Two-line path label: file name on top, parent folder underneath. The full
/// path stays in the title, so nothing on screen is the only copy.
export function pathCell(value, { muted = false } = {}) {
  const text = String(value ?? "");
  const cut = Math.max(text.lastIndexOf("\\"), text.lastIndexOf("/"));
  const name = cut >= 0 ? text.slice(cut + 1) : text;
  const dir = cut >= 0 ? text.slice(0, cut) : "";
  const cell = el("span", `path${muted ? " path--muted" : ""}`);
  cell.title = text;
  cell.appendChild(el("span", "path__name", name || text));
  if (dir) cell.appendChild(el("span", "path__dir", dir));
  return cell;
}
