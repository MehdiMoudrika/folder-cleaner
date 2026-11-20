// Hand-built SVG charts. Every node comes from createElementNS; there are no
// markup strings, no innerHTML and no chart library. Each chart measures its
// host so strokes stay one pixel wide at any window size.

const NS = "http://www.w3.org/2000/svg";
let counter = 0;

function node(tag, attrs = {}) {
  const element = document.createElementNS(NS, tag);
  for (const [key, value] of Object.entries(attrs)) {
    element.setAttribute(key, String(value));
  }
  return element;
}

function widthOf(host, fallback) {
  const measured = Math.round(host.clientWidth || 0);
  return measured > 40 ? measured : fallback;
}

function chartRoot(host, width, height, label) {
  host.replaceChildren();
  const svg = node("svg", {
    class: "chart-svg",
    viewBox: `0 0 ${width} ${height}`,
    width,
    height,
    role: "img",
    "aria-label": label,
  });
  host.appendChild(svg);
  return svg;
}

function text(svg, { x, y, size, weight = 700, fill = "#6b7280", anchor = "start", content }) {
  const label = node("text", {
    x,
    y,
    "text-anchor": anchor,
    "dominant-baseline": "auto",
    "font-size": size,
    "font-weight": weight,
    fill,
  });
  label.textContent = content;
  svg.appendChild(label);
  return label;
}

function compact(value) {
  const number = Number(value) || 0;
  if (Math.abs(number) < 10000) return new Intl.NumberFormat().format(number);
  return new Intl.NumberFormat(undefined, {
    notation: "compact",
    maximumFractionDigits: 1,
  }).format(number);
}

// ---------------------------------------------------------------- geometry

function polar(cx, cy, radius, degrees) {
  const radians = (degrees * Math.PI) / 180;
  return { x: cx + radius * Math.cos(radians), y: cy + radius * Math.sin(radians) };
}

/// A clockwise arc from `from` (0 = 3 o'clock) sweeping `sweep` degrees.
function arcPath(cx, cy, radius, from, sweep) {
  const clamped = Math.min(359.99, Math.max(0, sweep));
  if (clamped <= 0.01) return "";
  const start = polar(cx, cy, radius, from);
  const end = polar(cx, cy, radius, from + clamped);
  const large = clamped > 180 ? 1 : 0;
  return [
    `M ${start.x.toFixed(2)} ${start.y.toFixed(2)}`,
    `A ${radius} ${radius} 0 ${large} 1 ${end.x.toFixed(2)} ${end.y.toFixed(2)}`,
  ].join(" ");
}

/// Catmull-Rom through the given points, emitted as cubic Bezier segments.
function smoothPath(points) {
  if (points.length === 0) return "";
  const parts = [`M ${points[0].x.toFixed(2)} ${points[0].y.toFixed(2)}`];
  for (let i = 0; i < points.length - 1; i += 1) {
    const p0 = points[i - 1] ?? points[i];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[i + 2] ?? points[i + 1];
    const c1x = p1.x + (p2.x - p0.x) / 6;
    const c1y = p1.y + (p2.y - p0.y) / 6;
    const c2x = p2.x - (p3.x - p1.x) / 6;
    const c2y = p2.y - (p3.y - p1.y) / 6;
    parts.push(
      `C ${c1x.toFixed(2)} ${c1y.toFixed(2)}, ${c2x.toFixed(2)} ${c2y.toFixed(2)}, ` +
        `${p2.x.toFixed(2)} ${p2.y.toFixed(2)}`,
    );
  }
  return parts.join(" ");
}

function gradient(id, color, topOpacity, bottomOpacity) {
  const def = node("linearGradient", { id, x1: 0, y1: 0, x2: 0, y2: 1 });
  def.appendChild(node("stop", { offset: "0%", "stop-color": color, "stop-opacity": topOpacity }));
  def.appendChild(node("stop", { offset: "100%", "stop-color": color, "stop-opacity": bottomOpacity }));
  return def;
}

function glow(id, deviation) {
  const filter = node("filter", {
    id,
    x: "-70%",
    y: "-70%",
    width: "240%",
    height: "240%",
  });
  filter.appendChild(node("feGaussianBlur", { stdDeviation: deviation }));
  return filter;
}

function shortDate(isoDate) {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(isoDate ?? ""));
  if (!match) return String(isoDate ?? "");
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

// ------------------------------------------------------------------- charts

/// Concentric category arcs. `series` is [{label, value, color}]; every arc is
/// a share of `total` so the rings can be compared with each other.
export function radialArcs(host, { series = [], total = 0, size = 188 } = {}) {
  const side = Math.min(size, widthOf(host, size));
  const svg = chartRoot(host, side, side, `Category split, ${total} files`);
  const cx = side / 2;
  const cy = side / 2;
  const top = series.slice(0, 4);
  const outer = side / 2 - 10;
  const step = top.length > 1 ? Math.min(15, (outer - 26) / (top.length - 1)) : 0;

  top.forEach((item, index) => {
    const radius = outer - index * step;
    svg.appendChild(
      node("circle", {
        cx,
        cy,
        r: radius,
        fill: "none",
        stroke: "#eef1f5",
        "stroke-width": 10,
      }),
    );
    if (total > 0 && item.value > 0) {
      svg.appendChild(
        node("path", {
          d: arcPath(cx, cy, radius, -90, (item.value / total) * 359.9),
          fill: "none",
          stroke: item.color,
          "stroke-width": 10,
          "stroke-linecap": "round",
        }),
      );
    }
  });

  const value = node("text", {
    x: cx,
    y: cy,
    "text-anchor": "middle",
    "dominant-baseline": "central",
    "font-size": 30,
    "font-weight": 800,
    fill: "#111827",
    "letter-spacing": "-1.5",
  });
  value.textContent = compact(total);
  svg.appendChild(value);

  text(svg, {
    x: cx,
    y: cy + 21,
    size: 10,
    weight: 700,
    fill: "#6b7280",
    anchor: "middle",
    content: "FILES",
  });
}

/// Daily spline with a soft area fill and a glowing endpoint.
export function spline(host, { points = [], accent = "#0d9488", height = 136 } = {}) {
  const width = widthOf(host, 320);
  const svg = chartRoot(host, width, height, "Daily moves");
  if (points.length === 0) return;

  const pad = { top: 14, right: 14, bottom: 22, left: 8 };
  const innerWidth = width - pad.left - pad.right;
  const innerHeight = height - pad.top - pad.bottom;
  const values = points.map((point) => Number(point.value) || 0);
  const max = Math.max(1, ...values);
  const count = points.length;
  const xAt = (index) =>
    pad.left + (count <= 1 ? innerWidth / 2 : (index / (count - 1)) * innerWidth);
  const yAt = (value) => pad.top + innerHeight - (value / max) * innerHeight * 0.94;

  const grid = node("g", {
    stroke: "#eef1f5",
    "stroke-width": 1,
    "stroke-dasharray": "3 5",
  });
  for (const fraction of [0.25, 0.5, 0.75]) {
    const y = pad.top + innerHeight * fraction;
    grid.appendChild(node("line", { x1: pad.left, y1: y, x2: width - pad.right, y2: y }));
  }
  svg.appendChild(grid);

  const baseline = pad.top + innerHeight;
  svg.appendChild(
    node("line", {
      x1: pad.left,
      y1: baseline,
      x2: width - pad.right,
      y2: baseline,
      stroke: "#e5e7eb",
      "stroke-width": 1,
    }),
  );

  const coords = points.map((point, index) => ({
    x: xAt(index),
    y: yAt(Number(point.value) || 0),
  }));
  const line = smoothPath(coords);
  const first = coords[0];
  const last = coords[coords.length - 1];

  const id = `spline-${++counter}`;
  const defs = node("defs");
  defs.appendChild(gradient(`${id}-fill`, accent, 0.24, 0));
  defs.appendChild(glow(`${id}-glow`, 4.5));
  svg.appendChild(defs);

  svg.appendChild(
    node("path", {
      d: `${line} L ${last.x.toFixed(2)} ${baseline} L ${first.x.toFixed(2)} ${baseline} Z`,
      fill: `url(#${id}-fill)`,
      stroke: "none",
    }),
  );
  svg.appendChild(
    node("path", {
      d: line,
      fill: "none",
      stroke: accent,
      "stroke-width": 2.2,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      filter: `url(#${id}-glow)`,
      opacity: 0.55,
    }),
  );
  svg.appendChild(
    node("path", {
      d: line,
      fill: "none",
      stroke: accent,
      "stroke-width": 2.2,
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
    }),
  );
  svg.appendChild(
    node("circle", {
      cx: last.x,
      cy: last.y,
      r: 8,
      fill: accent,
      opacity: 0.22,
      filter: `url(#${id}-glow)`,
    }),
  );
  svg.appendChild(node("circle", { cx: last.x, cy: last.y, r: 4, fill: "#ffffff" }));
  svg.appendChild(
    node("circle", {
      cx: last.x,
      cy: last.y,
      r: 3.4,
      fill: "#ffffff",
      stroke: accent,
      "stroke-width": 2,
    }),
  );

  if (count <= 3) {
    points.forEach((point, index) => {
      text(svg, {
        x: xAt(index),
        y: height - 6,
        size: 10,
        weight: 600,
        fill: "#6b7280",
        anchor: "middle",
        content: shortDate(point.label),
      });
    });
  } else {
    text(svg, {
      x: pad.left,
      y: height - 6,
      size: 10,
      weight: 600,
      fill: "#6b7280",
      content: shortDate(points[0].label),
    });
    text(svg, {
      x: width - pad.right,
      y: height - 6,
      size: 10,
      weight: 600,
      fill: "#6b7280",
      anchor: "end",
      content: shortDate(points[count - 1].label),
    });
  }
}

/// Equalizer bars, one per day, scaled to the busiest day in the series.
export function sparkbars(host, { values = [], accent = "#0d9488", height = 46 } = {}) {
  const width = widthOf(host, 220);
  const svg = chartRoot(host, width, height, "Activity per day");
  if (values.length === 0) return;

  const maxGap = 2;
  const gap = values.length > 1
    ? Math.max(0, Math.min(maxGap, (width - values.length * 0.75) / (values.length - 1)))
    : 0;
  const barWidth = Math.max(0.5, (width - gap * (values.length - 1)) / values.length);
  const max = Math.max(1, ...values.map((value) => Number(value) || 0));

  values.forEach((raw, index) => {
    const value = Number(raw) || 0;
    if (value <= 0) return;
    const barHeight = Math.max(2, (value / max) * (height - 4));
    svg.appendChild(
      node("rect", {
        x: (index * (barWidth + gap)).toFixed(2),
        y: (height - barHeight).toFixed(2),
        width: barWidth.toFixed(2),
        height: barHeight.toFixed(2),
        rx: Math.min(2, barWidth / 2),
        fill: accent,
        opacity: index === values.length - 1 ? 1 : 0.38 + 0.4 * (value / max),
      }),
    );
  });
}

/// Share ring with a soft radial glow. `value` is a 0..1 fraction.
export function ring(host, { value = 0, color = "#0d9488", label = "", caption = "", size = 92 } = {}) {
  const side = Math.min(size, widthOf(host, size));
  const svg = chartRoot(host, side, side, label);
  const cx = side / 2;
  const cy = side / 2;
  const radius = side / 2 - 8;
  const clamped = Math.max(0, Math.min(1, Number(value) || 0));

  svg.appendChild(
    node("circle", {
      cx,
      cy,
      r: radius,
      fill: "none",
      stroke: "#eef1f5",
      "stroke-width": 8,
    }),
  );

  if (clamped > 0) {
    const id = `ring-${++counter}`;
    const defs = node("defs");
    defs.appendChild(glow(`${id}-glow`, 3.4));
    svg.appendChild(defs);
    svg.appendChild(
      node("path", {
        d: arcPath(cx, cy, radius, -90, clamped * 359.9),
        fill: "none",
        stroke: color,
        "stroke-width": 8,
        "stroke-linecap": "round",
        opacity: 0.35,
        filter: `url(#${id}-glow)`,
      }),
    );
    svg.appendChild(
      node("path", {
        d: arcPath(cx, cy, radius, -90, clamped * 359.9),
        fill: "none",
        stroke: color,
        "stroke-width": 8,
        "stroke-linecap": "round",
      }),
    );
  }

  const number = node("text", {
    x: cx,
    y: cy,
    "text-anchor": "middle",
    "dominant-baseline": "central",
    "font-size": 17,
    "font-weight": 800,
    fill: "#111827",
  });
  number.textContent = compact(caption);
  svg.appendChild(number);
}

/// Stepped sparkline (horizontal, vertical, horizontal) with a soft fill and
/// a dot on every day that has activity.
export function stepped(host, { points = [], accent = "#0d9488", height = 40 } = {}) {
  const width = widthOf(host, 220);
  const svg = chartRoot(host, width, height, "Activity steps");
  if (points.length === 0) return;

  const pad = 5;
  const usableHeight = height - pad * 2;
  const values = points.map((point) => Number(point.value) || 0);
  const max = Math.max(1, ...values);
  const count = points.length;
  const xAt = (index) => (count <= 1 ? width / 2 : pad + (index / (count - 1)) * (width - pad * 2));
  const yAt = (value) => pad + usableHeight - (value / max) * usableHeight * 0.9;

  const commands = [];
  points.forEach((point, index) => {
    const x = xAt(index);
    const y = yAt(values[index]);
    if (index === 0) {
      commands.push(`M ${x.toFixed(2)} ${y.toFixed(2)}`);
      return;
    }
    const previousY = yAt(values[index - 1]);
    commands.push(`L ${x.toFixed(2)} ${previousY.toFixed(2)}`);
    commands.push(`L ${x.toFixed(2)} ${y.toFixed(2)}`);
  });
  const line = commands.join(" ");
  const baseline = height - 2;
  const id = `step-${++counter}`;
  const defs = node("defs");
  defs.appendChild(gradient(`${id}-fill`, accent, 0.2, 0));
  svg.appendChild(defs);

  svg.appendChild(
    node("path", {
      d: `${line} L ${xAt(count - 1).toFixed(2)} ${baseline} L ${xAt(0).toFixed(2)} ${baseline} Z`,
      fill: `url(#${id}-fill)`,
      stroke: "none",
    }),
  );
  svg.appendChild(
    node("path", {
      d: line,
      fill: "none",
      stroke: accent,
      "stroke-width": 1.8,
      "stroke-linejoin": "round",
      "stroke-linecap": "round",
    }),
  );

  values.forEach((value, index) => {
    if (value <= 0) return;
    svg.appendChild(
      node("circle", {
        cx: xAt(index),
        cy: yAt(value),
        r: 2.4,
        fill: "#ffffff",
        stroke: accent,
        "stroke-width": 1.6,
      }),
    );
  });
}
