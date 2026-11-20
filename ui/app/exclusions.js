// Shared subfolder exclusions. The list is the existing settings.extra_protected
// value: the engine already prunes those paths during scan, cleanup and watch,
// and refuses them at execute time. This module provides the read-only summary
// shown on the operation screens and the focus hand-off to the Rules editor.

import { icon } from "./icons.js";
import { invoke } from "./ipc.js";
import { el, formatNumber } from "./ui.js";

let focusRequested = false;

export function requestExclusionsFocus() {
  focusRequested = true;
}

/// Consumed by the Rules screen once it has loaded and rendered.
export function takeExclusionsFocus() {
  if (!focusRequested) return false;
  focusRequested = false;
  return true;
}

export function exclusionSummary(ctx, { note = "" } = {}) {
  const box = el("div", "exclusions-summary");
  const mark = el("span", "exclusions-summary__icon");
  mark.appendChild(icon("filter", { size: 14 }));
  const text = el("span", "exclusions-summary__text", "Loading subfolder exclusions...");
  const manage = el("button", "linkbtn", "Manage");
  manage.type = "button";
  manage.setAttribute("aria-label", "Manage excluded subfolders in Rules");
  manage.addEventListener("click", () => {
    requestExclusionsFocus();
    ctx.navigate("rules");
  });

  box.append(mark, text);
  if (note) box.appendChild(el("span", "exclusions-summary__note", note));
  box.appendChild(manage);

  invoke("config_load")
    .then((config) => {
      const list = config?.settings?.extraProtected ?? [];
      if (list.length === 0) {
        text.textContent = "No subfolders excluded";
        box.removeAttribute("title");
      } else {
        text.textContent = `${formatNumber(list.length)} subfolder${list.length === 1 ? "" : "s"} excluded`;
        box.title = list.join("\n");
      }
    })
    .catch(() => {
      text.textContent = "Subfolder exclusions unavailable";
    });

  return box;
}
