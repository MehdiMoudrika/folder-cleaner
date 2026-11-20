// History: every journaled run, newest first. Undo is a two-step flow: the
// preview is a dry run from the engine, and only the confirmation writes.
// Recycled items cannot be restored automatically; the preview lists them so
// the user can restore them from the Recycle Bin themselves.

import { icon } from "./icons.js";
import { channel, invoke, listen } from "./ipc.js";
import { chip, el, emptyState, formatBytes, formatNumber, pathCell, screenHeader } from "./ui.js";

const MAX_PREVIEW_ROWS = 50;

let generation = 0;
let activeUnlisten = null;

function statusMeta(run) {
  if (run.damaged) return ["Journal damaged", "coral"];
  if (run.undone) return ["Undone", "neutral"];
  if (Number(run.errors) > 0 || String(run.status ?? "").includes("error")) {
    return [`Errors (${formatNumber(run.errors)})`, "coral"];
  }
  if (run.status === "incomplete") return ["Incomplete", "amber"];
  return ["Completed", "teal"];
}

function formatStarted(iso) {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return String(iso ?? "");
  const sameYear = date.getFullYear() === new Date().getFullYear();
  return date.toLocaleString([], {
    month: "short",
    day: "numeric",
    ...(sameYear ? {} : { year: "numeric" }),
    hour: "2-digit",
    minute: "2-digit",
  });
}

function formatStartedFull(iso) {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? String(iso ?? "") : date.toLocaleString();
}

export function render(root, ctx) {
  const token = ++generation;
  const state = {
    runs: null,
    loaded: false,
    error: "",
    term: "",
    undoing: null,
    loadingPreview: null,
    progress: null,
  };

  root.appendChild(
    screenHeader(
      "History",
      "Every executed run, with a real undo. Moves are reversible; recycled items are restored by hand.",
    ),
  );

  const page = el("div", "history");
  root.appendChild(page);

  const card = el("section", "card history-card");
  const head = el("header", "history-head");
  const titles = el("div", "history-head__titles");
  const titleRow = el("div", "history-title-row");
  const count = el("span", "history-count");
  titleRow.append(el("h2", "history-title", "Runs"), count);
  titles.append(
    titleRow,
    el("p", "history-sub", "Newest first. Undo previews the engine's plan before it writes anything."),
  );

  const headSide = el("div", "history-actions");
  const progressBox = el("div", "progress-box history-progress");
  progressBox.hidden = true;
  const progressSpinner = el("span", "spinner");
  const progressLabel = el("span", "progress-box__label", "Undoing");
  const progressBar = el("div", "progress progress--indeterminate");
  progressBar.setAttribute("role", "progressbar");
  progressBar.setAttribute("aria-label", "Undoing run");
  progressBar.appendChild(el("span", "progress__fill"));
  progressBox.append(progressSpinner, progressLabel, progressBar);
  const refresh = el("button", "btn btn--ghost", "Refresh");
  refresh.type = "button";
  headSide.append(progressBox, refresh);
  head.append(titles, headSide);

  const body = el("div", "history-body");
  card.append(head, body);
  page.appendChild(card);

  page.appendChild(
    el(
      "p",
      "history-note",
      "Undo reverses file moves only. Items sent to the Recycle Bin are listed in the preview for manual restore.",
    ),
  );

  // ---------------------------------------------------------------- helpers
  const runs = () => state.runs ?? [];

  function visibleRuns() {
    if (!state.term) return runs();
    return runs().filter((run) =>
      [run.runId, run.root, run.status, run.origin, run.started]
        .filter(Boolean)
        .join(" ")
        .toLowerCase()
        .includes(state.term),
    );
  }

  function canUndo(run) {
    return !run.undone && !run.damaged && (Number(run.moves) > 0 || Number(run.recycled) > 0);
  }

  // -------------------------------------------------------------- rendering
  function renderHead() {
    count.textContent = state.loaded
      ? state.term
        ? `${formatNumber(visibleRuns().length)} of ${formatNumber(runs().length)} runs`
        : `${formatNumber(runs().length)} run${runs().length === 1 ? "" : "s"}`
      : "";
    progressBox.hidden = !state.undoing;
    if (state.undoing) {
      progressLabel.textContent = `Undoing ${state.undoing}`;
    }
    refresh.disabled = state.undoing !== null || state.loadingPreview !== null;
  }

  function renderBody() {
    body.replaceChildren();

    if (!state.loaded) {
      const loading = el("div", "catalog-loading");
      loading.append(el("span", "spinner"), el("span", "", "Reading the run journals..."));
      body.appendChild(loading);
      return;
    }

    if (state.error) {
      body.appendChild(
        emptyState({
          title: "Could not read the run history",
          body: state.error,
          actionLabel: "Try again",
          onAction: () => void load(),
        }),
      );
      return;
    }

    if (runs().length === 0) {
      body.appendChild(
        emptyState({
          title: "No runs yet",
          body: "Executed runs appear here with their moves, errors and undo state.",
          actionLabel: "Organize a folder",
          onAction: () => ctx.navigate("organize"),
        }),
      );
      return;
    }

    body.appendChild(buildTable());
  }

  function buildTable() {
    const visible = visibleRuns();
    const wrap = el("div", "history-table-wrap");
    const table = el("table", "plan-table history-table");

    const thead = el("thead");
    const headRow = el("tr");
    for (const [label, className] of [
      ["Run", "history-table__run"],
      ["Started", "history-table__started"],
      ["Status", "history-table__status"],
      ["Moves", "history-table__moves"],
      ["Root", ""],
      ["Action", "history-table__action"],
    ]) {
      const th = el("th", className, label);
      th.scope = "col";
      headRow.appendChild(th);
    }
    thead.appendChild(headRow);
    table.appendChild(thead);

    const tbody = el("tbody");
    if (visible.length === 0) {
      const row = el("tr");
      const cell = el("td");
      cell.colSpan = 6;
      cell.appendChild(el("p", "plan-empty", `No runs match "${state.term}".`));
      row.appendChild(cell);
      tbody.appendChild(row);
    }

    for (const run of visible) {
      const row = el("tr", `history-row${run.undone ? " history-row--undone" : ""}`);
      row.dataset.runId = run.runId;

      const runCell = el("td", "history-table__run");
      const runId = el("span", "history-run", run.runId);
      runId.title = run.runId;
      runCell.appendChild(runId);
      const runStarted = el("span", "history-run__started", formatStarted(run.started));
      runStarted.title = formatStartedFull(run.started);
      runCell.appendChild(runStarted);
      if (run.origin === "watch") {
        runCell.appendChild(el("span", "history-origin", "watch"));
      }
      row.appendChild(runCell);

      const startedCell = el("td", "history-table__started");
      const started = el("span", "history-started", formatStarted(run.started));
      started.title = formatStartedFull(run.started);
      startedCell.appendChild(started);
      row.appendChild(startedCell);

      const statusCell = el("td", "history-table__status");
      const [statusLabel, statusTone] = statusMeta(run);
      statusCell.appendChild(chip(statusLabel, statusTone));
      row.appendChild(statusCell);

      const movesCell = el("td", "history-table__moves");
      const moves = el("div", "history-moves");
      moves.appendChild(
        el("strong", "", `${formatNumber(run.moves)} move${Number(run.moves) === 1 ? "" : "s"}`),
      );
      if (Number(run.bytes) > 0) {
        moves.appendChild(el("span", "history-moves__meta", formatBytes(run.bytes)));
      }
      if (Number(run.recycled) > 0) {
        moves.appendChild(
          el(
            "span",
            "history-moves__meta",
            `${formatNumber(run.recycled)} recycled`,
          ),
        );
      }
      movesCell.appendChild(moves);
      row.appendChild(movesCell);

      const rootCell = el("td");
      if (run.root) rootCell.appendChild(pathCell(run.root));
      else rootCell.appendChild(el("span", "history-moves__meta", "Unknown folder"));
      row.appendChild(rootCell);

      const actionCell = el("td", "history-table__action");
      const undo = el("button", "btn btn--ghost history-undo");
      undo.type = "button";
      if (run.damaged) {
        undo.append(el("span", "", "Journal damaged"));
        undo.disabled = true;
        undo.title = "Some journal lines are unreadable; undo is disabled to avoid a partial restore.";
      } else if (run.undone) {
        undo.append(el("span", "", "Undone"));
        undo.disabled = true;
      } else if (state.undoing === run.runId) {
        undo.append(el("span", "", "Undoing..."));
        undo.disabled = true;
      } else if (state.loadingPreview === run.runId) {
        undo.append(el("span", "", "Loading preview..."));
        undo.disabled = true;
      } else if (!canUndo(run)) {
        undo.append(el("span", "", "Nothing to undo"));
        undo.disabled = true;
      } else {
        undo.append(icon("undo", { size: 14 }), el("span", "", "Undo"));
        undo.disabled = state.undoing !== null || state.loadingPreview !== null;
        undo.addEventListener("click", () => void openPreview(run));
      }
      actionCell.appendChild(undo);
      row.appendChild(actionCell);

      tbody.appendChild(row);
    }

    table.appendChild(tbody);
    wrap.appendChild(table);
    return wrap;
  }

  function renderAll() {
    renderHead();
    renderBody();
  }

  // ------------------------------------------------------------ undo preview
  function previewSection(title, rows, note, className = "", total = rows.length) {
    const section = el("section", "undo-section");
    const headRow = el("h3", "undo-section__title");
    headRow.append(el("span", "", title), el("span", "undo-section__count", formatNumber(total)));
    section.appendChild(headRow);
    if (note) section.appendChild(el("p", "undo-note", note));
    if (rows.length > 0) {
      const list = el("ul", `undo-list${className ? ` ${className}` : ""}`);
      for (const row of rows) list.appendChild(row);
      section.appendChild(list);
    }
    return section;
  }

  function summaryStat(label, value) {
    const item = el("div", "undo-summary__item");
    item.append(
      el("span", "undo-summary__label", label),
      el("span", "undo-summary__value", value),
    );
    return item;
  }

  function listLimit(items, buildRow, suffix) {
    const rows = items.slice(0, MAX_PREVIEW_ROWS).map(buildRow);
    if (items.length > MAX_PREVIEW_ROWS) {
      rows.push(
        el("li", "undo-list__more", `+${formatNumber(items.length - MAX_PREVIEW_ROWS)} more ${suffix}`),
      );
    }
    return rows;
  }

  function showPreviewDialog(run, preview, watch) {
    const reversed = preview.reversed ?? [];
    const manual = preview.manualRestore ?? [];
    const skipped = preview.skipped ?? [];
    const errors = preview.errors ?? [];
    const watching = Number(watch?.active) > 0;
    const canConfirm = reversed.length > 0 || manual.length > 0;

    const dialog = el("dialog", "modal modal--wide");
    dialog.setAttribute("aria-labelledby", "undo-preview-title");
    const panel = el("div", "modal__panel modal__panel--wide");

    const title = el("h2", "modal__title", `Undo run ${run.runId}?`);
    title.id = "undo-preview-title";
    panel.appendChild(title);
    panel.appendChild(
      el(
        "p",
        "modal__message",
        canConfirm
          ? "Preview only. Nothing has changed yet. Confirming applies the undo below."
          : "Preview only. This run has nothing that can be reversed automatically.",
      ),
    );

    const summary = el("div", "undo-summary");
    summary.append(
      summaryStat("Moves back", formatNumber(reversed.length)),
      summaryStat("Manual restore", formatNumber(manual.length)),
      summaryStat("Skipped", formatNumber(skipped.length)),
      summaryStat("Errors", formatNumber(errors.length)),
    );
    panel.appendChild(summary);

    if (watching) {
      const warning = el("div", "undo-warning");
      warning.appendChild(icon("alert", { size: 16 }));
      warning.appendChild(
        el(
          "p",
          "",
          "Watch mode is active. If this run's folder is watched, the watcher may move restored files again right away. Stop watching first if the restored layout must stay.",
        ),
      );
      panel.appendChild(warning);
    }

    if (reversed.length > 0) {
      const rows = listLimit(
        reversed,
        (pair) => {
          const row = el("li", "undo-row");
          const arrow = el("span", "undo-row__arrow");
          arrow.appendChild(icon("arrow", { size: 14 }));
          row.append(pathCell(pair.src), arrow, pathCell(pair.dst));
          return row;
        },
        "moves",
      );
      panel.appendChild(
        previewSection(
          "Files moving back",
          rows,
          "Each file returns to its original path. An existing file is never overwritten.",
          "",
          reversed.length,
        ),
      );
    }

    if (manual.length > 0) {
      const rows = listLimit(
        manual,
        (path) => {
          const row = el("li", "undo-row undo-row--manual");
          const mark = el("span", "undo-row__arrow");
          mark.appendChild(icon("trash", { size: 14 }));
          row.append(mark, pathCell(path));
          return row;
        },
        "items",
      );
      panel.appendChild(
        previewSection(
          "Restore from the Recycle Bin",
          rows,
          "Recycled items cannot be restored automatically. Open the Recycle Bin and restore these yourself.",
          "undo-list--manual",
          manual.length,
        ),
      );
    }

    if (skipped.length > 0) {
      const rows = listLimit(
        skipped,
        (entry) => {
          const row = el("li", "undo-row undo-row--note");
          row.append(pathCell(entry.path, { muted: true }), el("span", "undo-row__reason", entry.reason));
          return row;
        },
        "skipped",
      );
      panel.appendChild(previewSection("Skipped", rows, null, "", skipped.length));
    }

    if (errors.length > 0) {
      const rows = listLimit(
        errors,
        (entry) => {
          const row = el("li", "undo-row undo-row--note undo-row--error");
          row.append(pathCell(entry.path, { muted: true }), el("span", "undo-row__reason", entry.reason));
          return row;
        },
        "errors",
      );
      panel.appendChild(previewSection("Errors", rows, null, "", errors.length));
    }

    const actions = el("div", "modal__actions");
    const cancel = el("button", "btn btn--ghost", "Cancel");
    cancel.type = "button";
    const confirm = el(
      "button",
      "btn btn--primary",
      reversed.length > 0
        ? `Undo ${formatNumber(reversed.length)} file${reversed.length === 1 ? "" : "s"}`
        : "Mark run undone",
    );
    confirm.type = "button";
    confirm.disabled = !canConfirm;
    actions.append(cancel, confirm);
    panel.appendChild(actions);
    dialog.appendChild(panel);

    let closed = false;
    function close() {
      if (closed) return;
      closed = true;
      dialog.close();
      dialog.remove();
    }

    cancel.addEventListener("click", close);
    confirm.addEventListener("click", () => {
      close();
      void applyUndo(run);
    });
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      close();
    });
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) close();
    });
    dialog.addEventListener("close", () => dialog.remove());

    document.body.appendChild(dialog);
    dialog.showModal();
    cancel.focus();
  }

  async function openPreview(run) {
    if (state.undoing || state.loadingPreview) return;
    state.loadingPreview = run.runId;
    renderAll();
    try {
      const [preview, watch] = await Promise.all([
        invoke("undo_preview", { runId: run.runId }),
        invoke("watch_status"),
      ]);
      if (token !== generation) return;
      showPreviewDialog(run, preview, watch);
    } catch (error) {
      if (token === generation) {
        ctx.toast(`Could not preview the undo: ${String(error)}`, "error");
      }
    } finally {
      state.loadingPreview = null;
      if (token === generation) renderAll();
    }
  }

  async function applyUndo(run) {
    if (state.undoing) return;
    state.undoing = run.runId;
    state.progress = { done: 0, total: 0 };
    renderAll();

    try {
      const report = await invoke("undo_apply", {
        runId: run.runId,
        onProgress: channel((progress) => {
          state.progress = {
            phase: progress.phase ?? "",
            done: Number(progress.done) || 0,
            total: Number(progress.total) || 0,
          };
        }),
      });
      const reversed = report.reversed?.length ?? 0;
      const manual = report.manualRestore?.length ?? 0;
      const skipped = report.skipped?.length ?? 0;
      const errors = report.errors?.length ?? 0;

      let message;
      if (reversed > 0) {
        message = `Undo complete: ${formatNumber(reversed)} file${reversed === 1 ? "" : "s"} restored`;
      } else {
        message = "Run marked undone";
      }
      if (manual > 0) {
        message += ` · ${formatNumber(manual)} item${manual === 1 ? "" : "s"} to restore from the Recycle Bin`;
      }
      if (skipped > 0) message += ` · ${formatNumber(skipped)} skipped`;
      if (errors > 0) message += ` · ${formatNumber(errors)} error${errors === 1 ? "" : "s"}`;
      ctx.toast(message, skipped > 0 || errors > 0 ? "warn" : "info");

      await load();
      ctx.refreshStatus?.();
    } catch (error) {
      ctx.toast(`Undo failed: ${String(error)}`, "error");
    } finally {
      state.undoing = null;
      state.progress = null;
      renderAll();
    }
  }

  // ------------------------------------------------------------------- load
  async function load() {
    state.loaded = false;
    state.error = "";
    renderAll();
    try {
      const list = await invoke("history");
      if (token !== generation) return;
      state.runs = list;
      state.loaded = true;
      state.error = "";
      renderAll();
    } catch (error) {
      if (token !== generation) return;
      state.runs = [];
      state.loaded = true;
      state.error = String(error);
      renderAll();
      ctx.toast(`Could not read the run history: ${String(error)}`, "error");
    }
  }

  refresh.addEventListener("click", () => void load());

  ctx.setSearchHandler((value) => {
    state.term = String(value ?? "").trim().toLowerCase();
    if (state.loaded) renderAll();
  });

  if (activeUnlisten) {
    activeUnlisten();
    activeUnlisten = null;
  }
  listen("op://done", () => {
    if (token !== generation) return;
    if (!state.undoing) void load();
  })
    .then((unlisten) => {
      if (token !== generation) unlisten();
      else activeUnlisten = unlisten;
    })
    .catch(() => {});

  ctx.onLeave(() => {
    generation += 1;
    activeUnlisten?.();
    activeUnlisten = null;
  });

  void load();
}
