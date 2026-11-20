// Pure state and merge logic for the excluded-subfolder checklist. Kept
// separate from the DOM so it can be tested with Node.

export function pathKey(value) {
  let text = String(value ?? "").trim().replace(/\//g, "\\");
  // The core canonicalizes before comparing; mirror dunce's verbatim cleanup
  // so a TOML entry stored as \\?\C:\... dedupes with a picker path C:\...
  if (text.toLowerCase().startsWith("\\\\?\\unc\\")) {
    text = `\\\\${text.slice(8)}`;
  } else if (text.startsWith("\\\\?\\")) {
    text = text.slice(4);
  }
  return text.replace(/\\+$/, "").toLowerCase();
}

export function samePath(a, b) {
  return pathKey(a) === pathKey(b);
}

function keySet(paths) {
  return new Set((paths ?? []).map(pathKey));
}

export function createPickerState({
  parent,
  folders = [],
  excluded = [],
  coversActiveRoots = [],
}) {
  const excludedKeys = keySet(excluded);
  return {
    parent,
    folders: [...folders],
    excluded: excludedKeys,
    parentExcluded: excludedKeys.has(pathKey(parent)),
    parentDisabled: (coversActiveRoots ?? []).length > 0,
    coversActiveRoots: [...(coversActiveRoots ?? [])],
    selected: new Set(),
    parentSelected: false,
    filter: "",
    showHidden: false,
  };
}

export function isExcluded(state, path) {
  return state.excluded.has(pathKey(path));
}

export function visibleFolders(state) {
  const term = state.filter.trim().toLowerCase();
  return state.folders.filter((folder) => {
    if (!state.showHidden && (folder.hidden || folder.system)) return false;
    if (!term) return true;
    return (
      folder.name.toLowerCase().includes(term) ||
      folder.path.toLowerCase().includes(term)
    );
  });
}

/// Select every visible folder that is not already excluded. The parent row is
/// separate and is deliberately never ticked by this action.
export function selectAllVisible(state) {
  for (const folder of visibleFolders(state)) {
    if (!isExcluded(state, folder.path)) state.selected.add(folder.path);
  }
}

export function clearSelection(state) {
  state.selected.clear();
  state.parentSelected = false;
}

export function toggleFolder(state, path, checked) {
  if (isExcluded(state, path)) return;
  if (checked) state.selected.add(path);
  else state.selected.delete(path);
}

export function toggleParent(state, checked) {
  if (state.parentDisabled || state.parentExcluded) return;
  state.parentSelected = Boolean(checked);
}

export function selectedPaths(state) {
  const out = [];
  if (state.parentSelected && !state.parentExcluded && !state.parentDisabled) {
    out.push(state.parent);
  }
  for (const folder of state.folders) {
    if (state.selected.has(folder.path)) out.push(folder.path);
  }
  return out;
}

export function selectedCount(state) {
  return selectedPaths(state).length;
}

/// Merge additions into the saved list, skipping duplicates by normalized path.
export function mergeExcluded(existing, additions) {
  const out = [...(existing ?? [])];
  const seen = keySet(out);
  for (const path of additions ?? []) {
    const key = pathKey(path);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(path);
  }
  return out;
}
