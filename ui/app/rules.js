import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("Rules", "Ordered rules. The first match wins, and your rules always beat the catalog."),
    emptyState({
      title: "No rules loaded",
      body: "Each rule has a name, extensions and a destination folder.",
    }),
  );
}
