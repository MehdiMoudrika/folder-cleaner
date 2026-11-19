import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("Overview", "Every number comes from the run journals on this machine."),
    emptyState({
      title: "Nothing to chart yet",
      body: "Organize a folder and this screen fills in with real moves, bytes and categories.",
      actionLabel: "Plan a folder",
      onAction: () => ctx.navigate("organize"),
    }),
  );
}
