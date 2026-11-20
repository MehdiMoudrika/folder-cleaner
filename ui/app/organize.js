// Organize: scan a folder, review the plan, preview the resolved operations,
// then execute behind a confirmation. Nothing here writes to disk until the
// user confirms, and every filesystem string is rendered with textContent.

import { confirmDialog } from "./dialog.js";
import { setActiveRoot } from "./active-roots.js";
import { exclusionSummary } from "./exclusions.js";
import { icon } from "./icons.js";
import { channel, invoke } from "./ipc.js";
import { chip, el, emptyState, formatBytes, formatNumber, pathCell, screenHeader } from "./ui.js";

const CONFLICTS = [
  ["rename", "Rename the incoming file"],
  ["skip", "Skip if the destination exists"],
  ["overwrite_if_newer", "Replace if the incoming file is newer"],
];

const MAX_PREVIEW_ROWS = 60;

export function render(root, ctx) {
  const state = {
    scan: null,
    selected: new Set(),
    conflict: "rename",
    conflictTouched: false,
    busy: null,
    preview: null,
    result: null,
    term: "",
    progress: null,
    error: "",
  };
  // Bumped whenever the selection changes so a preview request from an older
  // selection can never paint over the current one.
  let previewSeq = 0;

  root.appendChild(
    screenHeader(
      "Organize",
      "Scan a folder, review every planned move, then execute. Nothing changes until you press Execute.",
    ),
  );

  const page = el("div", "organize");
  root.appendChild(page);

  // ------------------------------------------------------------ source card
  const sourceCard = el("section", "card org-source");

  const sourceTop = el("div", "org-source__top");

  const pathField = el("div", "field field--path");
  const pathLabel = el("label", "field__label", "Folder to organize");
  pathLabel.htmlFor = "org-path";
  pathField.appendChild(pathLabel);
  const pathRow = el("div", "field__row");
  const pathIcon = el("span", "field__icon");
  pathIcon.appendChild(icon("folder", { size: 18 }));
  const pathInput = el("input", "field__input");
  pathInput.id = "org-path";
  pathInput.type = "text";
  pathInput.placeholder = "C:\\Users\\You\\Downloads";
  pathInput.spellcheck = false;
  pathInput.setAttribute("autocomplete", "off");
  pathInput.setAttribute("aria-label", "Folder to organize");
  const browse = el("button", "btn btn--ghost", "Browse");
  browse.type = "button";
  pathRow.append(pathIcon, pathInput, browse);
  pathField.appendChild(pathRow);
  sourceTop.appendChild(pathField);

  const conflictField = el("div", "field field--conflict");
  const conflictLabel = el("label", "field__label", "If a file already exists");
  conflictLabel.htmlFor = "org-conflict";
  conflictField.appendChild(conflictLabel);
  const conflictSelect = el("select", "select");
  conflictSelect.id = "org-conflict";
  for (const [value, label] of CONFLICTS) {
    const option = el("option", "", label);
    option.value = value;
    conflictSelect.appendChild(option);
  }
  conflictSelect.value = state.conflict;
  conflictField.appendChild(conflictSelect);
  sourceTop.appendChild(conflictField);

  const scanButton = el("button", "btn btn--primary org-source__scan", "Scan folder");
  scanButton.type = "button";
  sourceTop.appendChild(scanButton);

  const metaRow = el("div", "org-source__meta");
  const metaText = el("span", "org-source__status");
  const scanProgress = el("div", "progress-box");
  scanProgress.hidden = true;
  scanProgress.append(
    el("span", "spinner"),
    el("span", "progress-box__label", "Scanning"),
    el("div", "progress progress--indeterminate"),
  );
  const metaError = el("span", "org-source__error");
  metaError.hidden = true;
  metaRow.append(metaText, scanProgress, metaError);

  sourceCard.append(sourceTop, metaRow);
  page.appendChild(sourceCard);
  page.appendChild(exclusionSummary(ctx, { note: "Applied to the next scan" }));

  // -------------------------------------------------------------- plan card
  const planCard = el("section", "card org-plan");
  const planHead = el("header", "org-plan__head");
  const planTitles = el("div", "org-plan__titles");
  const planTitle = el("h2", "org-plan__title", "Plan");
  planTitle.tabIndex = -1;
  const planSub = el("p", "org-plan__sub");
  planTitles.append(planTitle, planSub);

  const tools = el("div", "org-plan__tools");
  const selectAll = el("button", "linkbtn", "Select all");
  const selectNone = el("button", "linkbtn", "Select none");
  const movesOnly = el("button", "linkbtn", "Moves only");
  for (const button of [selectAll, selectNone, movesOnly]) button.type = "button";
  tools.append(selectAll, selectNone, movesOnly);

  planHead.append(planTitles, tools);
  const planBody = el("div", "org-plan__body");
  planCard.append(planHead, planBody);
  page.appendChild(planCard);

  // ---------------------------------------------------------- preview drawer
  const drawer = el("section", "preview-drawer");
  drawer.hidden = true;
  drawer.setAttribute("aria-labelledby", "preview-title");
  const drawerHead = el("header", "preview-drawer__head");
  const drawerTitle = el("h2", "preview-drawer__title", "Preview");
  drawerTitle.id = "preview-title";
  drawerTitle.tabIndex = -1;
  const drawerNote = el("span", "preview-drawer__note", "Preview only. Nothing has moved.");
  const drawerClose = el("button", "preview-drawer__close");
  drawerClose.type = "button";
  drawerClose.setAttribute("aria-label", "Close preview");
  drawerClose.appendChild(icon("close", { size: 16 }));
  drawerHead.append(drawerTitle, drawerNote, drawerClose);
  const drawerBody = el("div", "preview-drawer__body");
  drawer.append(drawerHead, drawerBody);
  page.appendChild(drawer);

  // ----------------------------------------------------------- sticky footer
  const footer = el("footer", "org-footer");
  const footerCounts = el("div", "org-footer__counts");
  const footerProgress = el("div", "progress-box");
  footerProgress.hidden = true;
  const progressSpinner = el("span", "spinner");
  const progressLabel = el("span", "progress-box__label", "Organizing");
  const progressBar = el("div", "progress");
  progressBar.setAttribute("role", "progressbar");
  progressBar.setAttribute("aria-label", "Organizing progress");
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
  const moveIndices = () =>
    (state.scan?.plan.actions ?? [])
      .map((action, index) => (action.action === "move" ? index : -1))
      .filter((index) => index >= 0);

  const moveCount = () => moveIndices().length;

  const selectedActions = () =>
    (state.scan?.plan.actions ?? []).filter(
      (action, index) => action.action === "move" && state.selected.has(index),
    );

  const canRun = () =>
    Boolean(state.scan) && state.selected.size > 0 && state.busy === null && !state.result;

  function buildPlan(actions) {
    return {
      ...state.scan.plan,
      conflict: state.conflict,
      actions,
    };
  }

  function matches(action) {
    if (!state.term) return true;
    return [action.src, action.dst, action.path, action.rule, action.reason, action.kind]
      .filter(Boolean)
      .join(" ")
      .toLowerCase()
      .includes(state.term);
  }

  // --------------------------------------------------------------- rendering
  function renderAll() {
    renderSource();
    renderPlanHead();
    renderBody();
    renderDrawer();
    renderFooter();
    applyBusy();
  }

  function renderSource() {
    if (state.busy === "scan") {
      metaText.textContent = `Scanning ${pathInput.value.trim() || "folder"}...`;
    } else if (state.result) {
      const report = state.result.report ?? {};
      const count = report.moves?.length ?? 0;
      metaText.textContent = `${formatNumber(count)} organized · ${formatBytes(report.bytes ?? 0)} moved · run ${state.result.runId}`;
    } else if (state.scan) {
      const parts = [
        `${formatNumber(state.scan.files)} files`,
        formatBytes(state.scan.bytes),
        `${formatNumber(moveCount())} move${moveCount() === 1 ? "" : "s"} planned`,
      ];
      if (state.scan.skipped > 0) parts.push(`${formatNumber(state.scan.skipped)} excluded`);
      if (state.scan.errors > 0) parts.push(`${formatNumber(state.scan.errors)} scan errors`);
      metaText.textContent = parts.join(" · ");
    } else {
      metaText.textContent = "Nothing moves until you press Execute.";
    }

    metaError.hidden = !state.error;
    metaError.textContent = state.error;
    scanProgress.hidden = state.busy !== "scan";
  }

  function renderPlanHead() {
    const show = Boolean(state.scan) && !state.result;
    tools.hidden = !show;
    planSub.textContent = state.busy === "scan"
      ? "Reading the folder and matching rules."
      : state.result
        ? "The run is recorded in History."
        : state.scan
          ? `${formatNumber(state.selected.size)} of ${formatNumber(moveCount())} selected · ` +
            `${formatNumber(state.scan.plan.actions.length - moveCount())} skipped · ` +
            `${formatNumber(state.scan.errors)} errors`
          : "Scan a folder to see what would move.";
    for (const button of [selectAll, selectNone, movesOnly]) {
      button.disabled = !show || state.busy !== null;
    }
  }

  function scanningBlock() {
    const box = el("div", "org-scanning");
    box.append(
      el("span", "spinner"),
      el("span", "", "Reading the folder and matching rules..."),
    );
    return box;
  }

  function renderBody() {
    planBody.replaceChildren();

    if (state.busy === "scan") {
      planBody.appendChild(scanningBlock());
      return;
    }

    if (state.result) {
      planBody.appendChild(resultBlock());
      return;
    }

    if (!state.scan) {
      planBody.appendChild(
        emptyState({
          title: "No plan yet",
          body: "Choose a folder and scan. Every move is listed here, and nothing changes until you press Execute.",
          actionLabel: "Choose a folder",
          onAction: pickFolder,
        }),
      );
      return;
    }

    const actions = state.scan.plan.actions;
    if (actions.length === 0) {
      planBody.appendChild(
        emptyState({
          title: "Nothing to organize",
          body: "This folder has no files the rules would move. Try another folder, or adjust the rules first.",
          actionLabel: "Pick another folder",
          onAction: pickFolder,
        }),
      );
      return;
    }

    planBody.appendChild(buildTable(actions));
  }

  function buildTable(actions) {
    const wrap = el("div", "plan-table-wrap");
    const table = el("table", "plan-table");

    const head = el("thead");
    const headRow = el("tr");
    const checkHead = el("th", "plan-table__check");
    const headerCheck = el("input", "plan-check");
    headerCheck.type = "checkbox";
    headerCheck.setAttribute("aria-label", "Select every move");
    headerCheck.addEventListener("change", () => {
      state.selected = new Set(headerCheck.checked ? moveIndices() : []);
      syncRows();
      syncSelection();
    });
    checkHead.appendChild(headerCheck);
    for (const [label, className] of [
      ["Action", "plan-table__action"],
      ["Source", ""],
      ["Destination", ""],
      ["Rule", "plan-table__rule"],
    ]) {
      const th = el("th", className, label);
      th.scope = "col";
      headRow.appendChild(th);
    }
    headRow.prepend(checkHead);
    head.appendChild(headRow);
    table.appendChild(head);

    const body = el("tbody");
    const visible = actions
      .map((action, index) => ({ action, index }))
      .filter(({ action }) => matches(action));

    if (visible.length === 0) {
      const row = el("tr");
      const cell = el("td");
      cell.colSpan = 5;
      cell.appendChild(
        el("p", "plan-empty", `No rows match "${state.term}".`),
      );
      row.appendChild(cell);
      body.appendChild(row);
    }

    for (const { action, index } of visible) {
      const isMove = action.action === "move";
      const row = el("tr", `plan-row plan-row--${action.action}`);
      if (isMove && state.selected.has(index)) row.classList.add("is-selected");

      const checkCell = el("td", "plan-table__check");
      const check = el("input", "plan-check");
      check.type = "checkbox";
      check.dataset.index = String(index);
      check.checked = isMove && state.selected.has(index);
      check.disabled = !isMove;
      check.setAttribute(
        "aria-label",
        isMove ? `Include ${String(action.src ?? "").split(/[\\/]/).pop()} in this run` : "Skip rows are informational",
      );
      check.addEventListener("change", () => {
        if (check.checked) state.selected.add(index);
        else state.selected.delete(index);
        row.classList.toggle("is-selected", check.checked);
        syncSelection();
      });
      checkCell.appendChild(check);
      row.appendChild(checkCell);

      const badgeCell = el("td");
      badgeCell.appendChild(
        action.action === "move"
          ? chip("Move", "teal")
          : action.action === "delete"
            ? chip("Delete", "coral")
            : chip("Skip", "neutral"),
      );
      row.appendChild(badgeCell);

      const sourceCell = el("td");
      sourceCell.appendChild(pathCell(action.src ?? action.path, { muted: !isMove }));
      row.appendChild(sourceCell);

      const targetCell = el("td");
      if (isMove) targetCell.appendChild(pathCell(action.dst));
      else targetCell.appendChild(el("span", "plan-row__reason", action.reason ?? ""));
      row.appendChild(targetCell);

      const ruleCell = el("td", "plan-table__rule");
      if (isMove && action.rule) {
        const ruleChip = chip(String(action.rule), "blue");
        ruleChip.title = String(action.rule);
        ruleCell.appendChild(ruleChip);
      }
      row.appendChild(ruleCell);

      body.appendChild(row);
    }

    table.appendChild(body);
    wrap.appendChild(table);

    // Reflect the current selection before the table is painted.
    const moves = moveIndices();
    const picked = moves.filter((index) => state.selected.has(index)).length;
    headerCheck.checked = moves.length > 0 && picked === moves.length;
    headerCheck.indeterminate = picked > 0 && picked < moves.length;

    return wrap;
  }

  function resultBlock() {
    const report = state.result.report ?? {};
    const box = el("section", "org-result");
    const head = el("div", "org-result__head");
    const badge = el("span", "org-result__icon");
    badge.appendChild(icon("check", { size: 20 }));
    const text = el("div", "org-result__text");
    const count = report.moves?.length ?? 0;
    const title = el("h3", "org-result__title", `${formatNumber(count)} file${count === 1 ? "" : "s"} organized`);
    title.tabIndex = -1;
    text.append(
      title,
      el(
        "p",
        "org-result__meta",
        `${formatBytes(report.bytes ?? 0)} moved · run ${state.result.runId} · undo lives in History`,
      ),
    );
    head.append(badge, text);

    const actions = el("div", "org-result__actions");
    const again = el("button", "btn btn--ghost", "Scan this folder again");
    again.type = "button";
    again.addEventListener("click", () => void scanFolder());
    const history = el("button", "btn btn--primary", "Open history");
    history.type = "button";
    history.addEventListener("click", () => ctx.navigate("history"));
    actions.append(again, history);

    box.append(head, actions);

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

  function previewSection(title, rows, emptyText, listClass = "preview-list") {
    const section = el("section", "preview-section");
    const head = el("h3", "preview-section__title");
    head.append(el("span", "", title), el("span", "preview-section__count", formatNumber(rows.length)));
    section.appendChild(head);
    if (rows.length === 0) {
      section.appendChild(el("p", "preview-section__empty", emptyText));
      return section;
    }
    const list = el("ul", listClass);
    for (const row of rows) list.appendChild(row);
    section.appendChild(list);
    return section;
  }

  function renderDrawer() {
    drawer.hidden = !state.preview;
    if (!state.preview) return;

    const report = state.preview;
    drawerNote.textContent = state.busy === "preview"
      ? "Building preview..."
      : "Preview only. Nothing has moved.";

    drawerBody.replaceChildren();

    const moves = report.moves ?? [];
    const moveRows = moves.slice(0, MAX_PREVIEW_ROWS).map((entry) => {
      const row = el("li", "preview-row");
      const arrow = el("span", "preview-row__arrow");
      arrow.appendChild(icon("arrow", { size: 14 }));
      row.append(pathCell(entry.src), arrow, pathCell(entry.dst));
      return row;
    });
    if (moves.length > MAX_PREVIEW_ROWS) {
      moveRows.push(
        el("li", "preview-row__more", `+${formatNumber(moves.length - MAX_PREVIEW_ROWS)} more moves`),
      );
    }
    drawerBody.appendChild(
      previewSection("Will move", moveRows, "No moves resolve; check the selection."),
    );

    const skipped = report.skipped ?? [];
    if (skipped.length > 0) {
      const rows = skipped.slice(0, MAX_PREVIEW_ROWS).map((entry) => {
        const row = el("li", "preview-note");
        row.append(pathCell(entry.path, { muted: true }), el("span", "preview-note__reason", entry.reason));
        return row;
      });
      if (skipped.length > MAX_PREVIEW_ROWS) {
        rows.push(
          el("li", "preview-row__more", `+${formatNumber(skipped.length - MAX_PREVIEW_ROWS)} more skipped`),
        );
      }
      drawerBody.appendChild(
        previewSection("Skipped", rows, "Nothing was skipped.", "preview-list preview-list--notes"),
      );
    }

    const errors = report.errors ?? [];
    if (errors.length > 0) {
      const rows = errors.slice(0, MAX_PREVIEW_ROWS).map((entry) => {
        const row = el("li", "preview-note preview-note--error");
        row.append(pathCell(entry.path, { muted: true }), el("span", "preview-note__reason", entry.reason));
        return row;
      });
      drawerBody.appendChild(
        previewSection("Errors", rows, "No errors.", "preview-list preview-list--notes"),
      );
    }
  }

  function renderFooter() {
    footer.hidden = Boolean(state.result);
    footerCounts.replaceChildren();
    if (state.result) {
      footerCounts.append(
        el("strong", "", "Run complete"),
        el("span", "org-footer__meta", `· ${state.result.runId}`),
      );
    } else if (state.scan) {
      const moves = moveCount();
      footerCounts.append(
        el(
          "strong",
          "",
          `${formatNumber(state.selected.size)} of ${formatNumber(moves)} move${moves === 1 ? "" : "s"} selected`,
        ),
        el("span", "org-footer__meta", `· ${formatNumber(state.scan.files)} files scanned`),
      );
    } else {
      footerCounts.append(
        el("strong", "", "No plan yet"),
        el("span", "org-footer__meta", "· scan a folder first"),
      );
    }

    footerActions.replaceChildren();
    const previewButton = el("button", "btn btn--ghost", "Preview");
    previewButton.type = "button";
    previewButton.disabled = !canRun();
    previewButton.addEventListener("click", () => void openPreview());

    const executeButton = el(
      "button",
      "btn btn--primary",
      state.busy === "execute" ? "Organizing..." : "Execute",
    );
    executeButton.type = "button";
    executeButton.disabled = !canRun();
    executeButton.addEventListener("click", () => void executePlan());

    footerActions.append(previewButton, executeButton);

    updateFooterProgress();
  }

  function updateFooterProgress() {
    const active = state.busy === "execute" || state.busy === "preview";
    footerProgress.hidden = !active;
    if (!active) return;
    const progress = state.progress ?? { phase: state.busy, done: 0, total: 0 };
    const total = Number(progress.total) || 0;
    const done = Number(progress.done) || 0;
    progressLabel.textContent = progress.phase === "preview" ? "Previewing" : "Organizing";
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
    planCard.toggleAttribute("inert", busy);
    footer.toggleAttribute("inert", busy);
    footer.setAttribute("aria-busy", String(busy));
  }

  function syncRows() {
    for (const check of planBody.querySelectorAll("input[data-index]")) {
      const index = Number(check.dataset.index);
      check.checked = state.selected.has(index);
      check.closest("tr")?.classList.toggle("is-selected", check.checked);
    }
  }

  function syncSelection() {
    // Any selection change invalidates a preview built for the old selection,
    // including one still in flight.
    previewSeq += 1;
    if (state.preview) {
      state.preview = null;
      renderDrawer();
    }
    const header = planBody.querySelector("thead .plan-check");
    if (header) {
      const moves = moveIndices();
      const picked = moves.filter((index) => state.selected.has(index)).length;
      header.checked = moves.length > 0 && picked === moves.length;
      header.indeterminate = picked > 0 && picked < moves.length;
    }
    planSub.textContent = `${formatNumber(state.selected.size)} of ${formatNumber(moveCount())} selected · ` +
      `${formatNumber((state.scan?.plan.actions.length ?? 0) - moveCount())} skipped · ` +
      `${formatNumber(state.scan?.errors ?? 0)} errors`;
    renderFooter();
  }

  // ---------------------------------------------------------------- actions
  async function pickFolder() {
    if (state.busy) return;
    try {
      const folder = await invoke("pick_folder");
      if (folder) {
        pathInput.value = folder;
        resetPlan();
        pathInput.focus();
      }
    } catch (error) {
      ctx.toast(`Could not open the folder picker: ${String(error)}`, "error");
    }
  }

  function resetPlan() {
    setActiveRoot("organize", "");
    state.scan = null;
    state.selected = new Set();
    state.preview = null;
    state.result = null;
    state.error = "";
    state.term = "";
    state.progress = null;
    renderAll();
  }

  async function scanFolder() {
    if (state.busy) return;
    const path = pathInput.value.trim();
    if (!path) {
      pathInput.focus();
      ctx.toast("Choose a folder to scan first.", "warn");
      return;
    }

    state.busy = "scan";
    state.progress = { phase: "scan", done: 0, total: 0 };
    setActiveRoot("organize", "");
    state.scan = null;
    state.selected = new Set();
    state.preview = null;
    state.result = null;
    state.error = "";
    renderAll();

    try {
      const dto = await invoke("scan_plan", {
        root: path,
        onProgress: channel((progress) => {
          state.progress = {
            phase: progress.phase ?? "",
            done: Number(progress.done) || 0,
            total: Number(progress.total) || 0,
          };
        }),
      });
      state.scan = dto;
      setActiveRoot("organize", dto.plan.root);
      state.selected = new Set(moveIndices());
      if (!state.conflictTouched) {
        state.conflict = dto.plan.conflict || state.conflict;
        conflictSelect.value = state.conflict;
      }
      pathInput.value = dto.plan.root;
      if (moveIndices().length === 0) {
        ctx.toast("Nothing to organize in this folder.", "info");
      }
    } catch (error) {
      state.error = String(error);
      ctx.toast(`Scan failed: ${String(error)}`, "error");
    } finally {
      state.busy = null;
      state.progress = null;
      renderAll();
    }
  }

  async function openPreview() {
    if (!canRun()) return;
    const seq = ++previewSeq;
    const actions = selectedActions();
    state.preview = null;
    state.busy = "preview";
    state.progress = { phase: "preview", done: 0, total: 0 };
    renderAll();
    try {
      const preview = await invoke("preview", { plan: buildPlan(actions) });
      if (seq !== previewSeq) return;
      state.preview = preview;
      renderAll();
      drawer.scrollIntoView({ block: "nearest" });
      drawerTitle.focus();
    } catch (error) {
      if (seq === previewSeq) ctx.toast(`Preview failed: ${String(error)}`, "error");
    } finally {
      if (seq === previewSeq) {
        state.busy = null;
        state.progress = null;
        renderAll();
      } else if (state.busy === "preview") {
        state.busy = null;
        state.progress = null;
        renderFooter();
      }
    }
  }

  async function executePlan() {
    if (!canRun()) return;
    const actions = selectedActions();
    const moves = actions.length;
    const root = state.scan.plan.root;
    const skipped = state.scan.plan.actions.length - moveCount();

    const confirmed = await confirmDialog({
      title: "Organize these files?",
      message:
        `This moves ${formatNumber(moves)} file${moves === 1 ? "" : "s"} inside ${root}. ` +
        "Every move is journaled, and Undo in History can reverse the whole run.",
      details: [
        ["Moves", formatNumber(moves)],
        ["Skipped", formatNumber(skipped)],
        ["Folder", root],
      ],
      confirmLabel: `Move ${formatNumber(moves)} file${moves === 1 ? "" : "s"}`,
      cancelLabel: "Cancel",
    });
    if (!confirmed) {
      ctx.toast("Nothing was moved.", "info");
      return;
    }

    state.busy = "execute";
    state.progress = { phase: "execute", done: 0, total: moves };
    state.error = "";
    renderAll();

    try {
      const executed = await invoke("execute", {
        plan: buildPlan(actions),
        onProgress: channel((progress) => {
          state.progress = {
            phase: progress.phase ?? "",
            done: Number(progress.done) || 0,
            total: Number(progress.total) || 0,
          };
          updateFooterProgress();
        }),
      });
      state.result = { runId: executed.runId, report: executed.report ?? {} };
      setActiveRoot("organize", "");
      state.scan = null;
      state.selected = new Set();
      state.preview = null;
      state.term = "";

      const report = state.result.report;
      const count = report.moves?.length ?? 0;
      const errors = report.errors?.length ?? 0;
      const summary =
        `${formatNumber(count)} file${count === 1 ? "" : "s"} organized · ` +
        `${formatBytes(report.bytes ?? 0)} moved`;
      ctx.toast(
        errors > 0 ? `${summary} · ${formatNumber(errors)} error${errors === 1 ? "" : "s"}` : summary,
        errors > 0 ? "warn" : "info",
      );
      ctx.refreshStatus?.();
    } catch (error) {
      ctx.toast(`Could not organize the folder: ${String(error)}`, "error");
    } finally {
      state.busy = null;
      state.progress = null;
      renderAll();
      if (state.result) {
        planBody.querySelector(".org-result__title")?.focus();
      }
    }
  }

  // ----------------------------------------------------------------- events
  browse.addEventListener("click", () => void pickFolder());
  scanButton.addEventListener("click", () => void scanFolder());
  pathInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void scanFolder();
    }
  });
  pathInput.addEventListener("input", () => {
    if (state.scan && pathInput.value.trim() !== state.scan.plan.root) {
      setActiveRoot("organize", "");
      state.scan = null;
      state.selected = new Set();
      state.preview = null;
      state.term = "";
    }
    if (state.result) state.result = null;
    state.error = "";
    renderAll();
  });
  conflictSelect.addEventListener("change", () => {
    state.conflictTouched = true;
    state.conflict = conflictSelect.value;
    // The existing preview was built with the old policy.
    state.preview = null;
    renderAll();
  });

  selectAll.addEventListener("click", () => {
    state.selected = new Set(moveIndices());
    syncRows();
    syncSelection();
  });
  selectNone.addEventListener("click", () => {
    state.selected = new Set();
    syncRows();
    syncSelection();
  });
  movesOnly.addEventListener("click", () => {
    state.selected = new Set(moveIndices());
    syncRows();
    syncSelection();
  });

  drawerClose.addEventListener("click", () => {
    state.preview = null;
    renderAll();
    planTitle.focus();
  });

  ctx.setSearchHandler((value) => {
    state.term = String(value ?? "").trim().toLowerCase();
    if (state.scan && !state.result) renderBody();
  });

  // Honour the configured conflict policy without overriding a choice the
  // user already made on this screen.
  void (async () => {
    try {
      const config = await invoke("config_load");
      const saved = config?.settings?.conflict;
      if (!state.conflictTouched && !state.scan && CONFLICTS.some(([value]) => value === saved)) {
        state.conflict = saved;
        conflictSelect.value = saved;
      }
    } catch {
      // The engine default (rename) is a valid fallback.
    }
  })();

  renderAll();
}
