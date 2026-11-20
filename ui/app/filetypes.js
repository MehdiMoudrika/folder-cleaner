// File types: the built-in catalog resolved against the live config. Every
// row says where an extension actually goes and which layer decided it. All
// text is rendered with textContent; nothing depends on markup strings.

import { icon } from "./icons.js";
import { invoke } from "./ipc.js";
import { chip, el, emptyState, formatNumber, screenHeader } from "./ui.js";

const PASTELS = ["teal", "blue", "amber", "rose"];

const SOURCE_BADGES = {
  user: ["User rule", "blue"],
  override: ["Override", "amber"],
  disabled: ["Disabled", "coral"],
  catalog: ["Catalog", "neutral"],
};

export function render(root, ctx) {
  const state = {
    catalog: null,
    term: "",
    category: null,
    loading: true,
  };

  root.appendChild(
    screenHeader(
      "File types",
      "Search extensions, categories and destinations. Badges show which layer decides where a file goes.",
    ),
  );

  const page = el("div", "filetypes");
  root.appendChild(page);

  // -------------------------------------------------------------- categories
  const categoriesCard = el("section", "card catalog-categories");
  const categoriesHead = el("header", "catalog-head");
  const categoriesTitles = el("div", "catalog-head__titles");
  categoriesTitles.append(
    el("h2", "catalog-title", "Categories"),
    el("p", "catalog-sub", ""),
  );
  const categoriesMeta = el("span", "catalog-meta");
  categoriesHead.append(categoriesTitles, categoriesMeta);
  const categoryGrid = el("div", "category-grid");
  categoriesCard.append(categoriesHead, categoryGrid);
  page.appendChild(categoriesCard);

  // --------------------------------------------------------------- extensions
  const tableCard = el("section", "card catalog-table-card");
  const tableHead = el("header", "catalog-head");
  const tableTitles = el("div", "catalog-head__titles");
  const tableTitleRow = el("div", "catalog-title-row");
  const tableTitle = el("h2", "catalog-title", "Extensions");
  const filterSlot = el("div", "catalog-filter");
  tableTitleRow.append(tableTitle, filterSlot);
  const tableSub = el("p", "catalog-sub", "");
  tableTitles.append(tableTitleRow, tableSub);
  const tableMeta = el("span", "catalog-meta");
  tableHead.append(tableTitles, tableMeta);
  const tableWrap = el("div", "catalog-table-wrap");
  tableCard.append(tableHead, tableWrap);
  tableCard.hidden = true;
  page.appendChild(tableCard);

  // ----------------------------------------------------------------- footnote
  const note = el("section", "catalog-note");
  const precedence = el("p", "catalog-note__line");
  precedence.append(
    el("strong", "", "Precedence: "),
    el("span", "", "your rules win first, then [filetypes] overrides, then the built-in catalog."),
  );
  const editHint = el("p", "catalog-note__line");
  editHint.append(
    el("strong", "", "Editing overrides: "),
    el("span", "", "they live in organizer.toml under [filetypes]; an empty value leaves that extension alone."),
  );
  note.append(precedence, editHint);
  note.hidden = true;
  page.appendChild(note);

  // ----------------------------------------------------------------- helpers
  const allEntries = () => state.catalog?.entries ?? [];

  function matches(entry) {
    if (!state.term) return true;
    return [entry.extension, entry.label, entry.destination]
      .filter(Boolean)
      .some((value) => String(value).toLowerCase().includes(state.term));
  }

  function categoryOf(id) {
    return state.catalog?.categories.find((category) => category.id === id) ?? null;
  }

  function visibleEntries() {
    return allEntries()
      .filter((entry) => (!state.category || entry.categoryId === state.category) && matches(entry))
      .sort((a, b) => a.extension.localeCompare(b.extension));
  }

  function loadingBlock() {
    const box = el("div", "catalog-loading");
    box.append(el("span", "spinner"), el("span", "", "Reading the catalog..."));
    return box;
  }

  // ---------------------------------------------------------------- rendering
  function renderGrid() {
    categoryGrid.replaceChildren();

    if (!state.catalog) {
      categoryGrid.appendChild(loadingBlock());
      return;
    }

    const byCategory = new Map();
    for (const entry of allEntries()) {
      if (!matches(entry)) continue;
      byCategory.set(entry.categoryId, (byCategory.get(entry.categoryId) ?? 0) + 1);
    }

    const categories = state.term
      ? state.catalog.categories.filter((category) => byCategory.has(category.id))
      : state.catalog.categories;

    categoriesMeta.textContent = state.term
      ? `${formatNumber(categories.length)} of ${formatNumber(state.catalog.categories.length)} categories`
      : `${formatNumber(state.catalog.categories.length)} categories · ${formatNumber(state.catalog.totalExtensions)} extensions`;

    categoriesTitles.querySelector(".catalog-sub").textContent = state.term
      ? `Categories with extensions matching "${state.term}".`
      : "Every built-in category and where it sends files.";

    if (categories.length === 0) {
      categoryGrid.appendChild(
        el("p", "catalog-empty", `No categories match "${state.term}".`),
      );
      return;
    }

    categories.forEach((category, index) => {
      const total = allEntries().filter((entry) => entry.categoryId === category.id).length;
      const shown = state.term ? (byCategory.get(category.id) ?? 0) : total;
      const button = el(
        "button",
        `category-card category-card--${PASTELS[index % PASTELS.length]}`,
      );
      button.type = "button";
      button.dataset.category = category.id;
      button.setAttribute("aria-pressed", String(state.category === category.id));
      button.title = `${category.label} to ${category.destination}`;

      const label = el("span", "category-card__label", category.label);
      const count = el("span", "category-card__count", formatNumber(shown));
      const destination = el("span", "category-card__dest");
      destination.append(icon("arrow", { size: 12 }), el("span", "", category.destination));
      button.append(label, count, destination);

      button.addEventListener("click", () => {
        state.category = state.category === category.id ? null : category.id;
        renderGrid();
        renderTable();
        categoryGrid
          .querySelector(`[data-category="${category.id}"]`)
          ?.focus();
        if (state.category) tableCard.scrollIntoView({ block: "nearest" });
      });

      categoryGrid.appendChild(button);
    });
  }

  function renderTable() {
    if (!state.catalog) return;

    const entries = visibleEntries();
    const total = state.catalog.totalExtensions;
    tableSub.textContent = state.category
      ? `Showing ${formatNumber(entries.length)} of ${formatNumber(total)} · ${categoryOf(state.category)?.label ?? ""}`
      : `Showing ${formatNumber(entries.length)} of ${formatNumber(total)}`;
    tableMeta.textContent = state.term ? `Filter: "${state.term}"` : "Extension to destination";

    filterSlot.replaceChildren();
    if (state.category) {
      const active = categoryOf(state.category);
      const clear = el("button", "filter-chip");
      clear.type = "button";
      clear.setAttribute("aria-label", `Clear category filter ${active?.label ?? ""}`);
      clear.append(el("span", "", active?.label ?? "Category"), icon("close", { size: 12 }));
      clear.addEventListener("click", () => {
        state.category = null;
        renderGrid();
        renderTable();
        categoryGrid.querySelector(`[data-category="${active?.id}"]`)?.focus();
      });
      filterSlot.appendChild(clear);
    }

    tableWrap.replaceChildren();
    const table = el("table", "plan-table catalog-table");
    const head = el("thead");
    const headRow = el("tr");
    for (const [label, className] of [
      ["Extension", "catalog-table__ext"],
      ["Category", "catalog-table__label"],
      ["Destination", ""],
      ["Status", "catalog-table__status"],
    ]) {
      const th = el("th", className, label);
      th.scope = "col";
      headRow.appendChild(th);
    }
    head.appendChild(headRow);
    table.appendChild(head);

    const body = el("tbody");
    if (entries.length === 0) {
      const row = el("tr");
      const cell = el("td");
      cell.colSpan = 4;
      cell.appendChild(
        el("p", "plan-empty", `No extensions match "${state.term}".`),
      );
      row.appendChild(cell);
      body.appendChild(row);
    }

    for (const entry of entries) {
      const row = el("tr");
      row.appendChild(el("td", "catalog-table__ext", `.${entry.extension}`));

      const categoryCell = el("td", "catalog-table__label");
      categoryCell.textContent = entry.label ?? "";
      row.appendChild(categoryCell);

      const destination = el("td");
      if (entry.source === "disabled" || !entry.destination) {
        destination.appendChild(el("span", "catalog-destination--off", "Left alone"));
      } else {
        destination.textContent = entry.destination;
      }
      row.appendChild(destination);

      const status = el("td", "catalog-table__status");
      const [badgeLabel, tone] = SOURCE_BADGES[entry.source] ?? [entry.source ?? "Unknown", "neutral"];
      status.appendChild(chip(badgeLabel, tone));
      row.appendChild(status);

      body.appendChild(row);
    }

    table.appendChild(body);
    tableWrap.appendChild(table);
  }

  // ------------------------------------------------------------------- load
  async function load() {
    state.loading = true;
    tableCard.hidden = true;
    note.hidden = true;
    categoryGrid.replaceChildren(loadingBlock());
    try {
      const catalog = await invoke("catalog");
      state.catalog = catalog;
      state.loading = false;
      renderGrid();
      renderTable();
      tableCard.hidden = false;
      note.hidden = false;
    } catch (error) {
      state.loading = false;
      categoryGrid.replaceChildren(
        emptyState({
          title: "Could not read the catalog",
          body: String(error),
          actionLabel: "Try again",
          onAction: () => void load(),
        }),
      );
      categoriesMeta.textContent = "Unavailable";
      ctx.toast(`Could not read the catalog: ${String(error)}`, "error");
    }
  }

  ctx.setSearchHandler((value) => {
    state.term = String(value ?? "").trim().toLowerCase();
    if (state.catalog) {
      renderGrid();
      renderTable();
    }
  });

  void load();
}

