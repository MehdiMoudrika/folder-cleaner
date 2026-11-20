// Last roots selected on Organize and Cleanup. Kept across navigation so the
// Rules exclusion picker can warn when a parent covers a live scan root.

const roots = {
  organize: "",
  cleanup: "",
};

export function setActiveRoot(kind, value) {
  if (!(kind in roots)) return;
  roots[kind] = String(value ?? "").trim();
}

export function activeRoots() {
  return [roots.organize, roots.cleanup].filter(Boolean);
}
