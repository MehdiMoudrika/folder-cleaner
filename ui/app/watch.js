import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("Watch", "Watch folders move new files into place. Watch runs never delete anything."),
    emptyState({
      title: "Not watching",
      body: "Add a folder, choose a debounce, then apply. Closing the window keeps watching from the tray.",
    }),
  );
}
