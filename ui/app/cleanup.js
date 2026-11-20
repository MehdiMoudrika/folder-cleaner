// Cleanup: analysis only until the user confirms. Every selected suggestion is
// executed as an Action::Delete, which the engine re-validates and sends to the
// Recycle Bin. Nothing here is ever permanently erased.

import { confirmDialog } from "./dialog.js";
import { setActiveRoot } from "./active-roots.js";
import { exclusionSummary } from "./exclusions.js";
import { icon } from "./icons.js";
import { channel, invoke } from "./ipc.js";
import { chip, el, emptyState, formatBytes, formatNumber, pathCell, screenHeader } from "./ui.js";

const KIND_LABELS = {
  duplicate: "Duplicate",
  zero_byte: "Zero-byte file",
  temp_leftover: "Temp leftover",
  empty_folder: "Empty folder",
  large_cold: "Large cold file",
  old_installer: "Old installer",
};

const CONFIDENCE = {
  high: ["High", "teal"],
  medium: ["Medium", "amber"],
  low: ["Low", "coral"],
};

const JUNK_KINDS = new Set(["zero_byte", "temp_leftover"]);

export function render(root, ctx) {
  const state = {
    report: null,
    root: "",
    selected: new Set(),
    busy: null,
    progress: null,
    result: null,
    term: "",
    error: "",
  };

  root.appendChild(
    screenHeader(
      "Cleanup",
      "Suggestions only. Selected items go to the Recycle Bin, never permanent.",
    ),
  );

  const page = el("div", "cleanup");
  root.appendChild(page);

  // ------------------------------------------------------------ source card
  const sourceCard = el("section", "card org-source");
  const sourceTop = el("div", "org-source__top");

  const pathField = el("div", "field field--path");
  const pathLabel = el("label", "field__label", "Folder to analyze");
  pathLabel.htmlFor = "cleanup-path";
  pathField.appendChild(pathLabel);
  const pathRow = el("div", "field__row");
  const pathIcon = el("span", "field__icon");
  pathIcon.appendChild(icon("folder", { size: 18 }));
  const pathInput = el("input", "field__input");
  pathInput.id = "cleanup-path";
  pathInput.type = "text";
  pathInput.placeholder = "C:\\Users\\You\\Downloads";
  pathInput.spellcheck = false;
  pathInput.setAttribute("autocomplete", "off");
  pathInput.setAttribute("aria-label", "Folder to analyze");
  const browse = el("button", "btn btn--ghost", "Browse");
  browse.type = "button";
  pathRow.append(pathIcon, pathInput, browse);
  pathField.appendChild(pathRow);
  sourceTop.appendChild(pathField);

  const suggestButton = el("button", "btn btn--primary org-source__scan", "Suggest cleanup");
  suggestButton.type = "button";
  sourceTop.appendChild(suggestButton);

  const metaRow = el("div", "org-source__meta");
  const metaText = el("span", "org-source__status");
  const suggestProgress = el("div", "progress-box");
  suggestProgress.hidden = true;
  suggestProgress.append(
    el("span", "spinner"),
    el("span", "progress-box__label", "Scanning and hashing"),
    el("div", "progress progress--indeterminate"),
  );
  const metaError = el("span", "org-source__error");
  metaError.hidden = true;
  metaRow.append(metaText, suggestProgress, metaError);

  sourceCard.append(sourceTop, metaRow);
  page.appendChild(sourceCard);
  page.appendChild(exclusionSummary(ctx, { note: "Applied to the next analysis" }));

  // ------------------------------------------------------------ notes banner
  const notesBanner = el("section", "cleanup-notes");
  notesBanner.hidden = true;
  const notesIcon = el("span", "cleanup-notes__icon");
  notesIcon.appendChild(icon("alert", { size: 16 }));
  const notesList = el("ul", "cleanup-notes__list");
  notesBanner.append(notesIcon, notesList);
  page.appendChild(notesBanner);

  // -------------------------------------------------------------- KPI strip
  const kpis = el("div", "cleanup-kpis");
  kpis.hidden = true;
  page.appendChild(kpis);

  // ------------------------------------------------------------- suggestions
  const card = el("section", "card cleanup-card");
  const cardHead = el("header", "cleanup-card__head");
  const cardTitles = el("div", "cleanup-card__titles");
  const cardTitle = el("h2", "cleanup-card__title", "Suggestions");
  const cardSub = el("p", "cleanup-card__sub");
  cardTitles.append(cardTitle, cardSub);

  const tools = el("div", "cleanup-tools");
  const selectAll = el("button", "linkbtn", "Select all");
  const selectNone = el("button", "linkbtn", "Select none");
  const selectHigh = el("button", "linkbtn", "Select high");
  for (const button of [selectAll, selectNone, selectHigh]) button.type = "button";
  tools.append(selectAll, selectNone, selectHigh);

  cardHead.append(cardTitles, tools);
  const cardBody = el("div", "cleanup-card__body");
  card.append(cardHead, cardBody);
  page.appendChild(card);

  // ----------------------------------------------------------- sticky footer
  const footer = el("footer", "org-footer");
  footer.hidden = true;
  const footerCounts = el("div", "org-footer__counts");
  const footerProgress = el("div", "progress-box");
  footerProgress.hidden = true;
  const progressSpinner = el("span", "spinner");
  const progressLabel = el("span", "progress-box__label", "Recycling");
  const progressBar = el("div", "progress");
  progressBar.setAttribute("role", "progressbar");
  progressBar.setAttribute("aria-label", "Recycling progress");
  progressBar.setAttribute("aria-valuemin", "0");
  progressBar.setAttribute("aria-valuemax", "100");
  const progressFill = el("span", "progress__fill");
  progressBar.appendChild(progressFill);
  const progressCount = el("span", "progress-box__count");
  footerProgress.append(progressSpinner, progressLabel, progressBar, progressCount);
  const footerActions = el("div", "org-footer__actions");
  footer.append(footerCounts, footerProgress, footerActions);
  page.appendChild(footer);

  // --------------------------------------------------------------- helpers
  const suggestions = () => state.report?.suggestions ?? [];

  const selectedSuggestions = () =>
    suggestions().filter((_, index) => state.selected.has(index));

  const selectedBytes = () =>
    selectedSuggestions().reduce((sum, item) => sum + (Number(item.size) || 0), 0);

  const canRecycle = () =>
    Boolean(state.report) &&
    state.selected.size > 0 &&
    state.busy === null &&
    !state.result;

  function kindLabel(item) {
    return KIND_LABELS[item.kind] ?? item.kind ?? "Suggestion";
  }

  function confidenceChip(item) {
    const [label, tone] = CONFIDENCE[item.confidence] ?? [String(item.confidence ?? ""), "neutral"];
    return chip(label, tone);
  }

  function summary() {
    const total = suggestions();
    const pick = (kinds) => {
      const items = total.filter((item) => kinds.includes(item.kind));
      return {
        count: items.length,
        bytes: items.reduce((sum, item) => sum + (Number(item.size) || 0), 0),
      };
    };
    return {
      count: total.length,
      foundBytes: Number(state.report?.potentialSavings) || 0,
      duplicates: pick(["duplicate"]),
      junk: pick([...JUNK_KINDS]),
      empty: pick(["empty_folder"]),
      installers: pick(["old_installer"]),
    };
  }

  function matches(item) {
    if (!state.term) return true;
    return [kindLabel(item), item.path, item.reason, item.confidence]
      .filter(Boolean)
      .join(" ")
      .toLowerCase()
      .includes(state.term);
  }

  // -------------------------------------------------------------- rendering
  function renderAll() {
    renderSource();
    renderNotes();
    renderKpis();
    renderCardHead();
    renderBody();
    renderFooter();
    applyBusy();
  }

  function renderSource() {
    if (state.busy === "suggest") {
      metaText.textContent = `Analyzing ${pathInput.value.trim() || "folder"}...`;
    } else if (state.result) {
      const count = state.result.count;
      metaText.textContent =
        `${formatNumber(count)} item${count === 1 ? "" : "s"} in the Recycle Bin · ` +
        `${formatBytes(state.result.reclaimed)} reclaimed · run ${state.result.runId}`;
    } else if (state.report) {
      const sums = summary();
      metaText.textContent =
        `${formatNumber(state.report.scannedFiles)} files scanned · ` +
        `${formatNumber(sums.count)} suggestion${sums.count === 1 ? "" : "s"} · ` +
        `${formatBytes(sums.foundBytes)} found`;
    } else {
      metaText.textContent = "Nothing is deleted without your confirmation.";
    }
    metaError.hidden = !state.error;
    metaError.textContent = state.error;
    suggestProgress.hidden = state.busy !== "suggest";
  }

  function renderNotes() {
    const notes = state.report?.notes ?? [];
    notesBanner.hidden = notes.length === 0;
    notesList.replaceChildren();
    for (const note of notes) {
      notesList.appendChild(el("li", "", note));
    }
  }

  function renderKpis() {
    kpis.replaceChildren();
    kpis.hidden = !state.report || Boolean(state.result);
    if (kpis.hidden) return;

    const sums = summary();
    const tiles = [
      ["found", "Found", formatBytes(sums.foundBytes), `${formatNumber(sums.count)} suggestion${sums.count === 1 ? "" : "s"}`],
      ["duplicates", "Duplicates", formatNumber(sums.duplicates.count), formatBytes(sums.duplicates.bytes)],
      ["junk", "Junk", formatNumber(sums.junk.count), formatBytes(sums.junk.bytes)],
      ["empty", "Empty folders", formatNumber(sums.empty.count), "folders only"],
      ["installers", "Old installers", formatNumber(sums.installers.count), formatBytes(sums.installers.bytes)],
    ];
    for (const [tone, label, value, meta] of tiles) {
      const tile = el("article", `cleanup-kpi cleanup-kpi--${tone}`);
      tile.append(
        el("span", "cleanup-kpi__label", label),
        el("strong", "cleanup-kpi__value", value),
        el("span", "cleanup-kpi__meta", meta),
      );
      kpis.appendChild(tile);
    }
  }

  function renderCardHead() {
    const show = Boolean(state.report) && !state.result;
    tools.hidden = !show;
    cardSub.textContent = state.busy === "suggest"
      ? "Scanning, hashing candidates and checking ages."
      : state.result
        ? "Recycled items stay listed in History for manual restore."
        : state.report
          ? `${formatNumber(state.selected.size)} of ${formatNumber(suggestions().length)} selected · ` +
            `${formatBytes(selectedBytes())} reclaimable`
          : "Analyze a folder to see what could be reclaimed.";
    for (const button of [selectAll, selectNone, selectHigh]) {
      button.disabled = !show || state.busy !== null;
    }
  }

  function renderBody() {
    cardBody.replaceChildren();

    if (state.busy === "suggest") {
      const box = el("div", "org-scanning");
      box.append(
        el("span", "spinner"),
        el("span", "", "Scanning the folder and hashing duplicate candidates..."),
      );
      cardBody.appendChild(box);
      return;
    }

    if (state.result) {
      cardBody.appendChild(resultBlock());
      return;
    }

    if (!state.report) {
      cardBody.appendChild(
        emptyState({
          title: "No analysis yet",
          body: "Analyze a folder to find duplicates, junk, empty folders and old installers. Nothing is deleted until you confirm.",
          actionLabel: "Choose a folder",
          onAction: pickFolder,
        }),
      );
      return;
    }

    if (suggestions().length === 0) {
      cardBody.appendChild(
        emptyState({
          title: "Nothing to clean up",
          body: "This folder has no duplicates, junk, empty folders or stale installers. Try another folder.",
          actionLabel: "Pick another folder",
          onAction: pickFolder,
        }),
      );
      return;
    }

    cardBody.appendChild(buildTable());
  }

  function buildTable() {
    const wrap = el("div", "cleanup-table-wrap");
    const table = el("table", "plan-table cleanup-table");

    const head = el("thead");
    const headRow = el("tr");
    const checkHead = el("th", "plan-table__check");
    checkHead.scope = "col";
    const headerCheck = el("input", "plan-check");
    headerCheck.type = "checkbox";
    headerCheck.setAttribute("aria-label", "Select every suggestion");
    headerCheck.addEventListener("change", () => {
      state.selected = new Set();
      if (headerCheck.checked) {
        suggestions().forEach((_, index) => state.selected.add(index));
      }
      syncRows();
      syncSelection();
    });
    checkHead.appendChild(headerCheck);
    for (const [label, className] of [
      ["Type", "cleanup-table__type"],
      ["Path", ""],
      ["Why", ""],
      ["Size", "cleanup-table__size"],
    ]) {
      const th = el("th", className, label);
      th.scope = "col";
      headRow.appendChild(th);
    }
    headRow.prepend(checkHead);
    head.appendChild(headRow);
    table.appendChild(head);

    const body = el("tbody");
    const visible = suggestions()
      .map((item, index) => ({ item, index }))
      .filter(({ item }) => matches(item));

    if (visible.length === 0) {
      const row = el("tr");
      const cell = el("td");
      cell.colSpan = 5;
      cell.appendChild(el("p", "plan-empty", `No suggestions match "${state.term}".`));
      row.appendChild(cell);
      body.appendChild(row);
    }

    for (const { item, index } of visible) {
      const row = el("tr", `plan-row plan-row--${item.kind}`);
      if (state.selected.has(index)) row.classList.add("is-selected");

      const checkCell = el("td", "plan-table__check");
      const check = el("input", "plan-check");
      check.type = "checkbox";
      check.dataset.index = String(index);
      check.checked = state.selected.has(index);
      check.setAttribute(
        "aria-label",
        `Include ${String(item.path ?? "").split(/[\\/]/).pop()} in this cleanup`,
      );
      check.addEventListener("change", () => {
        if (check.checked) state.selected.add(index);
        else state.selected.delete(index);
        row.classList.toggle("is-selected", check.checked);
        syncSelection();
      });
      checkCell.appendChild(check);
      row.appendChild(checkCell);

      const typeCell = el("td", "cleanup-table__type");
      const type = el("span", "suggestion-kind", kindLabel(item));
      typeCell.append(type, confidenceChip(item));
      row.appendChild(typeCell);

      const pathTd = el("td");
      pathTd.appendChild(pathCell(item.path));
      row.appendChild(pathTd);

      const reasonTd = el("td");
      const reason = el("span", "suggestion-reason", item.reason ?? "");
      reason.title = item.reason ?? "";
      reasonTd.appendChild(reason);
      row.appendChild(reasonTd);

      const sizeTd = el("td", "cleanup-table__size");
      sizeTd.appendChild(el("span", "suggestion-size", formatBytes(item.size ?? 0)));
      row.appendChild(sizeTd);

      body.appendChild(row);
    }

    table.appendChild(body);
    wrap.appendChild(table);

    const total = suggestions().length;
    headerCheck.checked = total > 0 && state.selected.size === total;
    headerCheck.indeterminate = state.selected.size > 0 && state.selected.size < total;

    return wrap;
  }

  function resultBlock() {
    const { report, runId, count, reclaimed } = state.result;
    const box = el("section", "org-result");
    const head = el("div", "org-result__head");
    const badge = el("span", "org-result__icon");
    badge.appendChild(icon("trash", { size: 18 }));
    const text = el("div", "org-result__text");
    const title = el("h3", "org-result__title", `${formatNumber(count)} item${count === 1 ? "" : "s"} sent to the Recycle Bin`);
    title.tabIndex = -1;
    text.append(
      title,
      el(
        "p",
        "org-result__meta",
        `${formatBytes(reclaimed)} reclaimed · run ${runId} · recycled items stay listed in History for manual restore`,
      ),
    );
    head.append(badge, text);

    const actions = el("div", "org-result__actions");
    const again = el("button", "btn btn--ghost", "Analyze this folder again");
    again.type = "button";
    again.addEventListener("click", () => void analyze());
    const history = el("button", "btn btn--primary", "Open history");
    history.type = "button";
    history.addEventListener("click", () => ctx.navigate("history"));
    actions.append(again, history);
    box.append(head, actions);

    if ((report.skipped?.length ?? 0) > 0) {
      const skipped = el("ul", "org-result__errors org-result__skipped");
      for (const entry of report.skipped.slice(0, 10)) {
        const row = el("li", "org-result__error");
        row.append(pathCell(entry.path), el("span", "", entry.reason));
        skipped.appendChild(row);
      }
      box.appendChild(skipped);
    }

    if ((report.errors?.length ?? 0) > 0) {
      const errors = el("ul", "org-result__errors");
      for (const entry of report.errors.slice(0, 10)) {
        const row = el("li", "org-result__error");
        row.append(pathCell(entry.path), el("span", "", entry.reason));
        errors.appendChild(row);
      }
      box.appendChild(errors);
    }

    return box;
  }

  function renderFooter() {
    footer.hidden = !state.report || Boolean(state.result);
    if (footer.hidden) return;

    footerCounts.replaceChildren();
    footerCounts.append(
      el(
        "strong",
        "",
        `${formatNumber(state.selected.size)} of ${formatNumber(suggestions().length)} selected`,
      ),
      el("span", "org-footer__meta", `· ${formatBytes(selectedBytes())} reclaimable`),
    );

    footerActions.replaceChildren();
    const recycle = el("button", "btn btn--danger", state.busy === "recycle" ? "Recycling..." : "Recycle selected");
    recycle.type = "button";
    recycle.disabled = !canRecycle();
    if (state.busy !== "recycle") {
      recycle.prepend(icon("trash", { size: 16 }));
    }
    recycle.addEventListener("click", () => void recycleSelected());
    footerActions.appendChild(recycle);

    updateFooterProgress();
  }

  function updateFooterProgress() {
    const active = state.busy === "recycle";
    footerProgress.hidden = !active;
    if (!active) return;
    const progress = state.progress ?? { phase: "execute", done: 0, total: 0 };
    const total = Number(progress.total) || 0;
    const done = Number(progress.done) || 0;
    progressLabel.textContent = "Recycling";
    progressCount.textContent = total > 0 ? `${formatNumber(done)} / ${formatNumber(total)}` : "";
    progressBar.classList.toggle("progress--indeterminate", total === 0);
    if (total > 0) {
      progressBar.setAttribute("aria-valuenow", String(Math.min(100, Math.round((done / total) * 100))));
    } else {
      progressBar.removeAttribute("aria-valuenow");
    }
    progressFill.style.width = total > 0 ? `${Math.min(100, Math.round((done / total) * 100))}%` : "";
  }

  function applyBusy() {
    const busy = state.busy !== null;
    sourceCard.toggleAttribute("inert", busy);
    card.toggleAttribute("inert", busy);
    footer.toggleAttribute("inert", busy);
    footer.setAttribute("aria-busy", String(busy));
  }

  function syncRows() {
    for (const check of cardBody.querySelectorAll("input[data-index]")) {
      const index = Number(check.dataset.index);
      check.checked = state.selected.has(index);
      check.closest("tr")?.classList.toggle("is-selected", check.checked);
    }
  }

  function syncSelection() {
    const header = cardBody.querySelector("thead .plan-check");
    if (header) {
      const total = suggestions().length;
      header.checked = total > 0 && state.selected.size === total;
      header.indeterminate = state.selected.size > 0 && state.selected.size < total;
    }
    renderCardHead();
    renderFooter();
  }

  // ---------------------------------------------------------------- actions
  async function pickFolder() {
    if (state.busy) return;
    try {
      const folder = await invoke("pick_folder");
      if (folder) {
        pathInput.value = folder;
        resetReport();
        pathInput.focus();
      }
    } catch (error) {
      ctx.toast(`Could not open the folder picker: ${String(error)}`, "error");
    }
  }

  function resetReport() {
    setActiveRoot("cleanup", "");
    state.report = null;
    state.root = "";
    state.selected = new Set();
    state.result = null;
    state.error = "";
    state.term = "";
    state.progress = null;
    renderAll();
  }

  async function analyze() {
    if (state.busy) return;
    const path = pathInput.value.trim();
    if (!path) {
      pathInput.focus();
      ctx.toast("Choose a folder to analyze first.", "warn");
      return;
    }

    state.busy = "suggest";
    state.progress = { phase: "scan", done: 0, total: 0 };
    setActiveRoot("cleanup", "");
    state.report = null;
    state.root = path.length > 3 ? path.replace(/[\\/]+$/, "") : path;
    state.selected = new Set();
    state.result = null;
    state.error = "";
    renderAll();

    try {
      const report = await invoke("suggest", {
        root: path,
        onProgress: channel((progress) => {
          state.progress = {
            phase: progress.phase ?? "",
            done: Number(progress.done) || 0,
            total: Number(progress.total) || 0,
          };
        }),
      });
      state.report = report;
      setActiveRoot("cleanup", state.root);
      if ((report.suggestions ?? []).length === 0) {
        ctx.toast("No cleanup suggestions in this folder.", "info");
      }
    } catch (error) {
      state.error = String(error);
      ctx.toast(`Analysis failed: ${String(error)}`, "error");
    } finally {
      state.busy = null;
      state.progress = null;
      renderAll();
    }
  }

  async function recycleSelected() {
    if (!canRecycle()) return;
    const items = selectedSuggestions();
    const count = items.length;
    const reclaimed = selectedBytes();

    const confirmed = await confirmDialog({
      title: `Recycle ${formatNumber(count)} item${count === 1 ? "" : "s"}?`,
      message:
        "Recycle Bin only, never permanent. Nothing is erased: History lists recycled items for manual restore.",
      details: [
        ["Items", formatNumber(count)],
        ["Reclaimable", formatBytes(reclaimed)],
        ["Folder", state.root],
      ],
      confirmLabel: `Recycle ${formatNumber(count)} item${count === 1 ? "" : "s"}`,
      cancelLabel: "Cancel",
      tone: "danger",
    });
    if (!confirmed) {
      ctx.toast("Nothing was recycled.", "info");
      return;
    }

    const actions = items.map((item) => ({
      action: "delete",
      path: item.path,
      reason: item.reason ?? "",
      kind: item.kind,
    }));
    const plan = {
      root: state.root,
      createdUtc: new Date().toISOString(),
      conflict: "rename",
      actions,
    };

    state.busy = "recycle";
    state.progress = { phase: "execute", done: 0, total: count };
    state.error = "";
    renderAll();

    try {
      const executed = await invoke("execute", {
        plan,
        onProgress: channel((progress) => {
          state.progress = {
            phase: progress.phase ?? "",
            done: Number(progress.done) || 0,
            total: Number(progress.total) || 0,
          };
          updateFooterProgress();
        }),
      });
      const report = executed.report ?? {};
      // Report what actually reached the Recycle Bin, not what was selected:
      // a folder may have gained a file, or a file may have been locked.
      const recycledPaths = new Set(report.recycled ?? []);
      const sizeByPath = new Map(items.map((item) => [item.path, Number(item.size) || 0]));
      const recycled = [...recycledPaths].reduce(
        (sum, path) => sum + (sizeByPath.get(path) ?? 0),
        0,
      );
      state.result = {
        runId: executed.runId,
        report,
        count: recycledPaths.size,
        reclaimed: recycled,
      };
      state.report = null;
      state.selected = new Set();
      state.term = "";
      setActiveRoot("cleanup", "");

      const errors = report.errors?.length ?? 0;
      const skipped = report.skipped?.length ?? 0;
      let summaryText =
        `${formatNumber(recycledPaths.size)} item${recycledPaths.size === 1 ? "" : "s"} sent to the Recycle Bin · ` +
        `${formatBytes(recycled)} reclaimed`;
      if (skipped > 0) summaryText += ` · ${formatNumber(skipped)} skipped`;
      if (errors > 0) summaryText += ` · ${formatNumber(errors)} error${errors === 1 ? "" : "s"}`;
      ctx.toast(summaryText, skipped > 0 || errors > 0 ? "warn" : "info");
      ctx.refreshStatus?.();
    } catch (error) {
      ctx.toast(`Could not recycle the selection: ${String(error)}`, "error");
    } finally {
      state.busy = null;
      state.progress = null;
      renderAll();
      if (state.result) {
        cardBody.querySelector(".org-result__title")?.focus();
      }
    }
  }

  // ----------------------------------------------------------------- events
  browse.addEventListener("click", () => void pickFolder());
  suggestButton.addEventListener("click", () => void analyze());
  pathInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void analyze();
    }
  });
  pathInput.addEventListener("input", () => {
    if (state.report && pathInput.value.trim() !== state.root) {
      setActiveRoot("cleanup", "");
      state.report = null;
      state.selected = new Set();
      state.term = "";
    }
    if (state.result) state.result = null;
    state.error = "";
    renderAll();
  });

  selectAll.addEventListener("click", () => {
    state.selected = new Set(suggestions().map((_, index) => index));
    syncRows();
    syncSelection();
  });
  selectNone.addEventListener("click", () => {
    state.selected = new Set();
    syncRows();
    syncSelection();
  });
  selectHigh.addEventListener("click", () => {
    state.selected = new Set();
    suggestions().forEach((item, index) => {
      if (item.confidence === "high") state.selected.add(index);
    });
    syncRows();
    syncSelection();
  });

  ctx.setSearchHandler((value) => {
    state.term = String(value ?? "").trim().toLowerCase();
    if (state.report && !state.result) renderBody();
  });

  renderAll();
}
