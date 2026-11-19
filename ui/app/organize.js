import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("Organize", "Scan a folder, review every planned move, then execute."),
    emptyState({
      title: "No folder selected",
      body: "Pick a folder to see what would move where. Nothing changes until you execute.",
    }),
  );
}
