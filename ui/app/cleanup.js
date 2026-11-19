import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("Cleanup", "Suggestions only. Nothing is deleted, ever: selected items go to the Recycle Bin."),
    emptyState({
      title: "No analysis yet",
      body: "Analyze a folder to find duplicates, junk, empty folders and old installers.",
      actionLabel: "Analyze a folder",
      onAction: () => ctx.navigate("organize"),
    }),
  );
}
