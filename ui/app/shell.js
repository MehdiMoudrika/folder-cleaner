// App shell: sidebar, top bar, status widget, bell and avatar menus.
// Everything is created with DOM calls; no markup strings reach the page.

import { invoke, listen } from "./ipc.js";
import { icon } from "./icons.js";
import { currentScreen, go, onLeave, onNavigate } from "./router.js";
import { toast } from "./toast.js";

const NAV = [
  ["dashboard", "Dashboard"],
  ["organize", "Organize"],
  ["cleanup", "Cleanup"],
  ["filetypes", "File types"],
  ["rules", "Rules"],
  ["history", "History"],
  ["watch", "Watch"],
];

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function initials(name) {
  const clean = String(name || "?").trim();
  return (clean[0] || "?").toUpperCase();
}

function formatWhen(iso) {
  if (!iso) return "No runs yet";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "No runs yet";
  const today = new Date();
  const sameDay =
    date.getFullYear() === today.getFullYear() &&
    date.getMonth() === today.getMonth() &&
    date.getDate() === today.getDate();
  const time = date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return sameDay ? `Last run ${time}` : `Last run ${date.toLocaleDateString()}`;
}

export function renderShell(root) {
  const shell = el("div", "workbench");

  // ---------------------------------------------------------------- sidebar
  const sidebar = el("aside", "sidebar");
  const nav = el("nav", "nav");
  nav.setAttribute("aria-label", "Screens");
  const navButtons = new Map();

  for (const [name, label] of NAV) {
    const button = el("button", "nav-item");
    button.type = "button";
    button.dataset.screen = name;
    button.appendChild(icon(name, { size: 20 }));
    button.appendChild(el("span", "nav-item__label", label));
    button.addEventListener("click", () => go(name));
    navButtons.set(name, button);
    nav.appendChild(button);
  }

  const bottom = el("div", "sidebar__bottom");

  const status = el("button", "status-widget");
  status.type = "button";
  status.id = "status-widget";
  status.addEventListener("click", () => go("watch"));
  const statusTop = el("div", "status-widget__top");
  const dot = el("span", "status-dot");
  dot.id = "status-dot";
  statusTop.append(dot, el("span", "status-widget__label", "Watch mode"));
  const statusValue = el("strong", "status-widget__value", "Off");
  statusValue.id = "status-watch";
  const statusMeta = el("span", "status-widget__meta", "No runs yet");
  statusMeta.id = "status-last";
  status.append(statusTop, statusValue, statusMeta);

  const profile = el("div", "profile");
  const avatar = el("span", "profile__avatar", "?");
  avatar.id = "profile-initials";
  const profileText = el("div", "profile__text");
  const profileName = el("strong", "profile__name", "Local user");
  profileName.id = "profile-name";
  const profileMetaMachine = el("span", "profile__meta", "Local only");
  profileMetaMachine.id = "profile-machine";
  profileText.append(profileName, profileMetaMachine);
  profile.append(avatar, profileText);

  bottom.append(status, profile);
  sidebar.append(nav, bottom);

  // --------------------------------------------------------------- main area
  const content = el("div", "content");

  const topbar = el("header", "topbar");
  const search = el("label", "search");
  search.appendChild(icon("search", { size: 18 }));
  const searchInput = el("input", "search__input");
  searchInput.type = "search";
  searchInput.placeholder = "Search this screen";
  searchInput.setAttribute("aria-label", "Search the current screen");
  search.appendChild(searchInput);

  const filterSlot = el("div", "topbar__filter");
  filterSlot.id = "screen-filter";

  const actions = el("div", "topbar__actions");

  const bellWrap = el("div", "menu");
  const bell = el("button", "iconbtn");
  bell.type = "button";
  bell.id = "bell";
  bell.setAttribute("aria-label", "Recent problems");
  bell.setAttribute("aria-haspopup", "dialog");
  bell.setAttribute("aria-expanded", "false");
  bell.appendChild(icon("bell", { size: 18 }));
  const bellDot = el("span", "iconbtn__dot");
  bellDot.hidden = true;
  bell.appendChild(bellDot);

  const bellPopover = el("div", "popover popover--bell");
  bellPopover.id = "bell-popover";
  bellPopover.hidden = true;
  bellPopover.setAttribute("role", "dialog");
  bellPopover.setAttribute("aria-label", "Recent problems");
  bellWrap.append(bell, bellPopover);

  const profileWrap = el("div", "menu");
  const profileButton = el("button", "iconbtn iconbtn--avatar", "?");
  profileButton.type = "button";
  profileButton.id = "avatar-button";
  profileButton.setAttribute("aria-label", "Account and app menu");
  profileButton.setAttribute("aria-haspopup", "dialog");
  profileButton.setAttribute("aria-expanded", "false");

  const profilePopover = el("div", "popover popover--avatar");
  profilePopover.id = "avatar-popover";
  profilePopover.hidden = true;
  profilePopover.setAttribute("role", "dialog");
  profilePopover.setAttribute("aria-label", "App menu");

  const account = el("div", "popover__account");
  const accountInitials = el("span", "profile__avatar", "?");
  accountInitials.id = "menu-initials";
  const accountText = el("div", "profile__text");
  const accountName = el("strong", "profile__name", "Local user");
  accountName.id = "menu-name";
  const accountMachine = el("span", "profile__meta", "This PC");
  accountMachine.id = "menu-machine";
  accountText.append(accountName, accountMachine);
  account.append(accountInitials, accountText);

  const menuData = el("button", "menu-item");
  menuData.type = "button";
  menuData.append(icon("folder", { size: 18 }), el("span", "", "Open data folder"));
  menuData.addEventListener("click", () => {
    invoke("open_path", { which: "data" }).catch((error) =>
      toast(`Could not open the data folder: ${error}`, "error"),
    );
    closeMenus();
  });

  const menuConfig = el("button", "menu-item");
  menuConfig.type = "button";
  menuConfig.append(icon("file", { size: 18 }), el("span", "", "Open config file"));
  menuConfig.addEventListener("click", () => {
    invoke("open_path", { which: "config" }).catch((error) =>
      toast(`Could not open the config: ${error}`, "error"),
    );
    closeMenus();
  });

  const menuQuit = el("button", "menu-item menu-item--danger");
  menuQuit.type = "button";
  menuQuit.append(icon("power", { size: 18 }), el("span", "", "Quit"));
  menuQuit.addEventListener("click", () => {
    invoke("quit").catch((error) => toast(`Could not quit: ${error}`, "error"));
  });

  profilePopover.append(account, menuData, menuConfig, menuQuit);
  profileWrap.append(profileButton, profilePopover);

  actions.append(bellWrap, profileWrap);
  topbar.append(search, filterSlot, actions);

  const screen = el("main", "screen");
  screen.id = "screen";
  screen.tabIndex = -1;

  content.append(topbar, screen);
  shell.append(sidebar, content);
  root.replaceChildren(shell);

  // --------------------------------------------------------------- behaviour
  let searchHandler = null;
  let searchTerm = "";
  let history = [];
  let env = { machine: "This PC", user: "Local user", dataDir: "", configPath: "" };

  function setSearchHandler(fn) {
    searchHandler = typeof fn === "function" ? fn : null;
    // Rules and Watch have no searchable list: hide the field rather than
    // leaving a control that silently does nothing.
    search.hidden = searchHandler === null;
    if (searchHandler) searchHandler(searchTerm);
  }

  searchInput.addEventListener("input", () => {
    searchTerm = searchInput.value;
    searchHandler?.(searchTerm);
  });

  searchInput.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      searchInput.value = "";
      searchTerm = "";
      searchHandler?.(searchTerm);
      searchInput.blur();
    }
  });

  function setFilter(node) {
    filterSlot.replaceChildren();
    if (node) filterSlot.appendChild(node);
  }

  function setStatus({ machine, watching, folders, lastRun } = {}) {
    if (machine) {
      profileMetaMachine.textContent = `Local only · ${machine}`;
    }
    const count = typeof folders === "number" ? folders : 0;
    if (watching) {
      statusValue.textContent = count > 0 ? `Watching ${count}` : "Watching";
      dot.dataset.on = "true";
    } else {
      statusValue.textContent = "Off";
      delete dot.dataset.on;
    }
    statusMeta.textContent = formatWhen(lastRun);
  }

  function renderBell() {
    bellPopover.replaceChildren();
    const title = el("div", "popover__title");
    title.append(el("strong", "", "Recent problems"));
    bellPopover.appendChild(title);

    const problems = history
      .filter((run) => run.damaged || run.undone || run.errors > 0 || run.status === "incomplete")
      .slice(0, 6);

    bellDot.hidden = problems.length === 0;
    if (problems.length === 0) {
      bellPopover.appendChild(el("p", "popover__empty", "No errors or undos on record."));
      return;
    }
    const list = el("ul", "popover__list");
    for (const run of problems) {
      const row = el("li", "popover__row");
      const reason = run.damaged
        ? "Journal damaged"
        : run.undone
          ? "Undone"
          : run.errors > 0
            ? `${run.errors} errors`
            : "Incomplete";
      row.append(el("span", "popover__row-main", run.runId), el("span", "popover__row-meta", reason));
      list.appendChild(row);
    }
    bellPopover.appendChild(list);
    const link = el("button", "popover__link", "Open history");
    link.type = "button";
    link.addEventListener("click", () => {
      closeMenus();
      go("history");
    });
    bellPopover.appendChild(link);
  }

  async function refreshStatus() {
    try {
      const [watch, runs] = await Promise.all([invoke("watch_status"), invoke("history")]);
      history = runs;
      setStatus({
        machine: env.machine,
        watching: Number(watch.active) > 0,
        folders: watch.folders.length,
        lastRun: runs[0]?.started ?? null,
      });
      renderBell();
    } catch (error) {
      toast(`Could not read watch status: ${error}`, "error");
    }
  }

  function closeMenus() {
    for (const [button, popover] of [
      [bell, bellPopover],
      [profileButton, profilePopover],
    ]) {
      popover.hidden = true;
      button.setAttribute("aria-expanded", "false");
    }
  }

  function toggleMenu(button, popover) {
    const willOpen = popover.hidden;
    closeMenus();
    popover.hidden = !willOpen;
    button.setAttribute("aria-expanded", String(willOpen));
    if (willOpen) {
      const first = popover.querySelector("button");
      first?.focus();
    }
  }

  bell.addEventListener("click", () => toggleMenu(bell, bellPopover));
  profileButton.addEventListener("click", () => toggleMenu(profileButton, profilePopover));

  document.addEventListener("pointerdown", (event) => {
    if (!bellWrap.contains(event.target) && !profileWrap.contains(event.target)) {
      closeMenus();
    }
  });

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") closeMenus();
  });

  onNavigate((name) => {
    for (const [screenName, button] of navButtons) {
      button.classList.toggle("active", screenName === name);
      if (screenName === name) button.setAttribute("aria-current", "page");
      else button.removeAttribute("aria-current");
    }
    searchInput.value = "";
    searchTerm = "";
    searchHandler = null;
    search.hidden = true;
    setFilter(null);
    screen.scrollTop = 0;
  });

  const ctx = {
    navigate: go,
    toast,
    setSearchHandler,
    setFilter,
    onLeave,
    refreshStatus,
    currentScreen,
  };

  void (async () => {
    try {
      env = await invoke("env_info");
      profileName.textContent = env.user;
      accountName.textContent = env.user;
      accountMachine.textContent = env.machine;
      profileButton.textContent = initials(env.user);
      avatar.textContent = initials(env.user);
      accountInitials.textContent = initials(env.user);
      profileMetaMachine.textContent = `Local only · ${env.machine}`;
    } catch (error) {
      toast(`Could not read machine info: ${error}`, "warn");
    }
    await refreshStatus();
  })();

  void listen("op://done", () => {
    void refreshStatus();
  });
  void listen("watch://status", () => {
    void refreshStatus();
  });

  return ctx;
}
