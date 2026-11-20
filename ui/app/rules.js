// Rules: an ordered editor for the rule list plus the safety settings that
// shape every scan. Saving goes through the core compiler, so an invalid glob,
// regex or destination is reported by the engine and never reaches disk.

import { confirmDialog } from "./dialog.js";
import { takeExclusionsFocus } from "./exclusions.js";
import { activeRoots } from "./active-roots.js";
import { pickExcludedFolders } from "./exclusion-picker.js";
import { mergeExcluded, pathKey } from "./exclusion-model.js";
import { icon } from "./icons.js";
import { invoke } from "./ipc.js";
import { el, emptyState, formatNumber, pathCell, screenHeader } from "./ui.js";

const CONFLICTS = [
  ["rename", "Rename the incoming file"],
  ["skip", "Skip if the destination exists"],
  ["overwrite_if_newer", "Replace if the incoming file is newer"],
];

const CONDITION_KEYS = [
  "nameGlob",
  "nameRegex",
  "minSize",
  "maxSize",
  "modifiedAfter",
  "modifiedBefore",
  "createdAfter",
  "createdBefore",
  "sourceUnder",
];

export function render(root, ctx) {
  const state = {
    config: null,
    rules: [],
    settings: {
      conflict: "rename",
      includeHidden: false,
      includeSystem: false,
      protectSystem: true,
      extraProtected: [],
      excludeGlobs: [],
    },
    loaded: false,
    pickingExclusion: false,
    missingExclusions: new Set(),
    rulesDirty: false,
    settingsDirty: false,
    savingRules: false,
    savingSettings: false,
    banner: "",
    settingsBanner: "",
  };

  root.appendChild(
    screenHeader(
      "Rules",
      "Order matters: the first matching rule claims the file. Your rules run before the built-in catalog.",
    ),
  );

  const page = el("div", "rules");
  root.appendChild(page);

  // ------------------------------------------------------------- rules card
  const rulesCard = el("section", "card rules-card");
  const rulesHead = el("header", "rules-head");
  const rulesTitles = el("div", "rules-head__titles");
  const rulesTitleRow = el("div", "rules-title-row");
  const ruleCount = el("span", "rules-count");
  const rulesStatus = el("span", "rules-status", "Unsaved changes");
  rulesStatus.hidden = true;
  rulesTitleRow.append(el("h2", "rules-title", "Rules"), ruleCount, rulesStatus);
  rulesTitles.append(
    rulesTitleRow,
    el("p", "rules-sub", "The first matching rule wins. Conditions inside a rule are combined with AND."),
  );

  const rulesActions = el("div", "rules-actions");
  const addButton = el("button", "btn btn--ghost");
  addButton.type = "button";
  addButton.append(icon("plus", { size: 16 }), el("span", "", "Add rule"));
  const discardButton = el("button", "btn btn--ghost", "Discard changes");
  discardButton.type = "button";
  const saveRulesButton = el("button", "btn btn--primary", "Save rules");
  saveRulesButton.type = "button";
  rulesActions.append(addButton, discardButton, saveRulesButton);
  rulesHead.append(rulesTitles, rulesActions);

  const rulesBanner = el("div", "rules-banner");
  rulesBanner.hidden = true;
  const rulesBannerIcon = el("span", "rules-banner__icon");
  rulesBannerIcon.appendChild(icon("alert", { size: 16 }));
  const rulesBannerText = el("span", "rules-banner__text");
  rulesBanner.append(rulesBannerIcon, rulesBannerText);

  const rulesList = el("div", "rules-list");
  rulesCard.append(rulesHead, rulesBanner, rulesList);
  page.appendChild(rulesCard);

  // ---------------------------------------------------------- settings card
  const settingsCard = el("section", "card rules-settings");
  const settingsHead = el("header", "rules-head");
  const settingsTitles = el("div", "rules-head__titles");
  const settingsTitleRow = el("div", "rules-title-row");
  const settingsStatus = el("span", "rules-status", "Unsaved changes");
  settingsStatus.hidden = true;
  settingsTitleRow.append(
    el("h2", "rules-title", "Safety and settings"),
    settingsStatus,
  );
  settingsTitles.append(
    settingsTitleRow,
    el("p", "rules-sub", "These apply to scans, watch runs and execute. Saved separately from the rules."),
  );
  const saveSettingsButton = el("button", "btn btn--primary", "Save settings");
  saveSettingsButton.type = "button";
  settingsHead.append(settingsTitles, saveSettingsButton);

  const settingsBanner = el("div", "rules-banner");
  settingsBanner.hidden = true;
  const settingsBannerIcon = el("span", "rules-banner__icon");
  settingsBannerIcon.appendChild(icon("alert", { size: 16 }));
  const settingsBannerText = el("span", "rules-banner__text");
  settingsBanner.append(settingsBannerIcon, settingsBannerText);

  const settingsBody = el("div", "settings-body");
  settingsBody.setAttribute("inert", "");

  const settingsGrid = el("div", "settings-grid");
  const includeHidden = checkRow(
    state,
    "includeHidden",
    "Include hidden files",
    "Also organize files carrying the hidden attribute.",
  );
  const includeSystem = checkRow(
    state,
    "includeSystem",
    "Include system files",
    "Also organize files marked system. Leaving this off is safer.",
  );
  const protectSystem = checkRow(
    state,
    "protectSystem",
    "Protect system paths",
    "Refuse Windows, Program Files and other protected locations.",
  );

  const conflictField = el("div", "field");
  conflictField.appendChild(el("label", "field__label", "When a destination file exists"));
  const conflictSelect = el("select", "select");
  for (const [value, label] of CONFLICTS) {
    const option = el("option", "", label);
    option.value = value;
    conflictSelect.appendChild(option);
  }
  conflictField.appendChild(conflictSelect);
  settingsGrid.append(includeHidden.row, includeSystem.row, protectSystem.row, conflictField);

  const exclusionsBlock = el("div", "field exclusions");
  exclusionsBlock.id = "excluded-subfolders";
  const exclusionsHead = el("div", "exclusions__head");
  exclusionsHead.appendChild(el("span", "field__label", "Excluded subfolders"));
  const exclusionsActions = el("div", "exclusions__actions");
  const clearAllButton = el("button", "btn btn--ghost exclusions__clear", "Clear all");
  clearAllButton.type = "button";
  clearAllButton.hidden = true;
  const addExclusionButton = el("button", "btn btn--ghost exclusions__add");
  addExclusionButton.type = "button";
  addExclusionButton.append(icon("plus", { size: 14 }), el("span", "", "Add folders"));
  exclusionsActions.append(clearAllButton, addExclusionButton);
  exclusionsHead.appendChild(exclusionsActions);
  const exclusionsList = el("div", "exclusions__list");
  const exclusionsHint = el(
    "p",
    "rules-note",
    "Excluded folders are left untouched by Organize, Cleanup and Watch, including everything inside them. Execute refuses them too.",
  );
  exclusionsBlock.append(exclusionsHead, exclusionsList, exclusionsHint);

  const settingsNote = el(
    "p",
    "rules-note",
    "Exclude globs and cleanup thresholds stay in organizer.toml; exclude globs match file or folder names at any depth.",
  );
  settingsBody.append(settingsGrid, exclusionsBlock, settingsNote);
  settingsCard.append(settingsHead, settingsBanner, settingsBody);
  page.appendChild(settingsCard);

  // ---------------------------------------------------------------- helpers
  function checkRow(current, key, title, description) {
    const row = el("label", "settings-check");
    const input = el("input");
    input.type = "checkbox";
    input.dataset.setting = key;
    input.addEventListener("change", () => {
      current.settings[key] = input.checked;
      markSettingsDirty();
    });
    const text = el("span", "settings-check__text");
    text.append(el("strong", "", title), el("span", "", description));
    row.append(input, text);
    return { row, input };
  }

  function loadingBlock() {
    const box = el("div", "catalog-loading");
    box.append(el("span", "spinner"), el("span", "", "Reading organizer.toml..."));
    return box;
  }

  function splitExtensions(text) {
    const seen = new Set();
    const out = [];
    for (let part of String(text ?? "").split(/[,\s]+/)) {
      part = part.trim().replace(/^\.+/, "").toLowerCase();
      if (part && !seen.has(part)) {
        seen.add(part);
        out.push(part);
      }
    }
    return out;
  }

  function textOrNull(value) {
    const text = String(value ?? "").trim();
    return text === "" ? null : text;
  }

  function conditionCount(rule) {
    return CONDITION_KEYS.filter((key) => String(rule[key] ?? "").trim() !== "").length;
  }

  function errorFieldFor(message) {
    const text = String(message).toLowerCase();
    if (text.includes("regex")) return "nameRegex";
    if (text.includes("glob")) return "nameGlob";
    if (text.includes("destination")) return "destination";
    if (text.includes("min_size") || text.includes("min size")) return "minSize";
    if (text.includes("max_size") || text.includes("max size")) return "maxSize";
    if (text.includes("modified_after")) return "modifiedAfter";
    if (text.includes("modified_before")) return "modifiedBefore";
    if (text.includes("created_after")) return "createdAfter";
    if (text.includes("created_before")) return "createdBefore";
    if (text.includes("extension")) return "extensions";
    return "name";
  }

  function toWorkingRule(dto) {
    return {
      name: dto.name ?? "",
      extensions: (dto.extensions ?? []).join(", "),
      destination: dto.destination ?? "",
      nameGlob: dto.nameGlob ?? "",
      nameRegex: dto.nameRegex ?? "",
      minSize: dto.minSize === null || dto.minSize === undefined ? "" : String(dto.minSize),
      maxSize: dto.maxSize === null || dto.maxSize === undefined ? "" : String(dto.maxSize),
      modifiedAfter: dto.modifiedAfter ?? "",
      modifiedBefore: dto.modifiedBefore ?? "",
      createdAfter: dto.createdAfter ?? "",
      createdBefore: dto.createdBefore ?? "",
      sourceUnder: dto.sourceUnder ?? "",
      open: false,
      error: "",
      errorField: "",
    };
  }

  // ----------------------------------------------------------------- rules UI
  function ruleField(rule, card, key, label, options = {}) {
    const field = el("div", `field${options.wide ? " field--wide" : ""}`);
    field.appendChild(el("label", "field__label", label));
    const input = el("input", "input");
    input.type = options.type ?? "text";
    input.value = rule[key] ?? "";
    input.dataset.field = key;
    if (options.placeholder) input.placeholder = options.placeholder;
    if (options.min !== undefined) input.min = String(options.min);
    if (options.step !== undefined) input.step = String(options.step);
    if (rule.errorField === key) input.setAttribute("aria-invalid", "true");
    input.addEventListener("input", () => {
      rule[key] = input.value;
      if (rule.error) {
        rule.error = "";
        rule.errorField = "";
        card.classList.remove("rule-card--error");
        card.querySelector(".rule-error")?.remove();
        input.removeAttribute("aria-invalid");
      }
      markRulesDirty();
    });
    field.appendChild(input);
    return field;
  }

  function iconButton(name, label, onClick, danger = false) {
    const button = el("button", `rule-iconbtn${danger ? " rule-iconbtn--danger" : ""}`);
    button.type = "button";
    button.setAttribute("aria-label", label);
    button.title = label;
    button.appendChild(icon(name, { size: 16 }));
    button.addEventListener("click", onClick);
    return button;
  }

  function ruleCard(rule, index) {
    const card = el("article", `rule-card${rule.error ? " rule-card--error" : ""}`);

    const head = el("div", "rule-head");
    head.appendChild(el("span", "rule-index", formatNumber(index + 1)));
    head.appendChild(ruleField(rule, card, "name", "Name", { placeholder: "Rule name" }));

    const controls = el("div", "rule-controls");
    const up = iconButton("up", `Move rule ${index + 1} up`, () => moveRule(index, -1));
    up.dataset.action = "up";
    up.disabled = index === 0;
    const down = iconButton("down", `Move rule ${index + 1} down`, () => moveRule(index, 1));
    down.dataset.action = "down";
    down.disabled = index === state.rules.length - 1;
    const remove = iconButton("trash", `Remove rule ${index + 1}`, () => removeRule(index), true);
    controls.append(up, down, remove);
    head.appendChild(controls);

    const fields = el("div", "rule-fields");
    fields.append(
      ruleField(rule, card, "extensions", "Extensions (comma separated)", {
        placeholder: "jpg, png, webp",
      }),
      ruleField(rule, card, "destination", "Destination folder", {
        placeholder: "Images or {year}/{month}",
      }),
    );

    card.append(head, fields);

    if (rule.error) {
      card.appendChild(el("p", "rule-error", rule.error));
    }

    const block = el("div", "rule-condition-block");
    const toggle = el("button", "rule-conditions-toggle");
    toggle.type = "button";
    toggle.setAttribute("aria-expanded", String(rule.open));
    toggle.classList.toggle("is-open", rule.open);
    const count = conditionCount(rule);
    toggle.appendChild(el("span", "", "Conditions"));
    if (count > 0) {
      toggle.appendChild(el("span", "rule-condition-count", formatNumber(count)));
    }
    const chevron = el("span", "rule-conditions-chevron");
    chevron.appendChild(icon("down", { size: 14 }));
    toggle.appendChild(chevron);

    const conditions = el("div", "rule-conditions");
    conditions.hidden = !rule.open;
    conditions.append(
      ruleField(rule, card, "nameGlob", "Name glob", { placeholder: "*.jpg" }),
      ruleField(rule, card, "nameRegex", "Name regex", { placeholder: "^IMG_" }),
      ruleField(rule, card, "minSize", "Min size (bytes)", {
        type: "number",
        min: 0,
        step: 1,
        placeholder: "0",
      }),
      ruleField(rule, card, "maxSize", "Max size (bytes)", {
        type: "number",
        min: 0,
        step: 1,
        placeholder: "0",
      }),
      ruleField(rule, card, "modifiedAfter", "Modified after", { type: "date" }),
      ruleField(rule, card, "modifiedBefore", "Modified before", { type: "date" }),
      ruleField(rule, card, "createdAfter", "Created after", { type: "date" }),
      ruleField(rule, card, "createdBefore", "Created before", { type: "date" }),
      ruleField(rule, card, "sourceUnder", "Source under", {
        wide: true,
        placeholder: "C:\\Users\\You\\Downloads",
      }),
      el("p", "rule-hint", "All conditions must match (AND). Empty fields are ignored."),
    );

    toggle.addEventListener("click", () => {
      rule.open = !rule.open;
      conditions.hidden = !rule.open;
      toggle.classList.toggle("is-open", rule.open);
      toggle.setAttribute("aria-expanded", String(rule.open));
    });

    block.append(toggle, conditions);
    card.appendChild(block);
    return card;
  }

  function renderRules() {
    rulesList.replaceChildren();
    ruleCount.textContent = state.loaded
      ? `${formatNumber(state.rules.length)} rule${state.rules.length === 1 ? "" : "s"} · first match wins`
      : "";

    if (!state.loaded) {
      rulesList.appendChild(loadingBlock());
    } else if (state.rules.length === 0) {
      rulesList.appendChild(
        emptyState({
          title: "No rules yet",
          body: "Add a rule to claim extensions or file-name patterns. The catalog still covers every extension no rule claims.",
          actionLabel: "Add rule",
          onAction: addRule,
        }),
      );
    } else {
      state.rules.forEach((rule, index) => {
        rulesList.appendChild(ruleCard(rule, index));
      });
    }

    rulesBanner.hidden = !state.banner;
    rulesBannerText.textContent = state.banner;
    updateDirtyUi();
  }

  // -------------------------------------------------------------- settings UI
  function populateSettings() {
    if (!state.loaded) return;
    includeHidden.input.checked = Boolean(state.settings.includeHidden);
    includeSystem.input.checked = Boolean(state.settings.includeSystem);
    protectSystem.input.checked = Boolean(state.settings.protectSystem);
    conflictSelect.value = state.settings.conflict || "rename";
    renderExclusions();
    settingsBody.removeAttribute("inert");
  }

  const exclusionsHintBase =
    "Excluded folders are left untouched by Organize, Cleanup and Watch, including everything inside them. Execute refuses them too.";

  function renderExclusions() {
    exclusionsList.replaceChildren();
    const folders = state.settings.extraProtected ?? [];
    clearAllButton.hidden = folders.length === 0;
    clearAllButton.disabled = !state.loaded || state.savingSettings || folders.length === 0;
    const missing = folders.filter((folder) => state.missingExclusions.has(pathKey(folder)));
    const missingText = missing.length === 1
      ? "1 saved path no longer exists and protects nothing."
      : `${formatNumber(missing.length)} saved paths no longer exist and protect nothing.`;
    exclusionsHint.textContent = missing.length
      ? `${exclusionsHintBase} ${missingText}`
      : exclusionsHintBase;
    exclusionsHint.classList.toggle("rules-note--warn", missing.length > 0);
    if (folders.length === 0) {
      exclusionsList.appendChild(
        el(
          "p",
          "exclusions__empty",
          "No subfolders excluded. Use Add folders to tick several projects at once.",
        ),
      );
      return;
    }

    folders.forEach((folder, index) => {
      const row = el("div", "exclusions__row");
      row.appendChild(pathCell(folder));
      if (state.missingExclusions.has(pathKey(folder))) {
        const badge = el("span", "exclusions__badge", "Missing");
        badge.title = "This path no longer exists, so it cannot protect anything.";
        row.appendChild(badge);
      }
      const remove = el("button", "exclusions__remove");
      remove.type = "button";
      remove.setAttribute("aria-label", `Remove ${folder} from the excluded subfolders`);
      remove.title = "Remove exclusion";
      remove.appendChild(icon("trash", { size: 15 }));
      remove.addEventListener("click", () => {
        state.settings.extraProtected.splice(index, 1);
        markSettingsDirty();
        renderExclusions();
      });
      row.appendChild(remove);
      exclusionsList.appendChild(row);
    });
  }

  async function refreshExclusionHealth() {
    try {
      const health = await invoke("exclusion_health");
      state.missingExclusions = new Set((health?.missing ?? []).map(pathKey));
    } catch {
      state.missingExclusions = new Set();
    }
  }

  async function addExclusion() {
    if (!state.loaded || state.pickingExclusion) return;
    state.pickingExclusion = true;
    updateDirtyUi();
    try {
      let watchFolders = [];
      try {
        const watch = await invoke("watch_status");
        watchFolders = watch?.enabled ? watch.folders ?? [] : [];
      } catch {
        // The picker still works without the Watch roots.
      }
      const picked = await invoke("pick_exclusion_parent", {
        activeRoots: [...activeRoots(), ...watchFolders],
      });
      if (!picked) return;
      const chosen = await pickExcludedFolders({
        parent: picked.parent,
        folders: picked.folders ?? [],
        excluded: state.settings.extraProtected,
        coversActiveRoots: picked.coversActiveRoots ?? [],
      });
      if (chosen.length === 0) return;
      const before = state.settings.extraProtected.length;
      state.settings.extraProtected = mergeExcluded(
        state.settings.extraProtected,
        chosen,
      );
      const added = state.settings.extraProtected.length - before;
      if (added === 0) {
        ctx.toast("Those folders are already excluded.", "warn");
        return;
      }
      for (const folder of chosen) state.missingExclusions.delete(pathKey(folder));
      markSettingsDirty();
      renderExclusions();
      ctx.toast(
        `Added ${formatNumber(added)} excluded subfolder${added === 1 ? "" : "s"}.`,
        "info",
      );
    } catch (error) {
      ctx.toast(`Could not choose subfolders: ${String(error)}`, "error");
    } finally {
      state.pickingExclusion = false;
      updateDirtyUi();
      if (addExclusionButton.isConnected) addExclusionButton.focus();
    }
  }

  async function clearAllExclusions() {
    if (!state.loaded || state.savingSettings) return;
    const folders = state.settings.extraProtected ?? [];
    if (folders.length === 0) return;
    const confirmed = await confirmDialog({
      title: "Remove every exclusion?",
      message:
        "Organize, Cleanup and Watch will scan these folders again, and Save settings is still required.",
      details: [["Folders", formatNumber(folders.length)]],
      confirmLabel: "Remove all",
      cancelLabel: "Cancel",
      tone: "danger",
    });
    if (!confirmed) return;
    state.settings.extraProtected = [];
    state.missingExclusions.clear();
    markSettingsDirty();
    renderExclusions();
    addExclusionButton.focus();
    ctx.toast("All exclusions removed from the draft.", "info");
  }

  function maybeFocusExclusions() {
    if (!takeExclusionsFocus()) return;
    exclusionsBlock.scrollIntoView({ block: "center" });
    addExclusionButton.focus();
  }

  // ----------------------------------------------------------------- dirty UI
  function updateDirtyUi() {
    const busy = state.savingRules || state.savingSettings;
    addButton.disabled = !state.loaded || busy;
    discardButton.disabled = !state.loaded || busy || (!state.rulesDirty && !state.settingsDirty);
    saveRulesButton.disabled = !state.loaded || busy || !state.rulesDirty;
    saveRulesButton.textContent = state.savingRules ? "Saving rules..." : "Save rules";
    saveSettingsButton.disabled = !state.loaded || busy || !state.settingsDirty;
    saveSettingsButton.textContent = state.savingSettings ? "Saving settings..." : "Save settings";
    settingsBody.toggleAttribute(
      "inert",
      !state.loaded || busy || state.pickingExclusion,
    );
    rulesList.toggleAttribute("inert", !state.loaded || busy);
    addExclusionButton.lastElementChild.textContent = state.pickingExclusion
      ? "Choosing..."
      : "Add folders";
    addExclusionButton.disabled = !state.loaded || busy || state.pickingExclusion;
    clearAllButton.disabled =
      !state.loaded ||
      busy ||
      state.pickingExclusion ||
      (state.settings.extraProtected ?? []).length === 0;
    rulesStatus.hidden = !state.rulesDirty;
    settingsStatus.hidden = !state.settingsDirty;
  }

  function markRulesDirty() {
    state.rulesDirty = true;
    state.banner = "";
    rulesBanner.hidden = true;
    updateDirtyUi();
  }

  function markSettingsDirty() {
    state.settingsDirty = true;
    state.settingsBanner = "";
    settingsBanner.hidden = true;
    updateDirtyUi();
  }

  function focusRuleField(rule) {
    const index = state.rules.indexOf(rule);
    const card = rulesList.children[index];
    if (!card) return;
    card.scrollIntoView({ block: "nearest" });
    const field = rule.errorField || "name";
    (card.querySelector(`[data-field="${field}"]`) ?? card.querySelector('[data-field="name"]'))?.focus();
  }

  // ------------------------------------------------------------------- actions
  function addRule() {
    if (!state.loaded) return;
    state.rules.push({
      ...toWorkingRule({}),
      name: "",
      open: true,
    });
    markRulesDirty();
    renderRules();
    const card = rulesList.lastElementChild;
    card?.scrollIntoView({ block: "nearest" });
    card?.querySelector('[data-field="name"]')?.focus();
  }

  function removeRule(index) {
    state.rules.splice(index, 1);
    markRulesDirty();
    renderRules();
    const next = rulesList.children[Math.min(index, state.rules.length - 1)];
    (next?.querySelector('[data-field="name"]') ?? addButton).focus();
  }

  function moveRule(index, delta) {
    const target = index + delta;
    if (target < 0 || target >= state.rules.length) return;
    [state.rules[index], state.rules[target]] = [state.rules[target], state.rules[index]];
    markRulesDirty();
    renderRules();
    const card = rulesList.children[target];
    const direction = delta < 0 ? "up" : "down";
    const button = card?.querySelector(`[data-action="${direction}"]`);
    if (button && !button.disabled) button.focus();
    else card?.querySelector('[data-field="name"]')?.focus();
  }

  function parseSize(rule, key, label) {
    const text = String(rule[key] ?? "").trim();
    if (!text) return null;
    if (!/^\d+$/.test(text)) {
      rule.error = `${label} must be a whole number of bytes.`;
      rule.errorField = key;
      return undefined;
    }
    const value = Number(text);
    if (!Number.isSafeInteger(value)) {
      rule.error = `${label} is too large.`;
      rule.errorField = key;
      return undefined;
    }
    return value;
  }

  async function saveRules() {
    if (!state.loaded || state.savingRules || !state.rulesDirty) return;

    for (const rule of state.rules) {
      rule.error = "";
      rule.errorField = "";
    }

    const dtos = [];
    let invalid = null;
    for (const rule of state.rules) {
      if (!rule.name.trim()) {
        rule.error = "Give this rule a name.";
        rule.errorField = "name";
        invalid = rule;
        break;
      }
      const minSize = parseSize(rule, "minSize", "Minimum size");
      if (minSize === undefined) {
        invalid = rule;
        break;
      }
      const maxSize = parseSize(rule, "maxSize", "Maximum size");
      if (maxSize === undefined) {
        invalid = rule;
        break;
      }
      dtos.push({
        name: rule.name.trim(),
        extensions: splitExtensions(rule.extensions),
        nameGlob: textOrNull(rule.nameGlob),
        nameRegex: textOrNull(rule.nameRegex),
        minSize,
        maxSize,
        modifiedAfter: textOrNull(rule.modifiedAfter),
        modifiedBefore: textOrNull(rule.modifiedBefore),
        createdAfter: textOrNull(rule.createdAfter),
        createdBefore: textOrNull(rule.createdBefore),
        sourceUnder: textOrNull(rule.sourceUnder),
        destination: rule.destination,
      });
    }

    if (invalid) {
      invalid.open = true;
      renderRules();
      focusRuleField(invalid);
      ctx.toast("Fix the highlighted field before saving.", "warn");
      return;
    }

    state.savingRules = true;
    state.banner = "";
    updateDirtyUi();
    try {
      await invoke("rules_save", { rules: dtos });
      state.config.rules = dtos;
      state.rules = dtos.map((dto, index) => ({
        ...toWorkingRule(dto),
        open: state.rules[index]?.open ?? false,
      }));
      state.rulesDirty = false;
      renderRules();
      ctx.toast(`Saved ${formatNumber(dtos.length)} rule${dtos.length === 1 ? "" : "s"}.`, "info");
    } catch (error) {
      const message = String(error);
      const match = state.rules.find(
        (rule) => rule.name.trim() && message.includes(`'${rule.name.trim()}'`),
      );
      state.rulesDirty = true;
      if (match) {
        match.error = message;
        match.errorField = errorFieldFor(message);
        match.open = true;
        state.banner = "";
        renderRules();
        focusRuleField(match);
      } else {
        state.banner = message;
        renderRules();
      }
      ctx.toast(`Could not save rules: ${message}`, "error");
    } finally {
      state.savingRules = false;
      updateDirtyUi();
    }
  }

  async function saveSettings() {
    if (!state.loaded || state.savingSettings || !state.settingsDirty) return;
    const settings = {
      conflict: state.settings.conflict,
      includeHidden: state.settings.includeHidden,
      includeSystem: state.settings.includeSystem,
      protectSystem: state.settings.protectSystem,
      extraProtected: [...state.settings.extraProtected],
      excludeGlobs: [...(state.config.settings.excludeGlobs ?? [])],
    };
    state.savingSettings = true;
    state.settingsBanner = "";
    settingsBanner.hidden = true;
    updateDirtyUi();
    try {
      await invoke("config_save", {
        config: {
          settings,
          cleanup: state.config.cleanup,
          rules: state.config.rules,
          filetypes: state.config.filetypes,
        },
      });
      state.config.settings = settings;
      state.settings = { ...settings, extraProtected: [...settings.extraProtected] };
      state.settingsDirty = false;
      await refreshExclusionHealth();
      populateSettings();
      updateDirtyUi();
      ctx.toast("Settings saved.", "info");
    } catch (error) {
      state.settingsBanner = String(error);
      settingsBannerText.textContent = state.settingsBanner;
      settingsBanner.hidden = false;
      ctx.toast(`Could not save settings: ${String(error)}`, "error");
    } finally {
      state.savingSettings = false;
      updateDirtyUi();
    }
  }

  async function discardChanges() {
    if (!state.rulesDirty && !state.settingsDirty) return;
    const confirmed = await confirmDialog({
      title: "Discard unsaved changes?",
      message:
        "The form reloads the last saved configuration. Edits that were not saved are lost; nothing on disk changes.",
      confirmLabel: "Discard changes",
      cancelLabel: "Keep editing",
    });
    if (confirmed) void load();
  }

  // -------------------------------------------------------------------- load
  async function load() {
    state.loaded = false;
    state.rulesDirty = false;
    state.settingsDirty = false;
    state.banner = "";
    state.settingsBanner = "";
    settingsBanner.hidden = true;
    rulesBanner.hidden = true;
    settingsBody.setAttribute("inert", "");
    rulesList.replaceChildren(loadingBlock());
    ruleCount.textContent = "";
    updateDirtyUi();

    try {
      const config = await invoke("config_load");
      state.config = config;
      state.rules = (config.rules ?? []).map(toWorkingRule);
      state.settings = {
        conflict: config.settings?.conflict ?? "rename",
        includeHidden: Boolean(config.settings?.includeHidden),
        includeSystem: Boolean(config.settings?.includeSystem),
        protectSystem: Boolean(config.settings?.protectSystem),
        extraProtected: [...(config.settings?.extraProtected ?? [])],
        excludeGlobs: [...(config.settings?.excludeGlobs ?? [])],
      };
      await refreshExclusionHealth();
      state.loaded = true;
      populateSettings();
      renderRules();
      updateDirtyUi();
      maybeFocusExclusions();
    } catch (error) {
      state.loaded = false;
      rulesList.replaceChildren(
        emptyState({
          title: "Could not read the configuration",
          body: String(error),
          actionLabel: "Try again",
          onAction: () => void load(),
        }),
      );
      ctx.toast(`Could not read the configuration: ${String(error)}`, "error");
      updateDirtyUi();
    }
  }

  addButton.addEventListener("click", addRule);
  saveRulesButton.addEventListener("click", () => void saveRules());
  saveSettingsButton.addEventListener("click", () => void saveSettings());
  discardButton.addEventListener("click", () => void discardChanges());
  conflictSelect.addEventListener("change", () => {
    state.settings.conflict = conflictSelect.value;
    markSettingsDirty();
  });
  addExclusionButton.addEventListener("click", () => void addExclusion());
  clearAllButton.addEventListener("click", () => void clearAllExclusions());

  void load();
}
