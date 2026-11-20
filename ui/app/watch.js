// Watch: opt-in folder watching. The screen edits the settings and applies
// them; the backend owns the threads. The feed is a live, session-only view
// of watch://event, newest first, capped at 200 lines.

import { exclusionSummary } from "./exclusions.js";
import { icon } from "./icons.js";
import { invoke, listen } from "./ipc.js";
import { el, formatNumber, pathCell, screenHeader } from "./ui.js";

const FEED_CAP = 200;

let generation = 0;
let activeUnlisten = null;

function folderKey(folders) {
  return (folders ?? [])
    .map((folder) => String(folder).replace(/[\\/]+$/, "").toLowerCase())
    .sort()
    .join("|");
}

function eventTime(iso) {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

export function render(root, ctx) {
  const token = ++generation;
  const state = {
    status: null,
    form: { enabled: false, folders: [], debounce: 5 },
    dirty: false,
    saving: false,
    picking: false,
    loaded: false,
    error: "",
    feed: [],
  };

  root.appendChild(
    screenHeader(
      "Watch",
      "Watch folders move new files into place. Watch runs never delete anything.",
    ),
  );

  const page = el("div", "watch");
  root.appendChild(page);

  // ----------------------------------------------------------------- banner
  const banner = el("section", "watch-banner");
  const bannerIcon = el("span", "watch-banner__icon");
  bannerIcon.appendChild(icon("check", { size: 16 }));
  const bannerText = el("p", "watch-banner__text");
  bannerText.append(
    el("strong", "", "Move only, always journaled. "),
    el(
      "span",
      "",
      "Watch passes never delete files, and every non-empty pass appears in History with an undo. Closing the window keeps watching from the tray.",
    ),
  );
  banner.append(bannerIcon, bannerText);
  page.appendChild(banner);
  page.appendChild(
    exclusionSummary(ctx, { note: "Re-read before every watch pass" }),
  );

  // --------------------------------------------------------------- controls
  const card = el("section", "card watch-card");
  const head = el("header", "watch-head");
  const titles = el("div", "watch-head__titles");
  const titleRow = el("div", "watch-title-row");
  const statusPill = el("span", "watch-state");
  const statusDot = el("span", "watch-dot");
  const statusText = el("span", "", "Reading status...");
  statusPill.append(statusDot, statusText);
  const unsaved = el("span", "rules-status", "Unsaved changes");
  unsaved.hidden = true;
  titleRow.append(el("h2", "watch-title", "Watcher"), statusPill, unsaved);
  const appliedMeta = el("p", "watch-sub", "");
  titles.append(
    titleRow,
    appliedMeta,
  );

  const headActions = el("div", "watch-actions");
  const applyButton = el("button", "btn btn--primary", "Apply");
  applyButton.type = "button";
  const stopButton = el("button", "btn btn--ghost");
  stopButton.type = "button";
  stopButton.append(icon("stop", { size: 14 }), el("span", "", "Stop watching"));
  headActions.append(applyButton, stopButton);
  head.append(titles, headActions);

  const body = el("div", "watch-body");

  const switchRow = el("label", "switch");
  const toggle = el("input", "switch__input");
  toggle.type = "checkbox";
  toggle.setAttribute("role", "switch");
  toggle.addEventListener("change", () => {
    state.form.enabled = toggle.checked;
    updateUi();
  });
  const track = el("span", "switch__track");
  const switchText = el("span", "switch__text");
  switchText.append(
    el("strong", "", "Watch mode"),
    el("span", "", "Apply to start or stop the watchers for the folders below."),
  );
  switchRow.append(toggle, track, switchText);
  body.appendChild(switchRow);

  const debounceRow = el("div", "watch-debounce");
  const debounceLabel = el("span", "watch-label", "Quiet period");
  const slider = el("input", "watch-slider");
  slider.type = "range";
  slider.min = "1";
  slider.max = "60";
  slider.step = "1";
  slider.setAttribute("aria-label", "Quiet period before a watch pass");
  const sliderValue = el("output", "watch-debounce__value", "5 s");
  const debounceHint = el(
    "p",
    "watch-hint",
    "Wait this many seconds after the last change before organizing.",
  );
  slider.addEventListener("input", () => {
    state.form.debounce = Number(slider.value) || 5;
    sliderValue.textContent = `${state.form.debounce} s`;
    updateUi();
  });
  debounceRow.append(debounceLabel, slider, sliderValue);
  body.append(debounceRow, debounceHint);

  const foldersHead = el("div", "watch-folders__head");
  foldersHead.appendChild(el("span", "watch-label", "Watched folders"));
  const addButton = el("button", "btn btn--ghost watch-add");
  addButton.type = "button";
  addButton.append(icon("plus", { size: 14 }), el("span", "", "Add folder"));
  foldersHead.appendChild(addButton);
  const folderList = el("div", "watch-folder-list");
  const folderHint = el(
    "p",
    "watch-hint",
    "Add folders to watch. Closing the window keeps them watched from the tray.",
  );
  body.append(foldersHead, folderList, folderHint);

  const errorRow = el("div", "watch-error");
  errorRow.hidden = true;
  const errorText = el("span", "");
  const retry = el("button", "linkbtn", "Retry");
  retry.type = "button";
  retry.hidden = true;
  errorRow.append(errorText, retry);
  body.appendChild(errorRow);

  card.append(head, body);
  page.appendChild(card);

  // -------------------------------------------------------------------- feed
  const feedCard = el("section", "card watch-feed-card");
  const feedHead = el("header", "watch-feed-head");
  const feedTitles = el("div", "watch-feed-titles");
  const feedCount = el("span", "watch-feed-count", "No events yet");
  feedTitles.append(el("h2", "watch-title", "Live feed"), feedCount);
  const clearFeed = el("button", "linkbtn", "Clear");
  clearFeed.type = "button";
  clearFeed.disabled = true;
  feedHead.append(feedTitles, clearFeed);
  const feedList = el("ul", "watch-feed");
  feedCard.append(feedHead, feedList);
  page.appendChild(feedCard);

  // ---------------------------------------------------------------- helpers
  function computeDirty() {
    if (!state.status) return false;
    return (
      Boolean(state.form.enabled) !== Boolean(state.status.enabled) ||
      Number(state.form.debounce) !== Number(state.status.debounceSecs) ||
      folderKey(state.form.folders) !== folderKey(state.status.folders)
    );
  }

  function populateForm() {
    toggle.checked = Boolean(state.form.enabled);
    slider.value = String(state.form.debounce);
    sliderValue.textContent = `${state.form.debounce} s`;
    renderFolders();
  }

  function renderFolders() {
    folderList.replaceChildren();
    if (state.form.folders.length === 0) {
      folderList.appendChild(el("p", "watch-empty", "No folders yet. Add one to start watching."));
    } else {
      state.form.folders.forEach((folder, index) => {
        const row = el("div", "watch-folder");
        row.appendChild(pathCell(folder));
        const remove = el("button", "watch-folder__remove");
        remove.type = "button";
        remove.setAttribute("aria-label", `Remove ${folder} from the watch list`);
        remove.title = "Remove folder";
        remove.appendChild(icon("trash", { size: 15 }));
        remove.disabled = state.saving;
        remove.addEventListener("click", () => {
          state.form.folders.splice(index, 1);
          renderFolders();
          updateUi();
        });
        row.appendChild(remove);
        folderList.appendChild(row);
      });
    }

    if (state.form.enabled && state.form.folders.length === 0) {
      folderHint.textContent = "Add at least one folder, or turn Watch mode off before applying.";
      folderHint.classList.add("watch-hint--warn");
    } else {
      folderHint.textContent =
        "Add folders to watch. Closing the window keeps them watched from the tray.";
      folderHint.classList.remove("watch-hint--warn");
    }
  }

  function renderStatus() {
    const status = state.status;
    const active = Number(status?.active) || 0;
    const total = (status?.folders ?? []).length;
    let label = "Reading status...";
    let tone = "off";

    if (status) {
      if (status.enabled && active > 0) {
        label =
          active === total
            ? `Watching ${formatNumber(active)} folder${active === 1 ? "" : "s"}`
            : `${formatNumber(active)} of ${formatNumber(total)} folders active`;
        tone = active === total ? "on" : "warn";
      } else if (status.enabled) {
        label = "Enabled, no watcher running";
        tone = "warn";
      } else {
        label = "Off";
        tone = "off";
      }
    }

    statusText.textContent = label;
    statusPill.dataset.on = String(tone === "on");
    statusPill.dataset.warn = String(tone === "warn");
    appliedMeta.textContent = status
      ? `Applied: ${formatNumber(total)} folder${total === 1 ? "" : "s"} · ${formatNumber(status.debounceSecs)} s quiet`
      : "Reading the saved watch settings...";
  }

  function renderError() {
    errorRow.hidden = !state.error;
    errorText.textContent = state.error;
    retry.hidden = !state.error || state.loaded;
  }

  function renderFeed() {
    feedList.replaceChildren();
    feedCount.textContent =
      state.feed.length === 0
        ? "No events yet"
        : `${formatNumber(state.feed.length)} event${state.feed.length === 1 ? "" : "s"} · newest first`;
    clearFeed.disabled = state.feed.length === 0;

    if (state.feed.length === 0) {
      feedList.appendChild(
        el(
          "li",
          "watch-feed-empty",
          "Events appear here as folders change. Watch passes only move files.",
        ),
      );
      return;
    }

    for (const event of state.feed) {
      const row = el("li", `watch-event watch-event--${event.kind ?? "started"}`);
      row.appendChild(el("span", "watch-event__time", eventTime(event.at)));

      const body = el("div", "watch-event__body");
      if (event.kind === "organized") {
        const moves = Number(event.moves) || 0;
        const idle = moves === 0;
        if (idle) row.classList.add("watch-event--idle");
        body.appendChild(
          el(
            "strong",
            "watch-event__title",
            idle
              ? "Checked · no files to move"
              : `Organized ${formatNumber(moves)} file${moves === 1 ? "" : "s"}`,
          ),
        );
        body.appendChild(el("span", "watch-event__root", event.root ?? ""));
        if (!idle && event.run_id) {
          body.appendChild(el("span", "watch-event__run", `run ${event.run_id}`));
        }
      } else if (event.kind === "error") {
        body.appendChild(el("strong", "watch-event__title", "Watcher error"));
        body.appendChild(el("span", "watch-event__detail", event.message ?? ""));
      } else if (event.kind === "stopped") {
        body.appendChild(el("strong", "watch-event__title", "Stopped watching"));
        body.appendChild(el("span", "watch-event__root", event.root ?? ""));
      } else {
        body.appendChild(el("strong", "watch-event__title", "Started watching"));
        body.appendChild(el("span", "watch-event__root", event.root ?? ""));
      }
      row.appendChild(body);
      feedList.appendChild(row);
    }
  }

  function updateUi() {
    state.dirty = computeDirty();
    const resume = Boolean(state.status?.enabled) && (Number(state.status?.active) || 0) === 0;
    const watching = Boolean(state.status?.enabled) && (Number(state.status?.active) || 0) > 0;
    const applyNeeded = state.dirty || resume || watching;
    applyButton.disabled =
      !state.loaded ||
      state.saving ||
      !applyNeeded ||
      (state.form.enabled && state.form.folders.length === 0);
    stopButton.disabled =
      !state.loaded ||
      state.saving ||
      (!state.status?.enabled && (Number(state.status?.active) || 0) === 0);
    addButton.disabled = !state.loaded || state.saving || state.picking;
    toggle.disabled = !state.loaded || state.saving;
    slider.disabled = !state.loaded || state.saving;
    unsaved.hidden = !state.dirty;
    applyButton.textContent = state.saving ? "Applying..." : "Apply";
    addButton.lastElementChild.textContent = state.picking ? "Choosing..." : "Add folder";
    renderStatus();
    renderError();
  }

  function renderAll() {
    populateForm();
    updateUi();
    renderFeed();
  }

  // ---------------------------------------------------------------- actions
  async function addFolder() {
    if (!state.loaded || state.saving || state.picking) return;
    state.picking = true;
    updateUi();
    try {
      const folder = await invoke("pick_folder");
      if (folder) {
        const exists = state.form.folders.some(
          (item) => folderKey([item]) === folderKey([folder]),
        );
        if (exists) {
          ctx.toast("That folder is already in the watch list.", "warn");
        } else {
          state.form.folders.push(folder);
          renderFolders();
        }
      }
    } catch (error) {
      ctx.toast(`Could not open the folder picker: ${String(error)}`, "error");
    } finally {
      state.picking = false;
      updateUi();
    }
  }

  async function applyWatch() {
    if (!state.loaded || state.saving) return;
    if (state.form.enabled && state.form.folders.length === 0) {
      state.error = "Add at least one folder before enabling watch mode.";
      updateUi();
      return;
    }

    state.saving = true;
    state.error = "";
    updateUi();
    try {
      const result = await invoke("watch_apply", {
        settings: {
          enabled: state.form.enabled,
          folders: state.form.folders,
          debounceSecs: state.form.debounce,
        },
      });
      state.status = result;
      state.form = {
        enabled: Boolean(result.enabled),
        folders: [...(result.folders ?? [])],
        debounce: Number(result.debounceSecs) || 5,
      };
      state.dirty = false;
      ctx.toast(
        result.enabled
          ? `Watching ${formatNumber(result.active)} folder${result.active === 1 ? "" : "s"}.`
          : "Watch mode is off.",
        "info",
      );
      ctx.refreshStatus?.();
    } catch (error) {
      state.error = String(error);
      ctx.toast(`Could not apply watch settings: ${String(error)}`, "error");
    } finally {
      state.saving = false;
      renderAll();
    }
  }

  async function stopWatch() {
    if (!state.loaded || state.saving) return;
    state.saving = true;
    state.error = "";
    updateUi();
    try {
      const result = await invoke("watch_stop");
      state.status = result;
      state.form.enabled = false;
      state.dirty = computeDirty();
      ctx.toast("Watch mode stopped.", "info");
      ctx.refreshStatus?.();
    } catch (error) {
      state.error = String(error);
      ctx.toast(`Could not stop watching: ${String(error)}`, "error");
    } finally {
      state.saving = false;
      renderAll();
    }
  }

  // ------------------------------------------------------------------- load
  async function load() {
    state.loaded = false;
    state.error = "";
    updateUi();
    try {
      const status = await invoke("watch_status");
      if (token !== generation) return;
      state.status = status;
      state.form = {
        enabled: Boolean(status.enabled),
        folders: [...(status.folders ?? [])],
        debounce: Number(status.debounceSecs) || 5,
      };
      state.loaded = true;
      state.dirty = false;
      renderAll();
    } catch (error) {
      if (token !== generation) return;
      state.loaded = false;
      state.status = null;
      state.error = String(error);
      updateUi();
      ctx.toast(`Could not read watch settings: ${String(error)}`, "error");
    }
  }

  // ---------------------------------------------------------------- events
  function pushEvent(event) {
    state.feed.unshift(event);
    if (state.feed.length > FEED_CAP) state.feed.length = FEED_CAP;
    if (state.loaded) renderFeed();
  }

  applyButton.addEventListener("click", () => void applyWatch());
  stopButton.addEventListener("click", () => void stopWatch());
  addButton.addEventListener("click", () => void addFolder());
  retry.addEventListener("click", () => void load());
  clearFeed.addEventListener("click", () => {
    state.feed = [];
    renderFeed();
  });

  if (activeUnlisten) {
    activeUnlisten();
    activeUnlisten = null;
  }

  const register = (event, handler) => {
    listen(event, handler)
      .then((unlisten) => {
        if (token !== generation) unlisten();
        else {
          const previous = activeUnlisten;
          activeUnlisten = () => {
            previous?.();
            unlisten();
          };
        }
      })
      .catch(() => {});
  };

  register("watch://event", (event) => {
    if (token !== generation) return;
    pushEvent(event.payload ?? {});
  });
  register("watch://status", (event) => {
    if (token !== generation) return;
    const status = event.payload;
    if (!status) return;
    state.status = status;
    if (!state.dirty) {
      state.form = {
        enabled: Boolean(status.enabled),
        folders: [...(status.folders ?? [])],
        debounce: Number(status.debounceSecs) || 5,
      };
      renderAll();
    } else {
      updateUi();
    }
  });

  ctx.onLeave(() => {
    generation += 1;
    activeUnlisten?.();
    activeUnlisten = null;
  });

  void load();
}
