import { emptyState, screenHeader } from "./ui.js";

export function render(el, ctx) {
  el.append(
    screenHeader("File types", "What this app knows about, and where each extension goes."),
    emptyState({
      title: "Extension catalog",
      body: "Search the built-in categories and see which rule claims each extension.",
    }),
  );
}
