import { win } from "./ipc.js";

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
window.addEventListener("resize", () => { void syncMaximized(); });
void syncMaximized();
