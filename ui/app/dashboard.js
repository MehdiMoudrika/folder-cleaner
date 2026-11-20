// Dashboard: real journal analytics only. Nothing here invents a number:
// every KPI, arc, spline and ring is derived from `analytics(days)`, and a
// period with no runs renders a dashed empty panel instead of fake charts.

import * as charts from "./charts.js";
import { icon } from "./icons.js";
import { invoke, listen } from "./ipc.js";
import { el, emptyState, formatBytes, formatNumber, screenHeader } from "./ui.js";

// Chart colours. Approved palette only: teal, amber, emerald, cyan, coral.
const COLORS = ["#0d9488", "#f59e0b", "#10b981", "#0891b2", "#ef4444", "#94a3b8"];

const RANGES = [
  [7, "Last 7 days"],
  [30, "Last 30 days"],
  [90, "Last 90 days"],
];

let generation = 0;
let activeUnlisten = null;
let activeObserver = null;

function deltaOf(value, previous) {
  const current = Number(value) || 0;
  if (previous === null || previous === undefined) return { text: "--", tone: "flat" };
  const prior = Number(previous) || 0;
  if (prior === 0) return { text: "--", tone: "flat" };
  const percent = Math.round(((current - prior) / prior) * 100);
  if (percent === 0) return { text: "0%", tone: "flat" };
  return {
    text: `${percent > 0 ? "+" : ""}${percent}%`,
    tone: percent > 0 ? "up" : "down",
  };
}

function plural(count, one, many) {
  return `${formatNumber(count)} ${count === 1 ? one : many}`;
}

function decorated(categories, term) {
  return (categories ?? [])
    .filter((category) => !term || category.label.toLowerCase().includes(term))
    .map((category, index) => ({
      label: category.label,
      moves: Number(category.moves) || 0,
      bytes: Number(category.bytes) || 0,
      color: COLORS[index % COLORS.length],
    }));
}

export function render(root, ctx) {
  const token = ++generation;
  const state = { days: 7, data: null, term: "" };
  let loadSeq = 0;

  root.appendChild(
    screenHeader(
      "Overview",
      "Every number comes from the run journals on this machine. Nothing is sampled.",
    ),
  );
  const body = el("div", "dash");
  root.appendChild(body);

  // ------------------------------------------------------------ timeframe
  const select = el("select", "select");
  select.setAttribute("aria-label", "Timeframe");
  for (const [days, label] of RANGES) {
    const option = el("option", "", label);
    option.value = String(days);
    select.appendChild(option);
  }
  select.value = String(state.days);
  select.addEventListener("change", () => {
    state.days = Number(select.value) || 7;
    void load();
  });
  ctx.setFilter(select);

  ctx.setSearchHandler((term) => {
    state.term = String(term ?? "").trim().toLowerCase();
    if (state.data) draw();
  });

  // ---------------------------------------------------------------- loading
  async function load() {
    const mine = token;
    const seq = ++loadSeq;
    body.dataset.loading = "true";
    try {
      const data = await invoke("analytics", { days: state.days });
      if (mine !== generation || seq !== loadSeq) return;
      state.data = data;
      draw();
    } catch (error) {
      if (mine !== generation || seq !== loadSeq) return;
      body.removeAttribute("data-loading");
      body.replaceChildren(
        emptyState({
          title: "Could not read the run journals",
          body: String(error),
          actionLabel: "Try again",
          onAction: () => void load(),
        }),
      );
      ctx.toast(`Could not load analytics: ${error}`, "error");
    }
  }

  if (activeUnlisten) {
    activeUnlisten();
    activeUnlisten = null;
  }
  listen("op://done", () => {
    if (token === generation) void load();
  })
    .then((unlisten) => {
      if (token !== generation) unlisten();
      else activeUnlisten = unlisten;
    })
    .catch(() => {});

  let lastWidth = 0;
  const observer = new ResizeObserver((entries) => {
    if (token !== generation) {
      observer.disconnect();
      return;
    }
    const width = Math.round(entries[0].contentRect.width);
    if (Math.abs(width - lastWidth) < 12) return;
    lastWidth = width;
    if (state.data) draw();
  });
  observer.observe(body);
  if (activeObserver) activeObserver.disconnect();
  activeObserver = observer;

  // ------------------------------------------------------------------- draw
  function draw() {
    if (token !== generation) return;
    const data = state.data;
    body.removeAttribute("data-loading");
    body.replaceChildren();

    if (!data) {
      body.appendChild(skeleton());
      return;
    }

    const totals = data.totals ?? {};
    const previous = data.previous ?? null;
    const runs = Number(totals.runs) || 0;

    body.appendChild(kpiGrid(totals, previous));
    if (!data.bytes_complete) body.appendChild(sizeNote(data));

    if (runs === 0) {
      body.appendChild(emptyHero(state, ctx));
      return;
    }

    const categories = decorated(data.categories, state.term);
    const hero = buildHero(data, categories);
    body.appendChild(hero.node);
    paintHero(hero, data, categories);

    const bottom = buildBottom(categories, totals);
    body.appendChild(bottom.node);
    paintBottom(bottom, data, categories);
  }

  // ------------------------------------------------------------------ KPIs
  function kpiGrid(totals, previous) {
    const grid = el("div", "kpi-grid");
    const cards = [
      {
        label: "Files organized",
        value: Number(totals.moves) || 0,
        format: formatNumber,
        icon: "organize",
        tone: "teal",
        prior: previous?.moves,
        meta: null,
      },
      {
        label: "Data moved",
        value: Number(totals.bytes) || 0,
        format: formatBytes,
        icon: "file",
        tone: "blue",
        prior: previous?.bytes,
        meta: null,
      },
      {
        label: "Runs",
        value: Number(totals.runs) || 0,
        format: formatNumber,
        icon: "history",
        tone: "amber",
        prior: previous?.runs,
        meta: null,
      },
      {
        label: "Recycled items",
        value: Number(totals.recycled) || 0,
        format: formatNumber,
        icon: "cleanup",
        tone: "rose",
        prior: previous?.recycled,
        meta: `${formatBytes(totals.recycled_bytes)} in the Recycle Bin`,
      },
    ];

    for (const item of cards) {
      const card = el("article", `kpi kpi--${item.tone}`);
      const head = el("div", "kpi__head");
      const badge = el("span", "kpi__badge");
      badge.appendChild(icon(item.icon, { size: 16 }));
      head.append(el("span", "kpi__label", item.label), badge);

      const value = el("strong", "kpi__value", item.format(item.value));
      const foot = el("div", "kpi__foot");
      const delta = deltaOf(item.value, item.prior);
      foot.append(
        el("span", `kpi__delta kpi__delta--${delta.tone}`, delta.text),
        el("span", "kpi__meta", item.meta ?? `vs previous ${state.days} days`),
      );
      card.append(head, value, foot);
      grid.appendChild(card);
    }
    return grid;
  }

  function sizeNote(data) {
    const note = el("div", "dash-note");
    const missing = Number(data.runs_without_size) || 0;
    const clause =
      missing === 1
        ? "1 run predates byte logging"
        : `${formatNumber(missing)} runs predate byte logging`;
    note.appendChild(icon("alert", { size: 16 }));
    note.appendChild(
      el(
        "span",
        "",
        `newer journals record byte sizes: ${clause}, so "Data moved" only counts files with a known size.`,
      ),
    );
    return note;
  }

  // ------------------------------------------------------------ empty hero
  function emptyHero(current, context) {
    const panel = emptyState({
      title: `No runs in the last ${current.days} days`,
      body: `Nothing has been organized in this window yet. Widen the timeframe, or plan a folder to make the first real run.`,
      actionLabel: "Plan a folder",
      onAction: () => context.navigate("organize"),
    });
    panel.classList.add("dash-empty");
    return panel;
  }

  // ------------------------------------------------------------------ hero
  function buildHero(data, categories) {
    const node = el("section", "hero");
    const hosts = {};

    // Column 1: category arcs + legend.
    const arcsColumn = el("div", "hero__col hero__col--arcs");
    arcsColumn.appendChild(el("span", "hero__label", "Categories"));
    hosts.arcs = el("div", "hero__arcs");
    arcsColumn.appendChild(hosts.arcs);
    hosts.legend = el("ul", "legend");
    arcsColumn.appendChild(hosts.legend);

    // Column 2: hero counter + two equalizers.
    const countColumn = el("div", "hero__col hero__col--count");
    countColumn.appendChild(el("span", "hero__label", "Files organized"));
    const counter = el("div", "hero__counter");
    counter.appendChild(el("strong", "hero__value", formatNumber(data.totals.moves)));
    counter.appendChild(el("span", "hero__unit", `in ${state.days} days`));
    countColumn.appendChild(counter);

    const equalizer = el("div", "equalizer");
    for (const [label, key] of [
      ["Moves / day", "moves"],
      ["Bytes / day", "bytes"],
    ]) {
      const row = el("div", "equalizer__row");
      row.appendChild(el("span", "equalizer__label", label));
      hosts[key] = el("div", "chart chart--bars");
      row.appendChild(hosts[key]);
      equalizer.appendChild(row);
    }
    countColumn.appendChild(equalizer);

    // Column 3: daily spline + footer.
    const splineColumn = el("div", "hero__col hero__col--spline");
    splineColumn.appendChild(el("span", "hero__label", "Daily moves"));
    hosts.spline = el("div", "chart chart--spline");
    splineColumn.appendChild(hosts.spline);
    hosts.footer = el("div", "hero__footer");
    splineColumn.appendChild(hosts.footer);

    node.append(arcsColumn, countColumn, splineColumn);
    return { node, hosts };
  }

  function paintHero(hero, data, categories) {
    const daily = data.daily ?? [];
    const total = categories.reduce((sum, category) => sum + category.moves, 0);

    charts.radialArcs(hero.hosts.arcs, {
      series: categories.map((category) => ({
        label: category.label,
        value: category.moves,
        color: category.color,
      })),
      total,
      size: 150,
    });

    hero.hosts.legend.replaceChildren();
    if (categories.length === 0) {
      hero.hosts.legend.appendChild(el("li", "legend__empty", "No categories match."));
    } else {
      for (const category of categories.slice(0, 4)) {
        const row = el("li", "legend__row");
        const dot = el("span", "legend__dot");
        dot.style.background = category.color;
        row.append(
          dot,
          el("span", "legend__label", category.label),
          el("span", "legend__value", formatNumber(category.moves)),
        );
        hero.hosts.legend.appendChild(row);
      }
      if (categories.length > 4) {
        hero.hosts.legend.appendChild(
          el("li", "legend__more", `+${categories.length - 4} more`),
        );
      }
    }

    charts.sparkbars(hero.hosts.moves, {
      values: daily.map((day) => Number(day.moves) || 0),
      accent: COLORS[0],
    });
    charts.sparkbars(hero.hosts.bytes, {
      values: daily.map((day) => Number(day.bytes) || 0),
      accent: COLORS[1],
    });
    charts.spline(hero.hosts.spline, {
      points: daily.map((day) => ({ label: day.date, value: Number(day.moves) || 0 })),
      accent: COLORS[0],
      height: 136,
    });

    hero.hosts.footer.replaceChildren();
    const totals = data.totals ?? {};
    for (const [noun, value, tone] of [
      ["runs", totals.runs, "neutral"],
      ["errors", totals.errors, Number(totals.errors) > 0 ? "coral" : "neutral"],
      ["undos", totals.undos, Number(totals.undos) > 0 ? "amber" : "neutral"],
    ]) {
      const item = el("span", "hero__footer-item");
      item.append(
        el("strong", `hero__footer-value hero__footer-value--${tone}`, formatNumber(value)),
        el("span", "hero__footer-label", Number(value) === 1 ? noun.slice(0, -1) : noun),
      );
      hero.hosts.footer.appendChild(item);
    }
  }

  // ---------------------------------------------------------------- bottom
  function buildBottom(categories, totals) {
    const node = el("div", "dash-bottom");
    const hosts = {};

    const left = el("section", "panel");
    const leftHead = el("header", "panel__head");
    leftHead.append(
      el("h2", "panel__title", "Watch and recycling"),
      el("span", "panel__meta", "whole range"),
    );
    left.appendChild(leftHead);

    const tiles = el("div", "stat-tiles");
    const watchTile = el("article", "stat-tile");
    watchTile.appendChild(el("span", "stat-tile__label", "Watch runs"));
    const watchRow = el("div", "stat-tile__row");
    watchRow.appendChild(el("strong", "stat-tile__value", formatNumber(totals.watch_runs)));
    const runs = Number(totals.runs) || 0;
    const share = runs > 0 ? Math.round(((Number(totals.watch_runs) || 0) / runs) * 100) : 0;
    watchRow.appendChild(el("span", "chip chip--teal", `${share}% of runs`));
    watchTile.appendChild(watchRow);
    hosts.watch = el("div", "chart chart--steps");
    watchTile.appendChild(hosts.watch);
    watchTile.appendChild(el("span", "stat-tile__caption", "runs per day"));

    const recycledTile = el("article", "stat-tile stat-tile--rose");
    recycledTile.appendChild(el("span", "stat-tile__label", "Recycled items"));
    const recycledRow = el("div", "stat-tile__row");
    recycledRow.appendChild(el("strong", "stat-tile__value", formatNumber(totals.recycled)));
    recycledRow.appendChild(
      el("span", "chip chip--coral", `${formatBytes(totals.recycled_bytes)} reclaimed`),
    );
    recycledTile.appendChild(recycledRow);
    hosts.recycled = el("div", "chart chart--steps");
    recycledTile.appendChild(hosts.recycled);
    recycledTile.appendChild(el("span", "stat-tile__caption", "runs per day"));

    tiles.append(watchTile, recycledTile);
    left.appendChild(tiles);

    const right = el("section", "panel");
    const rightHead = el("header", "panel__head");
    rightHead.append(
      el("h2", "panel__title", "Top categories"),
      el("span", "panel__meta", "share of moves"),
    );
    right.appendChild(rightHead);
    hosts.rings = el("div", "rings");
    right.appendChild(hosts.rings);

    node.append(left, right);
    return { node, hosts };
  }

  function paintBottom(bottom, data, categories) {
    const daily = data.daily ?? [];
    const steps = daily.map((day) => ({ label: day.date, value: Number(day.runs) || 0 }));

    // The journals do not bucket watch runs or recycles per day, so both tiles
    // plot the same real runs/day series and say so in the caption.
    charts.stepped(bottom.hosts.watch, { points: steps, accent: COLORS[0] });
    charts.stepped(bottom.hosts.recycled, { points: steps, accent: COLORS[4] });

    bottom.hosts.rings.replaceChildren();
    const total = categories.reduce((sum, category) => sum + category.moves, 0);
    const top = categories.slice(0, 4);

    if (top.length === 0) {
      bottom.hosts.rings.appendChild(
        el("p", "rings__empty", "No category moves in this range."),
      );
      return;
    }

    for (const category of top) {
      const card = el("article", "ring-card");
      card.style.setProperty("--ring", category.color);
      const chart = el("div", "ring-card__chart");
      card.appendChild(chart);
      const textBlock = el("div", "ring-card__text");
      const name = el("strong", "ring-card__name", category.label);
      textBlock.append(name, el("span", "ring-card__meta", plural(category.moves, "file", "files")));
      card.appendChild(textBlock);
      const arrow = el("span", "ring-card__arrow");
      arrow.appendChild(icon("arrow", { size: 14 }));
      card.appendChild(arrow);
      bottom.hosts.rings.appendChild(card);
      charts.ring(chart, {
        value: total > 0 ? category.moves / total : 0,
        color: category.color,
        label: `${category.label}: ${formatNumber(category.moves)} files`,
        caption: category.moves,
        size: 52,
      });
    }
  }

  // -------------------------------------------------------------- skeleton
  function skeleton() {
    const box = el("div", "dash-skeleton");
    box.appendChild(el("p", "dash-skeleton__text", "Reading run journals..."));
    for (let i = 0; i < 4; i += 1) box.appendChild(el("span", "dash-skeleton__line"));
    return box;
  }

  ctx.onLeave(() => {
    generation += 1;
    activeUnlisten?.();
    activeUnlisten = null;
    activeObserver?.disconnect();
    activeObserver = null;
  });

  draw();
  void load();
}
