import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("History", "Every executed run, with a real undo."),
    emptyState({
      title: "No runs yet",
      body: "Executed runs appear here with their moves, errors and undo state.",
      actionLabel: "Organize a folder",
      onAction: () => ctx.navigate("organize"),
    }),
  );
}
