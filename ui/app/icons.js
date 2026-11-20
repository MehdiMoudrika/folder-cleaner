// Inline SVG icons built with createElementNS. No innerHTML, no emoji.
// 24x24 viewBox, 1.5px stroke, currentColor so a parent can tint them.

const NS = "http://www.w3.org/2000/svg";

const ICONS = {
  dashboard: [
    ["rect", { x: 3, y: 3, width: 7, height: 7, rx: 2 }],
    ["rect", { x: 14, y: 3, width: 7, height: 7, rx: 2 }],
    ["rect", { x: 3, y: 14, width: 7, height: 7, rx: 2 }],
    ["rect", { x: 14, y: 14, width: 7, height: 7, rx: 2 }],
  ],
  organize: [
    ["path", { d: "M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" }],
    ["path", { d: "M3 11h18" }],
  ],
  cleanup: [
    ["path", { d: "M11 3l1.5 4.1L16.5 8.5 12.4 10 11 14l-1.5-4L5.5 8.5l4-1.4L11 3Z" }],
    ["path", { d: "M18 14l.9 2.4 2.4.9-2.4.9-.9 2.4-.9-2.4-2.4-.9 2.4-.9.9-2.4Z" }],
  ],
  filetypes: [
    ["path", { d: "M6 3h7l5 5v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z" }],
    ["path", { d: "M13 3v5h5" }],
    ["path", { d: "M8 13h8M8 17h5" }],
  ],
  rules: [
    ["path", { d: "M4 7h9M17 7h3M4 12h3M11 12h9M4 17h9M17 17h3" }],
    ["circle", { cx: 15, cy: 7, r: 2 }],
    ["circle", { cx: 9, cy: 12, r: 2 }],
    ["circle", { cx: 15, cy: 17, r: 2 }],
  ],
  history: [
    ["circle", { cx: 12, cy: 12, r: 9 }],
    ["path", { d: "M12 7v5l3.5 2" }],
  ],
  watch: [
    ["path", { d: "M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6Z" }],
    ["circle", { cx: 12, cy: 12, r: 2.5 }],
  ],
  search: [
    ["circle", { cx: 11, cy: 11, r: 6.5 }],
    ["path", { d: "M16 16l4.5 4.5" }],
  ],
  bell: [
    ["path", { d: "M6 9a6 6 0 0 1 12 0c0 4 1.5 5.5 2 6H4c.5-.5 2-2 2-6Z" }],
    ["path", { d: "M10 19a2 2 0 0 0 4 0" }],
  ],
  folder: [
    ["path", { d: "M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z" }],
  ],
  file: [
    ["path", { d: "M7 3h7l4 4v14H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z" }],
    ["path", { d: "M14 3v4h4" }],
  ],
  power: [
    ["path", { d: "M12 3v9" }],
    ["path", { d: "M7 6.5a8 8 0 1 0 10 0" }],
  ],
  alert: [
    ["path", { d: "M12 4l9 16H3l9-16Z" }],
    ["path", { d: "M12 10v4M12 17.2v.3" }],
  ],
  close: [
    ["path", { d: "M6 6l12 12" }],
    ["path", { d: "M18 6 6 18" }],
  ],
  trash: [
    ["path", { d: "M4 7h16" }],
    ["path", { d: "M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2" }],
    ["path", { d: "M6 7l1 12.2A1.8 1.8 0 0 0 8.8 21h6.4a1.8 1.8 0 0 0 1.8-1.8L18 7" }],
    ["path", { d: "M10 11v6M14 11v6" }],
  ],
  up: [["path", { d: "M6 14l6-6 6 6" }]],
  down: [["path", { d: "M6 10l6 6 6-6" }]],
  filter: [["path", { d: "M4 5h16l-6.5 8v6l-3 1v-7L4 5Z" }]],
  undo: [
    ["path", { d: "M9 14 4 9l5-5" }],
    ["path", { d: "M4 9h9a6 6 0 0 1 0 12h-3" }],
  ],
  stop: [["rect", { x: 6, y: 6, width: 12, height: 12, rx: 2 }]],
  plus: [
    ["path", { d: "M12 5v14" }],
    ["path", { d: "M5 12h14" }],
  ],
  check: [["path", { d: "M4 12.5l5 5L20 6.5" }]],
  arrow: [["path", { d: "M5 12h14M13 6l6 6-6 6" }]],
};

export function icon(name, { size = 20, strokeWidth = 1.5 } = {}) {
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", String(strokeWidth));
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  for (const [tag, attrs] of ICONS[name] ?? []) {
    const node = document.createElementNS(NS, tag);
    for (const [key, value] of Object.entries(attrs)) {
      node.setAttribute(key, String(value));
    }
    svg.appendChild(node);
  }
  return svg;
}
