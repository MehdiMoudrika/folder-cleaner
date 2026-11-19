import { win } from "./ipc.js";
import { renderShell } from "./shell.js";
import { bind, register, start } from "./router.js";
import * as dashboard from "./dashboard.js";
import * as organize from "./organize.js";
import * as cleanup from "./cleanup.js";
import * as filetypes from "./filetypes.js";
import * as rules from "./rules.js";
import * as history from "./history.js";
import * as watch from "./watch.js";

const body = document.body;

async function syncMaximized() {
  try {
    const maximized = await win().isMaximized();
    body.classList.toggle("maximized", Boolean(maximized));
  } catch (error) {
    console.error("isMaximized failed", error);
  }
}

function wireCaption() {
  const minimize = document.getElementById("win-min");
  const maximize = document.getElementById("win-max");
  const close = document.getElementById("win-close");
  const drag = document.querySelector(".titlebar__drag");

  minimize?.addEventListener("click", () => win().minimize());

  maximize?.addEventListener("click", async () => {
    await win().toggleMaximize();
    await syncMaximized();
  });

  close?.addEventListener("click", () => win().close());

  drag?.addEventListener("dblclick", async () => {
    await win().toggleMaximize();
    await syncMaximized();
  });
}

wireCaption();
window.addEventListener("resize", () => {
  void syncMaximized();
});
void syncMaximized();

const root = document.getElementById("app");
const ctx = renderShell(root);
bind(document.getElementById("screen"), ctx);

register("dashboard", dashboard.render);
register("organize", organize.render);
register("cleanup", cleanup.render);
register("filetypes", filetypes.render);
register("rules", rules.render);
register("history", history.render);
register("watch", watch.render);

start("dashboard");
