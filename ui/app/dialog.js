// Modal confirmation built on the native <dialog> element. Native dialogs
// trap focus, close on Escape and live in the top layer, so no z-index games.
// The cancel button is focused first: a destructive confirm is never the
// default action.

import { el } from "./ui.js";

export function confirmDialog({
  title,
  message,
  details = [],
  confirmLabel = "Confirm",
  cancelLabel = "Cancel",
  tone = "primary",
} = {}) {
  return new Promise((resolve) => {
    let settled = false;

    const dialog = el("dialog", "modal");
    dialog.setAttribute("aria-labelledby", "modal-title");

    const panel = el("div", "modal__panel");
    const heading = el("h2", "modal__title", title);
    heading.id = "modal-title";
    panel.appendChild(heading);
    if (message) panel.appendChild(el("p", "modal__message", message));

    if (details.length > 0) {
      const list = el("ul", "modal__details");
      for (const [label, value] of details) {
        const row = el("li", "modal__detail");
        row.append(
          el("span", "modal__detail-label", label),
          el("span", "modal__detail-value", value),
        );
        list.appendChild(row);
      }
      panel.appendChild(list);
    }

    const actions = el("div", "modal__actions");
    const cancel = el("button", "btn btn--ghost", cancelLabel);
    cancel.type = "button";
    const confirm = el(
      "button",
      `btn ${tone === "danger" ? "btn--danger" : "btn--primary"}`,
      confirmLabel,
    );
    confirm.type = "button";
    actions.append(cancel, confirm);
    panel.appendChild(actions);

    function finish(result) {
      if (settled) return;
      settled = true;
      dialog.close();
      dialog.remove();
      resolve(result);
    }

    cancel.addEventListener("click", () => finish(false));
    confirm.addEventListener("click", () => finish(true));
    dialog.addEventListener("cancel", (event) => {
      event.preventDefault();
      finish(false);
    });
    // A click outside the panel lands on the dialog element itself.
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) finish(false);
    });
    dialog.addEventListener("close", () => finish(false));

    dialog.appendChild(panel);
    document.body.appendChild(dialog);
    dialog.showModal();
    cancel.focus();
  });
}
