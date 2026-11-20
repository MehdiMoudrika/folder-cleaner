// Add-folders modal: one native picker selects a parent; the server returns
// its immediate child folders; this checklist adds any number of them to the
// exclusion list. Add-only: removal stays in the Rules list.

import { icon } from "./icons.js";
import {
  clearSelection,
  createPickerState,
  isExcluded,
  selectAllVisible,
  selectedCount,
  selectedPaths,
  toggleFolder,
  toggleParent,
  visibleFolders,
} from "./exclusion-model.js";
import { chip, el, formatNumber, pathCell } from "./ui.js";

export function pickExcludedFolders({
  parent,
  folders = [],
  excluded = [],
  coversActiveRoots = [],
} = {}) {
  return new Promise((resolve) => {
    const state = createPickerState({
      parent,
      folders,
      excluded,
      coversActiveRoots,
    });
    let settled = false;
    let rowChecks = new Map();

    const dialog = el("dialog", "modal modal--wide exclusion-picker");
    dialog.setAttribute("aria-labelledby", "exclusion-picker-title");
    const panel = el("div", "modal__panel modal__panel--wide");
    const title = el("h2", "modal__title", "Exclude subfolders");
    title.id = "exclusion-picker-title";
    panel.appendChild(title);
    panel.appendChild(el("p", "modal__message", "Choose a folder, then tick any of its subfolders."));
    panel.appendChild(pathCell(parent));

    if (state.coversActiveRoots.length > 0) {
      const warning = el("div", "exclusion-warning");
      warning.appendChild(icon("alert", { size: 18 }));
      const text = el("div");
      text.appendChild(
        el(
          "p",
          "",
          "This folder is, or contains, a current scan folder. Excluding it would make that scan refuse its root, so the folder itself cannot be ticked.",
        ),
      );
      const list = el("ul", "exclusion-warning__paths");
      for (const root of state.coversActiveRoots) {
        const item = el("li");
        item.appendChild(pathCell(root));
        list.appendChild(item);
      }
      text.appendChild(list);
      warning.appendChild(text);
      panel.appendChild(warning);
    }

    const tools = el("div", "exclusion-tools");
    const filter = el("input", "field__input exclusion-tools__filter");
    filter.type = "search";
    filter.placeholder = "Filter folders";
    filter.setAttribute("aria-label", "Filter subfolders by name");
    tools.appendChild(filter);

    const hiddenToggle = el("label", "exclusion-tools__hidden");
    const hiddenCheck = el("input", "plan-check");
    hiddenCheck.type = "checkbox";
    hiddenToggle.append(hiddenCheck, el("span", "", "Show hidden/system"));
    tools.appendChild(hiddenToggle);

    const selectAll = el("button", "btn btn--ghost", "Select all");
    selectAll.type = "button";
    const clear = el("button", "btn btn--ghost", "Clear");
    clear.type = "button";
    tools.append(selectAll, clear);
    panel.appendChild(tools);

    const count = el("p", "exclusion-picker__count", "0 selected");
    count.setAttribute("aria-live", "polite");
    panel.appendChild(count);

    const list = el("div", "exclusion-list");
    list.setAttribute("role", "group");
    list.setAttribute("aria-label", "Subfolders");
    panel.appendChild(list);

    const empty = el("p", "exclusion-list__empty");
    panel.appendChild(empty);

    const actions = el("div", "modal__actions");
    const cancel = el("button", "btn btn--ghost", "Cancel");
    cancel.type = "button";
    const add = el("button", "btn btn--primary", "Add folders");
    add.type = "button";
    add.disabled = true;
    actions.append(cancel, add);
    panel.appendChild(actions);

    function finish(paths) {
      if (settled) return;
      settled = true;
      dialog.close();
      dialog.remove();
      resolve(paths);
    }

    function syncFooter() {
      const total = selectedCount(state);
      count.textContent = `${formatNumber(total)} selected`;
      add.disabled = total === 0;
      add.textContent = total === 0 ? "Add folders" : `Add ${formatNumber(total)} folder${total === 1 ? "" : "s"}`;
    }

    function syncRows() {
      for (const [path, row] of rowChecks) {
        const excluded = isExcluded(state, path);
        row.check.checked = excluded || state.selected.has(path);
        row.check.disabled = excluded;
        row.row.classList.toggle("is-selected", state.selected.has(path));
        row.tag.hidden = !excluded;
      }
      syncFooter();
    }

    function rowFor(folder) {
      const row = el("label", "exclusion-row");
      const check = el("input", "plan-check");
      check.type = "checkbox";
      check.setAttribute("aria-label", `Exclude subfolder ${folder.path}`);
      check.checked = isExcluded(state, folder.path);
      check.disabled = check.checked;
      const body = el("span", "exclusion-row__body");
      body.appendChild(el("span", "exclusion-row__name", folder.name));
      body.title = folder.path;
      const tags = el("span", "exclusion-row__tags");
      if (folder.project) tags.appendChild(chip("Project", "blue"));
      if (folder.hidden) tags.appendChild(chip("Hidden", "neutral"));
      if (folder.system) tags.appendChild(chip("System", "neutral"));
      const excludedTag = chip("Excluded", "coral");
      excludedTag.hidden = !check.checked;
      tags.appendChild(excludedTag);
      body.appendChild(tags);
      row.append(check, body);
      row.classList.toggle("is-selected", state.selected.has(folder.path));
      check.addEventListener("change", () => {
        toggleFolder(state, folder.path, check.checked);
        row.classList.toggle("is-selected", check.checked);
        syncFooter();
      });
      rowChecks.set(folder.path, { row, check, tag: excludedTag });
      return row;
    }

    function parentRow() {
      const row = el("label", "exclusion-row exclusion-row--parent");
      const check = el("input", "plan-check");
      check.type = "checkbox";
      check.setAttribute("aria-label", "Exclude the selected folder itself");
      check.checked = state.parentExcluded || state.parentSelected;
      check.disabled = state.parentExcluded || state.parentDisabled;
      const body = el("span", "exclusion-row__body");
      body.appendChild(el("span", "exclusion-row__name", "This folder itself"));
      body.appendChild(
        el(
          "span",
          "exclusion-row__meta",
          state.parentDisabled
            ? "Disabled: it covers a current scan root."
            : "Covers every subfolder inside it.",
        ),
      );
      const tags = el("span", "exclusion-row__tags");
      const excludedTag = chip("Excluded", "coral");
      excludedTag.hidden = !state.parentExcluded;
      tags.appendChild(excludedTag);
      body.appendChild(tags);
      row.append(check, body);
      check.addEventListener("change", () => {
        toggleParent(state, check.checked);
        row.classList.toggle("is-selected", check.checked && !state.parentExcluded);
        syncFooter();
      });
      return row;
    }

    function renderList() {
      list.replaceChildren(parentRow());
      rowChecks = new Map();
      const visible = visibleFolders(state);
      for (const folder of visible) list.appendChild(rowFor(folder));
      if (state.folders.length === 0) {
        empty.hidden = false;
        empty.textContent = "This folder has no subfolders. You can still exclude the folder itself.";
      } else if (visible.length === 0) {
        empty.hidden = false;
        empty.textContent = "No folders match the current filter.";
      } else {
        empty.hidden = true;
        empty.textContent = "";
      }
      syncFooter();
    }

    filter.addEventListener("input", () => {
      state.filter = filter.value;
      renderList();
    });
    hiddenCheck.addEventListener("change", () => {
      state.showHidden = hiddenCheck.checked;
      renderList();
    });
    selectAll.addEventListener("click", () => {
      selectAllVisible(state);
      syncRows();
    });
    clear.addEventListener("click", () => {
      clearSelection(state);
      renderList();
    });
    cancel.addEventListener("click", () => finish([]));
    add.addEventListener("click", () => finish(selectedPaths(state)));
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      finish([]);
    });
    dialog.addEventListener("close", () => finish([]));

    dialog.appendChild(panel);
    document.body.appendChild(dialog);
    renderList();
    dialog.showModal();
    filter.focus();
  });
}
